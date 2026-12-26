//! The rows a client always holds: catching up, live changes, two members,
//! and a client that does not read.

mod common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::client::{ByeWhy, ClientFrame, FeedFrame, GetRequest, Have, Hello, Part, Wanted};
use pill_proto::command::*;
use pill_proto::*;
use pill_sync::{Config, Warmth};

/// A small workspace with a bit of everything a client always holds, and
/// some things it does not: closed items.
struct Filled {
    project: ProjectId,
    outcome: OutcomeId,
    threads: Vec<ThreadId>,
    in_project: usize,
    items: Vec<ItemId>,
    asks: Vec<AskId>,
}

fn fill(record: &Record) -> Filled {
    let project = record.project("A launch");
    let outcome = record.outcome(&project, "The announcement is out");
    let mut threads = vec![record.hive(&project, "Hive")];
    for n in 0..12 {
        threads.push(record.thread(Some(&project), &format!("Thread {n}")));
    }
    let items: Vec<ItemId> = (0..20).map(|n| record.item(&outcome, &format!("Item {n}"))).collect();
    // Three are no longer owed: a client does not hold them. Under HM-1,
    // closing an item under an outcome tells Hive in a hidden check-in
    // thread inside `project`.
    for item in &items[..3] {
        record.close(item);
    }
    let asks = vec![
        record.ask(&threads[1], None, "Which date?"),
        record.ask(&threads[2], None, "Which venue?"),
    ];
    let in_project = threads.len();
    threads.push(record.thread(None, "Outside any project"));
    record.seen(&record.owner, &threads[1]);
    Filled { project, outcome, threads, in_project, items, asks }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_with_nothing_gets_everything_and_holds_what_the_record_holds() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    // The feed's own copy follows the record before any client asks.
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    let rev = client.catch_up().await;
    assert_eq!(client.member, Some(hub.record.owner.clone()));
    client.reach(hub.record.rev()).await;
    client.assert_holds(&hub.record);
    assert!(rev <= hub.record.rev());
    // Every collection came whole, each said so once.
    let mut resets = client.resets.clone();
    resets.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(resets, vec![SyncCollection::Core, SyncCollection::Open, SyncCollection::Threads]);
    // It holds the open items and not the closed ones.
    let items = client.rows[1].keys().filter(|key| key.kind == RowKind::Item).count();
    assert_eq!(items, filled.items.len() - 3);
    // Besides the hidden workers the hub opened with Hive for the closes
    // (HM-1, one for each task since HM-2): never a discussion, held all
    // the same.
    let listed = client.rows[2].values().filter(|row| matches!(row, AnyRow::Thread(t) if !t.origin.is_hidden_hub())).count();
    assert_eq!(listed, filled.threads.len());
    assert_eq!(client.rows[1].keys().filter(|key| key.kind == RowKind::Ask).count(), filled.asks.len());
    assert_eq!(hub.feed.stats().wholes, 3);
    // Nothing was read from the record for this client: the feed read it
    // once, when it started.
    assert_eq!(hub.record.reads().0, 1);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closed_items_are_one_request_and_never_held() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    client
        .send(ClientFrame::Get(GetRequest {
            req: 7,
            what: Wanted::ClosedItems { project: filled.project.clone(), since: Revision::ZERO },
        }))
        .await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&7)).await);
    let Some(FeedFrame::Got(got)) = client.replies.get(&7).cloned() else {
        panic!("not rows: {:?}", client.replies.get(&7));
    };
    client.reach(hub.record.rev()).await;
    let mut closed: Vec<String> = got.rows.iter().map(|row| row.key()).collect();
    closed.sort();
    let mut expected: Vec<String> = filled.items[..3].iter().map(|item| item.to_string()).collect();
    expected.sort();
    assert_eq!(closed, expected);
    for key in &closed {
        assert!(!client.rows[1].contains_key(&RowRef::new(RowKind::Item, key.clone())));
    }
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_are_the_records_list_each_with_its_commands() {
    let hub = Hub::start(quick()).await;
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    client.send(ClientFrame::Get(GetRequest { req: 12, what: Wanted::Settings })).await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&12)).await);
    let Some(FeedFrame::Settings(got)) = client.replies.get(&12).cloned() else {
        panic!("not the settings: {:?}", client.replies.get(&12));
    };
    assert_eq!(got.settings, pill_proto::settings_json()["settings"]);
    let memory = got.settings.as_array().unwrap().iter().find(|s| s["name"] == "Memory" && s["scope"] == "project").expect("a project's memory");
    assert_eq!(memory["commands"][0]["name"], "project.set_memory");
    assert!(memory["commands"][0]["args"].is_object());
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_some_revisions_behind_gets_only_the_changes() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    client.reach(hub.record.rev()).await;
    let had = client.rev;
    client.send_raw(tokio_tungstenite::tungstenite::Message::Close(None)).await;

    // While it is away: a row changes, a row is made, an item closes, an
    // ask is withdrawn, a thread is archived.
    hub.record.rename(&filled.threads[3], "Renamed while away");
    let new_item = hub.record.item(&filled.outcome, "Filed while away");
    hub.record.close(&filled.items[5]);
    hub.record.ok(
        hub.record.owner(),
        Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: filled.asks[0].clone(), note: "no longer needed".into() }),
    );
    let wholes_before = hub.feed.stats().wholes;

    let mut back = client.redial(hub.addr, "owner").await;
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    back.assert_holds(&hub.record);
    assert!(back.rev > had);
    // Only what changed came, and what left was said.
    assert!(back.resets.is_empty(), "collections were sent whole: {:?}", back.resets);
    assert_eq!(hub.feed.stats().wholes, wholes_before);
    assert!(back.changes.len() <= 12, "{} changes came for five commands", back.changes.len());
    let gone = |kind: RowKind, id: String| {
        back.changes.iter().any(|change| matches!(change, Change::Gone { row, .. } if row.kind == kind && row.id == id))
    };
    assert!(gone(RowKind::Item, filled.items[5].to_string()), "the closed item was not said to be gone");
    assert!(gone(RowKind::Ask, filled.asks[0].to_string()), "the withdrawn ask was not said to be gone");
    assert!(back.rows[1].contains_key(&RowRef::new(RowKind::Item, new_item.to_string())));
    // The record was not asked: the feed's copy knew.
    assert_eq!(hub.feed.stats().record_reads, 0);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_behind_a_hub_that_was_started_again_is_answered_from_the_record() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    client.reach(hub.record.rev()).await;

    hub.record.rename(&filled.threads[4], "Renamed while away");
    hub.record.close(&filled.items[6]);
    // The hub starts again: its feed knows the rows as they are now, and
    // not what left before it started.
    let hub = hub.again(quick()).await;
    hub.record.rename(&filled.threads[5], "Renamed after the restart");
    hub.record.close(&filled.items[7]);

    let mut back = client.redial(hub.addr, "owner").await;
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    back.assert_holds(&hub.record);
    assert!(back.resets.is_empty(), "collections were sent whole: {:?}", back.resets);
    let stats = hub.feed.stats();
    assert_eq!(stats.record_reads, 1, "the record was asked once, for every collection");
    assert_eq!(stats.wholes, 0);
    for item in [&filled.items[6], &filled.items[7]] {
        assert!(!back.rows[1].contains_key(&RowRef::new(RowKind::Item, item.to_string())));
    }
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_too_far_behind_gets_the_collections_whole() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    client.reach(hub.record.rev()).await;
    let old = client.have;

    // More changes than the feed will send as changes.
    for n in 0..40 {
        hub.record.rename(&filled.threads[n % filled.threads.len()], &format!("Renamed {n}"));
    }
    for item in &filled.items[8..14] {
        hub.record.close(item);
    }
    let hub = hub.again(Config { whole_over: 10, ..quick() }).await;
    let mut back = Client::dial(hub.addr, Hello { token: "owner".into(), have: old, ..Hello::default() }).await;
    back.rows = client.rows.clone();
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    back.assert_holds(&hub.record);
    // The thread index had forty changes: whole. The open items had few:
    // as changes.
    assert!(back.resets.contains(&SyncCollection::Threads), "{:?}", back.resets);
    assert!(!back.resets.contains(&SyncCollection::Core), "{:?}", back.resets);

    // The record itself no longer knows what left that long ago.
    hub.record.keep_only(Some(5));
    let hub = hub.again(quick()).await;
    let mut back = Client::dial(hub.addr, Hello { token: "owner".into(), have: old, ..Hello::default() }).await;
    back.rows = client.rows.clone();
    back.catch_up().await;
    back.assert_holds(&hub.record);
    let mut resets = back.resets.clone();
    resets.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(resets, vec![SyncCollection::Core, SyncCollection::Open, SyncCollection::Threads]);

    // A client that says it has more than there is holds another record's
    // rows: it takes everything afresh.
    let ahead = Have::all(Revision(hub.record.rev().0 + 1_000));
    let mut lost = Client::dial(hub.addr, Hello { token: "owner".into(), have: ahead, ..Hello::default() }).await;
    lost.rows = client.rows.clone();
    lost.catch_up().await;
    lost.assert_holds(&hub.record);
    assert_eq!(lost.resets.len(), 3);
    hub.stop();
}

/// One step of a history: something a hub does all day.
fn step(record: &Record, filled: &mut Filled, n: usize) {
    let owner = record.owner.clone();
    match n % 11 {
        0 => filled.items.push(record.item(&filled.outcome, &format!("Step {n}"))),
        1 => record.rename(&filled.threads[n % filled.threads.len()], &format!("Title {n}")),
        2 => {
            // Close the oldest item still owed.
            if let Some(item) = filled.items.iter().find(|item| {
                record.find::<Item>(item.as_str()).is_some_and(|row| row.state == ItemState::Open)
            }) {
                record.close(&item.clone());
            }
        }
        3 => filled.asks.push(record.ask(&filled.threads[n % filled.threads.len()], None, &format!("Ask {n}"))),
        // Each its own title: the same ask again moments later is a retry.
        4 => filled.asks.push(record.ask(&filled.threads[n % filled.threads.len()], Some(&owner), &format!("For the owner {n}"))),
        5 => {
            // Answer the oldest ask still open.
            let open = filled.asks.iter().find(|ask| {
                record.find::<Ask>(ask.as_str()).is_some_and(|row| row.state == AskState::Open)
            });
            if let Some(ask) = open {
                record.ok(record.owner(), answer(ask, "The 17th."));
            }
        }
        6 => record.seen(&owner, &filled.threads[n % filled.threads.len()]),
        7 => record.seen(&owner, &filled.threads[(n + 1) % filled.threads.len()]),
        8 => filled.threads.push(record.thread(Some(&filled.project), &format!("Thread at {n}"))),
        9 => {
            record.ok(
                record.owner(),
                Command::NoticePost(NoticePost {
                    deliverables: Vec::new(),
                    id: None,
                    text: format!("Notice {n}"),
                    key: Some(format!("n{n}")),
                    project: Some(filled.project.clone()),
                    thread: None,
                    supersedes: Vec::new(),
                    links: Vec::new(),
                }),
            );
        }
        _ => {
            // Drop an item: it leaves what clients hold without a proof.
            if let Some(item) = filled.items.iter().rev().find(|item| {
                record.find::<Item>(item.as_str()).is_some_and(|row| row.state == ItemState::Open)
            }) {
                record.ok(
                    record.owner(),
                    Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "not needed".into() }),
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn while_commands_change_the_record_a_connected_clients_copy_equals_it_after_each_batch() {
    let hub = Hub::start(quick()).await;
    let mut filled = fill(&hub.record);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;

    // Commands in small bursts. After each burst the client reads until
    // its copy is at the record's revision, and must then hold exactly
    // the record's rows.
    let mut compared = 0;
    for burst in 0..60 {
        for n in 0..(1 + burst % 7) {
            step(&hub.record, &mut filled, burst * 7 + n);
        }
        client.reach(hub.record.rev()).await;
        client.assert_holds(&hub.record);
        compared += 1;
    }
    assert_eq!(compared, 60);
    assert!(client.resets.len() == 3, "only the first catch-up sent collections whole");
    let gone = client.changes.iter().filter(|change| matches!(change, Change::Gone { .. })).count();
    assert!(gone >= 30, "only {gone} rows were said to be gone");
    // Many batches, each one frame.
    let (frames, _) = client.by_kind["rows"];
    assert!(frames >= 60, "{frames} batches for 60 bursts");
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_reading_while_another_writes_never_holds_anything_but_the_records_rows() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;

    // A writer of its own: bursts with a pause between. Whenever the
    // client's copy and the record are at the same revision the two are
    // compared, with the writer held.
    let record = hub.record.clone();
    let hold = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let held = hold.clone();
    let writer = tokio::spawn(async move {
        let mut filled = filled;
        for burst in 0..80 {
            {
                let _held = held.lock().await;
                for n in 0..5 {
                    step(&record, &mut filled, burst * 5 + n);
                }
            }
            tokio::time::sleep(Duration::from_millis(if burst % 3 == 0 { 35 } else { 4 })).await;
        }
    });
    let mut compared = 0;
    while !writer.is_finished() {
        client.next(Duration::from_millis(50)).await;
        let _held = hold.lock().await;
        if client.rev == hub.record.rev() && !client.catching {
            client.assert_holds(&hub.record);
            compared += 1;
        }
    }
    writer.await.unwrap();
    client.reach(hub.record.rev()).await;
    client.assert_holds(&hub.record);
    assert!(compared >= 10, "the copy and the record were at one revision only {compared} times");
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_reads_nothing_for_ten_seconds_does_not_slow_the_others_and_is_made_to_catch_up() {
    // Sockets that hold little, so a client that does not read is seen to
    // take nothing, and a queue that holds little.
    let config = Config { stall: Duration::from_secs(1), queue_frames: 64, queue_bytes: 256 * 1024, ..quick() };
    let record = Record::in_memory();
    let hub = Hub::over(record, Store::default(), Tokens::default(), config, Some(32 * 1024)).await;
    let filled = fill(&hub.record);
    let mut fast = Client::dial(hub.addr, hello("owner")).await;
    let mut slow = Client::dial_with(hub.addr, hello("owner"), Some(16 * 1024)).await;
    fast.catch_up().await;
    slow.catch_up().await;
    slow.reach(hub.record.rev()).await;
    fast.keep_changes = false;
    slow.keep_changes = false;
    let slow_bytes_before = slow.bytes;

    // Ten seconds of changes, each batch a few kilobytes. The fast client
    // reads; the slow one reads nothing. For each change the fast client
    // is timed from the command to the change being in its copy.
    let started = Instant::now();
    let mut worst = Duration::ZERO;
    let mut times = Vec::new();
    let mut n = 0;
    while started.elapsed() < Duration::from_secs(10) {
        n += 1;
        let sent = Instant::now();
        for (m, thread) in filled.threads[..8].iter().enumerate() {
            hub.record.rename(thread, &noise(n * 8 + m as u64, 600));
        }
        fast.reach(hub.record.rev()).await;
        let took = sent.elapsed();
        worst = worst.max(took);
        times.push(took);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    times.sort();
    let median = times[times.len() / 2];
    println!(
        "with a client that reads nothing: {} changes reached the other in a median of {median:?}, at worst {worst:?}",
        times.len()
    );
    assert!(worst < Duration::from_millis(1_500), "the client that reads waited {worst:?} for a change");
    assert!(median < Duration::from_millis(100), "the client that reads waited {median:?} at the median");
    let fast_bytes = fast.bytes;
    fast.assert_holds(&hub.record);

    // The slow client was marked as behind, and what waited for it was
    // dropped.
    let stats = hub.feed.stats();
    assert!(stats.lagged >= 1, "the client that reads nothing was never marked as behind");

    // It reads again: what was already on its way, then one catch-up.
    slow.reach(hub.record.rev()).await;
    slow.assert_holds(&hub.record);
    assert!(slow.behind >= 1, "it was not told it had fallen behind");
    assert_eq!(slow.caught_up, 1 + slow.behind);
    let slow_bytes = slow.bytes - slow_bytes_before;
    println!(
        "the client that read: {fast_bytes} bytes; the one that did not, once it read again: {slow_bytes} bytes; \
         told it was behind {} time(s)",
        slow.behind
    );
    assert!(slow_bytes < fast_bytes / 4, "it was fed the backlog: {slow_bytes} of {fast_bytes} bytes");

    // And it is live again.
    hub.record.rename(&filled.threads[0], "After it came back");
    slow.reach(hub.record.rev()).await;
    slow.assert_holds(&hub.record);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_is_not_paired_and_a_line_that_does_not_say_hello_are_refused() {
    let hub = Hub::start(Config { hello_within: Duration::from_millis(300), ..quick() }).await;
    let mut unknown = Client::dial(hub.addr, hello("not a token")).await;
    unknown.read_for(Duration::from_secs(2)).await;
    assert_eq!(unknown.bye.as_ref().map(|bye| bye.why), Some(ByeWhy::Token));
    assert!(unknown.closed && unknown.welcomed.is_none() && unknown.held() == 0);

    // A first frame that is not a hello.
    let mut rude = Client::dial(hub.addr, hello("owner")).await;
    rude.read_for(Duration::from_millis(100)).await;
    assert!(rude.welcomed.is_some());
    let socket = tokio::net::TcpStream::connect(hub.addr).await.unwrap();
    let (mut raw, _) = tokio_tungstenite::client_async(format!("ws://{}/", hub.addr), socket).await.unwrap();
    use futures_util::{SinkExt, StreamExt};
    let ping = pill_sync::codec::encode(&ClientFrame::Ping(Default::default()), Default::default());
    raw.send(tokio_tungstenite::tungstenite::Message::Binary(ping.to_vec())).await.unwrap();
    let Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(reply))) = raw.next().await else {
        panic!("no goodbye came");
    };
    let FeedFrame::Bye(bye) = pill_sync::codec::decode::<FeedFrame>(&reply, 1 << 20).unwrap() else {
        panic!("not a goodbye");
    };
    assert_eq!(bye.why, ByeWhy::Hello);

    // A line that says nothing.
    let socket = tokio::net::TcpStream::connect(hub.addr).await.unwrap();
    let (mut silent, _) = tokio_tungstenite::client_async(format!("ws://{}/", hub.addr), socket).await.unwrap();
    let Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(reply))) = silent.next().await else {
        panic!("no goodbye came");
    };
    let FeedFrame::Bye(bye) = pill_sync::codec::decode::<FeedFrame>(&reply, 1 << 20).unwrap() else {
        panic!("not a goodbye");
    };
    assert_eq!(bye.why, ByeWhy::Hello);
    assert!(hub.feed.stats().refused >= 3);

    // A ping is answered, and a frame of a kind not known is passed over.
    rude.send(ClientFrame::Ping(pill_proto::client::Ping { n: 41 })).await;
    let later = pill_sync::codec::pack(br#"{"t":"from_a_later_version","x":1}"#, Default::default());
    rude.send_raw(tokio_tungstenite::tungstenite::Message::Binary(later.to_vec())).await;
    rude.send(ClientFrame::Ping(pill_proto::client::Ping { n: 42 })).await;
    assert!(rude.until(Duration::from_secs(5), |c| c.pongs.len() == 2).await);
    assert_eq!(rude.pongs, vec![41, 42]);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_the_hub_cannot_check_just_now_is_never_told_it_is_no_paired_devices() {
    let hub = Hub::start(quick()).await;

    // A token that is no paired device's: told so, with 4001, as before.
    let mut unknown = Client::dial(hub.addr, hello("not a token")).await;
    assert!(unknown.until(Duration::from_secs(5), |c| c.closed).await, "the line ends");
    assert_eq!(unknown.bye.as_ref().map(|bye| bye.why), Some(ByeWhy::Token));
    assert_eq!(unknown.close.as_ref().map(|(code, _)| *code), Some(4001));

    // The record cannot be read just now: a paired device is told to dial
    // again, never that its token is no paired device's.
    hub.tokens.unreadable(Some("the record's writer has stopped"));
    let mut owner = Client::dial(hub.addr, hello("owner")).await;
    assert!(owner.until(Duration::from_secs(5), |c| c.closed).await, "the line ends");
    let bye = owner.bye.clone().expect("a goodbye");
    assert_eq!(bye.why, ByeWhy::Stopping, "{bye:?}");
    assert!(bye.reason.contains("the record's writer has stopped"), "{bye:?}");
    let (code, _) = owner.close.clone().expect("a close frame");
    assert_eq!(code, 1001, "a close a client dials again after, never 4001");
    assert!(owner.welcomed.is_none());
    // A token no device holds is still known to be nobody's (the hub
    // needs no record read for it): 4001, as before.
    let mut stranger = Client::dial(hub.addr, hello("not a token")).await;
    assert!(stranger.until(Duration::from_secs(5), |c| c.closed).await, "the line ends");
    assert_eq!(stranger.bye.as_ref().map(|bye| bye.why), Some(ByeWhy::Token));
    assert_eq!(stranger.close.as_ref().map(|(code, _)| *code), Some(4001));

    // Once it reads again, the same token is welcomed: it was never dropped.
    hub.tokens.unreadable(None);
    let mut again = Client::dial(hub.addr, hello("owner")).await;
    again.catch_up().await;
    assert!(again.welcomed.is_some() && again.bye.is_none());
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_in_parts_sends_core_then_a_first_screen_then_the_thread_index_then_the_rest() {
    let warmth = Warmth { most: 4, ..Warmth::default() };
    let hub = Hub::start(Config { warmth, ..quick() }).await;
    let filled = fill(&hub.record);
    let other = hub.record.project("Another");
    let elsewhere: Vec<ThreadId> = (0..5).map(|n| hub.record.thread(Some(&other), &format!("Other {n}"))).collect();
    hub.record.seen(&hub.record.owner, &elsewhere[0]);
    for thread in filled.threads.iter().chain(&elsewhere) {
        hub.store.fill(thread, 30, 10);
    }
    hub.level().await;
    let on_screen = Hello { token: "owner".into(), project: Some(filled.project.clone()), parts: true, ..Hello::default() };
    let mut client = Client::dial(hub.addr, on_screen).await;
    client.catch_up().await;
    client.reach(hub.record.rev()).await;

    let parts: Vec<Option<Part>> = client.parts_seen.iter().map(|(part, _, _)| *part).collect();
    assert_eq!(parts, vec![Some(Part::Core), Some(Part::First), Some(Part::Threads), None]);
    let at = |n: usize| client.parts_seen[n].1;
    let in_project = |thread: &ThreadId| filled.threads[..filled.in_project].contains(thread);
    let thread_of = |change: &Change| -> Option<ThreadId> {
        match change {
            Change::Put { row: AnyRow::Thread(thread) } => Some(thread.id.clone()),
            Change::Put { row: AnyRow::Seen(seen) } => ThreadId::parse(&seen.row.id).ok(),
            _ => None,
        }
    };
    // Core first, whole.
    assert!(client.changes[..at(0)].iter().all(|c| place(c.row_ref().kind) == Some(0)));
    assert!(client.changes[at(0)..].iter().all(|c| place(c.row_ref().kind) != Some(0)));
    // Then what a first screen draws: the asks, and the threads of the
    // project on screen with what was seen of them.
    let first = &client.changes[at(0)..at(1)];
    // The hidden workers the hub opened with the project's Hive for the
    // closes are the project's threads too.
    let hidden_here = |change: &Change| matches!(change, Change::Put { row: AnyRow::Thread(t) } if t.origin.is_hidden_hub() && t.project.as_ref() == Some(&filled.project));
    for change in first {
        match change.row_ref().kind {
            RowKind::Ask => {}
            RowKind::Thread | RowKind::Seen => {
                assert!(thread_of(change).is_some_and(|t| in_project(&t)) || hidden_here(change), "{} came with the first screen", change.row_ref())
            }
            other => panic!("a {other:?} row came with the first screen"),
        }
    }
    assert_eq!(first.iter().filter(|c| c.row_ref().kind == RowKind::Ask).count(), filled.asks.len());
    assert_eq!(first.iter().filter(|c| c.row_ref().kind == RowKind::Thread && !hidden_here(c)).count(), filled.in_project);
    // The hidden workers at rest are no discussion a first screen lists:
    // they come with the rest of the index, as do archived threads (only
    // only one running would come first).
    let workers = first.iter().filter(|c| hidden_here(c)).count();
    let (_, record_copy) = hub.record.copy();
    let hidden = record_copy[2].values().filter(|row| matches!(row, AnyRow::Thread(t) if t.origin.is_hidden_hub())).count();
    let hidden_running = record_copy[2]
        .values()
        .filter(|row| matches!(row, AnyRow::Thread(t) if t.origin.is_hidden_hub() && t.project.as_ref() == Some(&filled.project) && t.state == ThreadState::Running))
        .count();
    assert!(hidden > 0, "the closes opened no check-in");
    assert_eq!(workers, hidden_running, "a hidden worker at rest came with the first screen");
    // Then the rest of the thread index; then the rest.
    for change in &client.changes[at(1)..at(2)] {
        assert!(matches!(change.row_ref().kind, RowKind::Thread | RowKind::Seen), "{} came with the index", change.row_ref());
        assert!(!thread_of(change).is_some_and(|t| in_project(&t)));
    }
    assert_eq!(client.changes[at(1)..at(2)].iter().filter(|c| c.row_ref().kind == RowKind::Thread).count(), 6 + hidden - workers);
    assert!(client.changes[at(2)..at(3)].iter().all(|c| place(c.row_ref().kind) == Some(1) && c.row_ref().kind != RowKind::Ask));

    // Every thread row came cut to what a list draws; the copy is the
    // record's with those rows cut.
    assert_eq!(client.slim.len(), filled.threads.len() + elsewhere.len() + hidden);
    client.assert_holds(&hub.record);

    // The warm threads and their pieces come after the catch-up.
    let caught_at = client.parts_seen[3].2;
    assert!(client.until(Duration::from_secs(10), |c| c.first_pieces.is_some()).await, "no warm pieces came");
    assert!(client.first_warm.is_some_and(|n| n > caught_at), "warm at frame {:?}, caught up at {caught_at}", client.first_warm);
    assert!(client.first_pieces.is_some_and(|n| n > caught_at));

    // A row asked for whole comes whole; a thread the hub does not hold
    // is left out.
    let (_, record) = hub.record.copy();
    let wanted = filled.threads[2].clone();
    let unknown = ThreadId::from_ulid(ulid::Ulid::from_parts(1, 1));
    client.send(ClientFrame::Get(GetRequest { req: 9, what: Wanted::Threads { threads: vec![wanted.clone(), unknown] } })).await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&9)).await, "no answer to the get");
    let Some(FeedFrame::Got(got)) = client.replies.get(&9) else { panic!("{:?}", client.replies.get(&9)) };
    let key = RowRef::new(RowKind::Thread, wanted.to_string());
    assert_eq!(got.rows, vec![record[2][&key].clone()]);
    assert!(client.slim.contains(&key), "the row held is cut");

    // A row that changes comes whole, and is held whole from then on.
    hub.record.rename(&wanted, "Renamed");
    client.reach(hub.record.rev()).await;
    assert!(!client.slim.contains(&key));
    client.assert_holds(&hub.record);

    // Taken whole, nothing is cut and there are no parts.
    let mut whole = Client::dial(hub.addr, hello("owner")).await;
    whole.catch_up().await;
    whole.reach(hub.record.rev()).await;
    assert_eq!(whole.parts_seen.iter().map(|(part, _, _)| *part).collect::<Vec<_>>(), vec![None]);
    assert!(whole.slim.is_empty());
    whole.assert_holds(&hub.record);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_in_parts_cut_short_resumes_after_the_last_part_whole() {
    let hub = Hub::start(quick()).await;
    let filled = fill(&hub.record);
    hub.level().await;
    let on_screen = Hello { token: "owner".into(), project: Some(filled.project.clone()), parts: true, ..Hello::default() };
    let mut client = Client::dial(hub.addr, on_screen).await;
    client.catch_up().await;
    let rev = client.rev;
    // As if the line dropped after the thread index: core and threads are
    // held at the catch-up's revision, open is not.
    let have = Have { core: rev, open: Revision::ZERO, threads: rev };
    let again = Hello { token: "owner".into(), have, project: Some(filled.project.clone()), parts: true, ..Hello::default() };
    let mut back = Client::dial(hub.addr, again).await;
    back.rows = client.rows.clone();
    back.slim = client.slim.clone();
    back.rows[1].clear();
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    assert_eq!(back.resets, vec![SyncCollection::Open], "only what was not whole came again");
    back.assert_holds(&hub.record);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_health_row_comes_after_welcome_and_when_it_changes_at_most_once_a_second() {
    use pill_proto::client::{Health, PlaceHealth};
    let hub = Hub::start(quick()).await;
    let row = |well: bool, at: i64| Health {
        well,
        at: at as _,
        places: vec![PlaceHealth { kind: "hub".into(), name: "the hub".into(), up: true, ..PlaceHealth::default() }],
        ..Health::default()
    };
    // Before the hub has one, a client is sent none.
    let mut early = Client::dial(hub.addr, hello("owner")).await;
    early.catch_up().await;
    assert!(early.health.is_empty());

    hub.feed.health(row(true, 1));
    assert!(early.until(Duration::from_secs(3), |c| c.health.len() == 1).await, "the first row came at once");
    // A client that dials now is sent the row the hub has.
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    assert_eq!(client.health.iter().map(|(_, h)| h.at).collect::<Vec<_>>(), vec![1]);

    // Changes in quick succession: at most one a second, the last one sent.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    for at in 2..=5 {
        hub.feed.health(row(at % 2 == 0, at));
    }
    assert!(client.until(Duration::from_secs(5), |c| c.health.last().is_some_and(|(_, h)| h.at == 5)).await, "{:?}", client.health);
    let sent: Vec<_> = client.health.iter().map(|(_, h)| h.at).collect();
    // The first change goes at once, the rest wait their second together.
    assert!(sent[0] == 1 && sent.len() <= 3, "sent {sent:?}");
    for pair in client.health.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= Duration::from_millis(900), "two rows within a second: {sent:?}");
    }
    assert_eq!(client.health.last().unwrap().1, row(false, 5));
    // The same row again sends nothing.
    let count = client.health.len();
    hub.feed.health(row(false, 5));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    client.settle().await;
    assert_eq!(client.health.len(), count);
    assert!(client.broken.is_empty());
    hub.stop();
}

/// Reads that take minutes (a Memory answer) never hold up the client's
/// line: with more of them than may go at once, a ping is still answered
/// at once, and each read is answered when it is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_reads_never_hold_up_the_line() {
    let hub = Hub::start(quick()).await;
    hub.record.asks_take(Duration::from_secs(4));
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    let reads = 2 * Config::default().reads_at_once as u64 + 2;
    for req in 1..=reads {
        client.send(ClientFrame::Get(GetRequest { req, what: Wanted::Read { name: "memory.ask".into(), args: serde_json::json!({}) } })).await;
    }
    let asked = Instant::now();
    client.settle().await;
    assert!(asked.elapsed() < Duration::from_secs(3), "a ping waited behind the reads: {:?}", asked.elapsed());
    assert!(client.until(Duration::from_secs(30), |client| (1..=reads).all(|req| client.replies.contains_key(&req))).await, "every read is answered");
}
