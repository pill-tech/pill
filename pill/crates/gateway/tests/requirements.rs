//! What the gateway must do, as the architecture lists it under "What the
//! gateway must do". Eleven requirements, each held by the tests whose
//! names begin with its number.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use pill_gateway::credentials::Keeper;
use pill_gateway::format::Format;
use pill_gateway::hub::{
    AccountView, Credential, CredentialError, Credentials, Ended, Fut, RequestRecord, Secret,
    Usage, Why,
};
use pill_gateway::memory::MemoryHub;
use pill_gateway::{Config, Gateway, LEDGER_THREAD};
use pill_proto::{AccountKind, AccountState, ModelLock};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// 1. A request's deadline is kept by something that does not depend on the
//    loop carrying the data. A stuck worker is noticed from outside,
//    restarted, and its connections closed.

#[test]
fn r01_a_deadline_is_kept_outside_the_loop_that_carries_the_data() {
    let provider = Standin::start(|_, _| messages_stream());
    // The loop stops for three seconds. A request may take 400 ms.
    let world = freezing_world(vec![account("a", "messages", provider.addr)], 3_000, |c| {
        short_waits(c, 400);
        c.waits.grace_ms = 100;
        c.stuck_after_ms = 60_000;
    });
    run(async {
        let started = Instant::now();
        let reply = ask_messages(world.addr, FREEZE, true).await;
        let took = started.elapsed();
        assert!(reply.broken, "the caller was answered: {}", reply.status);
        assert!(
            took >= ms(400),
            "closed before the deadline, after {took:?}"
        );
        assert!(
            took < ms(1_500),
            "the caller was held {took:?} by a loop that had stopped"
        );
    });
    assert_eq!(world.gateway.snapshot().closed_at_deadline, 1);
    assert!(provider.seen().is_empty());
}

#[test]
fn r01_a_stuck_worker_is_noticed_from_outside_replaced_and_its_connections_closed() {
    let provider = Standin::start(|_, _| {
        vec![
            Step::Head(200, event_stream()),
            Step::Forever(event("tick", "{}"), 20),
        ]
    });
    // One worker. Its loop stops for four seconds; 300 ms is enough to give up on it.
    let world = freezing_world(vec![account("a", "messages", provider.addr)], 4_000, |c| {
        c.stuck_after_ms = 300;
    });
    let token = world.thread(1);
    let addr = world.addr;
    run(async {
        // An answer under way and a connection at rest, both on that worker.
        let its_token = token.clone();
        let under_way = tokio::spawn(async move { ask_messages(addr, &its_token, true).await });
        assert!(within(2_000, || provider.seen().len() == 1).await);
        let mut at_rest = TcpStream::connect(addr).await.unwrap();
        tokio::time::sleep(ms(100)).await;

        // The loop stops.
        let stopped_at = Instant::now();
        let freezer = tokio::spawn(async move { ask_messages(addr, FREEZE, true).await });

        // Its connections are closed from outside: the one at rest,
        assert!(
            closed_within(&mut at_rest, 2_000).await.is_some(),
            "the connection at rest stayed open"
        );
        // the answer under way,
        let reply = tokio::time::timeout(ms(2_000), under_way)
            .await
            .unwrap()
            .unwrap();
        assert!(reply.broken && !reply.pieces.is_empty());
        // and the provider's.
        assert!(
            within(2_000, || !provider.left().is_empty()).await,
            "the provider's connection stayed open"
        );

        // A new worker has its place, and answers while the old loop is still stopped.
        let bearer = format!("Bearer {token}");
        let again = ask(
            addr,
            "GET",
            "/v1/models",
            &[("authorization", bearer.as_str())],
            b"",
        )
        .await;
        assert_eq!(again.status, 200);
        assert!(
            stopped_at.elapsed() < ms(3_500),
            "answered only once the old loop ran again"
        );
        let _ = freezer.await;
    });
    let snapshot = world.gateway.snapshot();
    assert_eq!(snapshot.workers_replaced, 1);
    world.gateway.flush();
    let replaced = world.hub.reports.replaced.lock().unwrap().clone();
    assert_eq!(replaced.len(), 1);
    assert!(
        replaced[0].1 >= 300,
        "given up on after {} ms",
        replaced[0].1
    );
}

/// The one worker's beat, looked at every few milliseconds for `for_ms`:
/// how old it was at its oldest, and how many times it was seen to beat.
async fn beats(gateway: &Gateway, for_ms: u64) -> (u64, usize) {
    let until = Instant::now() + ms(for_ms);
    let (mut oldest, mut seen, mut last) = (0, 0, 0);
    while Instant::now() < until {
        let age = gateway.snapshot().workers[0].beat_age_ms;
        seen += usize::from(age < last);
        (oldest, last) = (oldest.max(age), age);
        tokio::time::sleep(ms(3)).await;
    }
    (oldest, seen)
}

#[test]
fn r01_a_worker_beats_slowly_at_rest_and_fast_the_moment_it_carries_a_request() {
    // A provider that says nothing: only the beat wakes the loop.
    let provider = Standin::start(|_, _| vec![Step::Hang]);
    let world = World::start(vec![account("a", "messages", provider.addr)], |c| c.workers = 1);
    let token = world.thread(1);
    let addr = world.addr;
    run(async {
        tokio::time::sleep(ms(300)).await;
        let (oldest, seen) = beats(&world.gateway, 2_000).await;
        // Every 25 ms, it would have been 80.
        assert!(seen <= 12, "at rest it beat {seen} times in two seconds");
        assert!((300..1_500).contains(&oldest), "at rest its oldest beat was {oldest} ms");
        assert!(world.gateway.snapshot().ok);

        let asking = tokio::spawn(async move { ask_messages(addr, &token, true).await });
        assert!(within(2_000, || provider.seen().len() == 1).await);
        let (oldest, seen) = beats(&world.gateway, 1_000).await;
        assert!(seen >= 15, "carrying a request it beat {seen} times in a second");
        assert!(oldest < 300, "carrying a request its oldest beat was {oldest} ms");

        // Its caller leaves, and it rests again.
        asking.abort();
        assert!(within(2_000, || world.gateway.snapshot().in_flight == 0).await);
        tokio::time::sleep(ms(300)).await;
        let (_, seen) = beats(&world.gateway, 2_000).await;
        assert!(seen <= 12, "at rest again it beat {seen} times in two seconds");
    });
}

/// Asks on a connection kept from an earlier request, once the worker has
/// rested well past a slow beat, something that holds its loop.
async fn held_after_a_rest(world: &World) -> TcpStream {
    let bearer = |token: &str| format!("GET /v1/models HTTP/1.1\r\nhost: gateway.test\r\nauthorization: Bearer {token}\r\n\r\n");
    let mut kept = TcpStream::connect(world.addr).await.unwrap();
    kept.write_all(bearer(&world.thread(1)).as_bytes()).await.unwrap();
    assert_eq!(read_answer(&mut kept, 2_000).await.0, 200);
    tokio::time::sleep(ms(1_300)).await;
    kept.write_all(bearer(FREEZE).as_bytes()).await.unwrap();
    kept
}

#[test]
fn r01_a_worker_held_just_under_the_limit_after_a_rest_is_not_replaced() {
    let provider = Standin::start(|_, _| messages_whole());
    let world = freezing_world(vec![account("a", "messages", provider.addr)], 1_700, |c| c.workers = 1);
    run(async {
        // Counted from a slow beat, up to 500 ms before, it would be.
        let mut kept = held_after_a_rest(&world).await;
        let (status, _) = read_answer(&mut kept, 5_000).await;
        assert!(status >= 400, "a token nobody has was answered {status}");
    });
    assert_eq!(world.gateway.snapshot().workers_replaced, 0);
}

#[test]
fn r01_a_worker_stuck_after_a_rest_is_replaced_at_two_seconds() {
    let provider = Standin::start(|_, _| messages_whole());
    let world = freezing_world(vec![account("a", "messages", provider.addr)], 4_000, |c| c.workers = 1);
    assert_eq!(world.gateway.snapshot().workers.len(), 1);
    run(async {
        let mut kept = held_after_a_rest(&world).await;
        let held = Instant::now();
        assert!(closed_within(&mut kept, 3_500).await.is_some(), "the held connection stayed open");
        let after = held.elapsed();
        assert!(after >= ms(1_950) && after < ms(2_500), "closed after {after:?}");
    });
    assert_eq!(world.gateway.snapshot().workers_replaced, 1);
    world.gateway.flush();
    let replaced = world.hub.reports.replaced.lock().unwrap().clone();
    assert!((2_000..2_500).contains(&replaced[0].1), "given up on after {} ms", replaced[0].1);
}

// 2. Every loop that reads a stream looks at the clock itself, gives way to
//    others, and holds a bounded amount. Nothing waits for an unbounded
//    opening part of a stream before passing it on.

/// A provider whose streamed answers never stop coming, as fast as the
/// line takes them, and whose whole answers are short.
fn flood() -> Standin {
    Standin::start(|seen, _| {
        if String::from_utf8_lossy(&seen.body).contains("\"stream\":true") {
            vec![
                Step::Head(
                    200,
                    vec![("content-type", "application/octet-stream".into())],
                ),
                Step::Forever(vec![b'x'; 64 * 1024], 0),
            ]
        } else {
            messages_whole()
        }
    })
}

#[test]
fn r02_a_stream_loop_holds_a_bounded_amount_and_gives_way_to_others() {
    let provider = flood();
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let token = world.thread(1);
    let addr = world.addr;
    run(async {
        // One caller takes a flood as fast as it can, for a second and a half.
        let its_token = token.clone();
        let flooded = tokio::spawn(async move { take_for(addr, &its_token, 1_500).await });
        tokio::time::sleep(ms(200)).await;
        // On the same worker, other requests are answered meanwhile.
        let mut slowest = Duration::ZERO;
        for _ in 0..10 {
            let reply = ask_messages(addr, &token, false).await;
            assert_eq!(reply.status, 200);
            slowest = slowest.max(reply.ended_after);
        }
        let carried: usize = flooded.await.unwrap().iter().map(|(_, n)| n).sum();
        assert!(
            carried > 16 * 1024 * 1024,
            "only {carried} bytes were carried"
        );
        assert!(
            slowest < ms(300),
            "a request waited {slowest:?} behind the flood"
        );
    });
    // Eight pieces of at most 64 KiB wait at once, and one is in hand.
    let most = world.gateway.snapshot().held_most;
    assert!(most <= 9 * 64 * 1024, "{most} bytes were held at once");
}

#[test]
fn r02_a_stream_loop_looks_at_the_clock_itself() {
    let provider = flood();
    let world = World::start(vec![account("a", "messages", provider.addr)], |c| {
        c.waits.caller_stall_ms = 300;
    });
    let token = world.thread(1);
    run(async {
        // A caller that asks and then takes nothing. The provider never
        // stops sending, so no silence ever comes to wake a timer.
        let mut caller = TcpStream::connect(world.addr).await.unwrap();
        caller
            .write_all(&raw_post(
                "/v1/messages",
                &token,
                &messages_body(MODEL, true),
            ))
            .await
            .unwrap();
        let let_go = within(5_000, || {
            world
                .hub
                .usage
                .records()
                .iter()
                .any(|r| r.ended == Ended::CallerStalled)
        })
        .await;
        assert!(let_go, "the caller that took nothing was never let go");
        // Everything for it stopped: the provider's connection is closed
        // and nothing is held.
        assert!(within(2_000, || provider.left().len() == 1).await);
        assert!(within(2_000, || world.gateway.snapshot().held_now == 0).await);
        drop(caller);
    });
    let most = world.gateway.snapshot().held_most;
    assert!(most <= 9 * 64 * 1024, "{most} bytes were held at once");
}

#[test]
fn r02_an_unbounded_opening_part_is_passed_on_as_it_arrives() {
    // The answer opens with notes, one every 20 ms, and never gets to its text.
    let note = event("thinking", r#"{"type":"thinking","text":"still thinking"}"#);
    let provider = Standin::start(move |_, _| {
        vec![
            Step::Head(200, event_stream()),
            Step::Forever(note.clone(), 20),
        ]
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let token = world.thread(1);
    run(async {
        let reads = take_for(world.addr, &token, 800).await;
        let first = reads.first().expect("nothing was passed on").0;
        assert!(first < ms(300), "the first piece came after {first:?}");
        assert!(reads.len() >= 15, "only {} pieces in 800 ms", reads.len());
        let longest_gap = reads.windows(2).map(|w| w[1].0 - w[0].0).max().unwrap();
        assert!(
            longest_gap < ms(250),
            "a gap of {longest_gap:?}: pieces were held back"
        );
        // The caller went away at 800 ms, and the provider's connection with it.
        assert!(within(2_000, || provider.left().len() == 1).await);
    });
    let most = world.gateway.snapshot().held_most;
    assert!(
        most <= 16 * 1024,
        "{most} bytes of an opening part were held"
    );
}

// 3. Nothing is written to disk in step with a request. Usage is written in
//    batches and counted elsewhere.

/// A place records are written to that is slow, as a disk can be.
#[derive(Default)]
struct SlowUsage {
    writes: Mutex<Vec<(String, usize)>>,
}

impl Usage for SlowUsage {
    fn write(&self, batch: &[RequestRecord]) {
        std::thread::sleep(ms(300));
        let thread = std::thread::current().name().unwrap_or_default().to_owned();
        self.writes.lock().unwrap().push((thread, batch.len()));
    }
}

#[test]
fn r03_nothing_is_written_in_step_with_a_request() {
    let provider = Standin::start(|_, _| messages_whole());
    let slow = Arc::new(SlowUsage::default());
    let usage = slow.clone();
    let world = World::start_with(
        MemoryHub::default(),
        vec![account("a", "messages", provider.addr)],
        |_| {},
        move |hub| {
            let mut wired = hub.hub();
            wired.usage = usage;
            wired
        },
    );
    let token = world.thread(1);
    run(async {
        // Each write takes 300 ms. Twenty requests take nowhere near twenty writes' time.
        let started = Instant::now();
        for _ in 0..20 {
            let reply = ask_messages(world.addr, &token, false).await;
            assert_eq!(reply.status, 200);
            assert!(
                reply.ended_after < ms(250),
                "a request took {:?}",
                reply.ended_after
            );
        }
        assert!(started.elapsed() < ms(3_000));
    });
    world.gateway.flush();
    let writes = slow.writes.lock().unwrap().clone();
    assert_eq!(
        writes.iter().map(|(_, n)| n).sum::<usize>(),
        20,
        "{writes:?}"
    );
    assert!(writes.len() < 20, "one write for each request: {writes:?}");
    assert!(
        writes.iter().all(|(thread, _)| thread == LEDGER_THREAD),
        "{writes:?}"
    );
}

// 4. Time is measured from the moment a connection is accepted, with the
//    wait before work began recorded apart.

#[test]
fn r04_time_is_counted_from_accept_and_the_wait_is_recorded_apart() {
    let provider = Standin::start(|_, _| messages_whole());
    let world = freezing_world(vec![account("a", "messages", provider.addr)], 500, |_| {});
    let token = world.thread(1);
    let addr = world.addr;
    let (unhurried, late) = run(async {
        let unhurried = ask_messages(addr, &token, false).await;
        // The one worker's loop stops for half a second, and a request arrives meanwhile.
        let freezer = tokio::spawn(async move { ask_messages(addr, FREEZE, false).await });
        tokio::time::sleep(ms(100)).await;
        let late = ask_messages(addr, &token, false).await;
        let _ = freezer.await;
        (unhurried, late)
    });
    assert_eq!((unhurried.status, late.status), (200, 200));
    let records = world.records(3);
    let mine: Vec<&RequestRecord> = records
        .iter()
        .filter(|r| r.thread == Some(thread_id(1)))
        .collect();
    assert_eq!(mine.len(), 2);
    assert!(
        mine[0].queued_ms < 100,
        "an unhurried request waited {} ms",
        mine[0].queued_ms
    );
    // The late one waited for the loop, and its record says so.
    let record = mine[1];
    assert!(
        record.queued_ms >= 250,
        "the wait was recorded as {} ms",
        record.queued_ms
    );
    assert!(record.total_ms >= record.queued_ms);
    assert!(record.first_byte_ms.unwrap() >= record.queued_ms);
    // The gateway's total and the caller's own count agree: nothing was left out.
    let callers = late.ended_after.as_millis() as u64;
    assert!(
        record.total_ms + 100 >= callers,
        "gateway {} ms, caller {callers} ms",
        record.total_ms
    );
}

// 5. A slow answer is not retried and does not lock an account. When the
//    caller leaves, everything for that request stops. Retries and moves
//    have a budget.

#[test]
fn r05_a_slow_answer_is_not_sent_again_and_is_not_held_against_the_account() {
    let provider = Standin::start(|_, number| {
        let mut steps = if number == 0 {
            vec![Step::Sleep(2_000)]
        } else {
            vec![]
        };
        steps.extend(messages_stream());
        steps
    });
    // A streamed answer's first byte is waited for 300 ms. The request's
    // whole time is far longer, so that on a busy machine it is still the
    // first byte's wait that runs out, and not the whole.
    let world = World::start(vec![account("a", "messages", provider.addr)], |c| {
        short_waits(c, 400);
        c.waits.total_ms = 2_000;
    });
    let token = world.thread(1);
    run(async {
        let slow = ask_messages(world.addr, &token, true).await;
        assert_eq!(slow.status, 504);
        assert_eq!(slow.header("x-pill-origin"), Some("provider"));
        assert_eq!(slow.json()["error"]["code"], "provider_slow");
        assert!(slow.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not sent again"));
        assert!(
            slow.ended_after >= ms(300) && slow.ended_after < ms(1_000),
            "{:?}",
            slow.ended_after
        );
        // It stopped for the provider too.
        assert!(within(1_000, || provider.left().len() == 1).await);
        // Nothing is held against the account: the next request goes straight to it.
        let next = ask_messages(world.addr, &token, true).await;
        assert_eq!(next.status, 200);
        assert!(next.ended_after < ms(300));
    });
    assert_eq!(provider.seen().len(), 2, "the slow request was sent again");
    assert!(world.hub.accounts.learnings().is_empty());
    let account = world.hub.accounts.get("a").unwrap();
    assert!(account.locks.is_empty() && account.state == AccountState::Ok);
    let records = world.records(2);
    assert_eq!((records[0].ended, records[0].attempts), (Ended::Slow, 1));
    assert_eq!((records[1].ended, records[1].attempts), (Ended::Done, 1));
}

#[test]
fn r05_when_the_caller_leaves_everything_for_the_request_stops() {
    let provider = Standin::start(|_, number| {
        if number == 0 {
            vec![Step::Hang]
        } else {
            vec![
                Step::Head(200, event_stream()),
                Step::Forever(event("tick", "{}"), 20),
            ]
        }
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let token = world.thread(1);
    run(async {
        // Before any answer has come.
        let mut early = TcpStream::connect(world.addr).await.unwrap();
        early
            .write_all(&raw_post(
                "/v1/messages",
                &token,
                &messages_body(MODEL, true),
            ))
            .await
            .unwrap();
        assert!(within(2_000, || provider.seen().len() == 1).await);
        drop(early);
        assert!(
            within(1_000, || provider.left().len() == 1).await,
            "the provider was left waiting"
        );

        // In the middle of an answer.
        let reads = take_for(world.addr, &token, 300).await;
        assert!(reads.len() >= 3);
        assert!(
            within(1_000, || provider.left().len() == 2).await,
            "the provider was left sending"
        );
        let idle = within(1_000, || {
            let now = world.gateway.snapshot();
            now.in_flight == 0 && now.answers_under_way == 0 && now.held_now == 0
        })
        .await;
        assert!(idle, "{:?}", world.gateway.snapshot());
    });
    let records = world.records(2);
    assert_eq!(
        records.iter().map(|r| r.ended).collect::<Vec<_>>(),
        [Ended::CallerLeft, Ended::CallerLeft]
    );
    assert!(world.hub.accounts.learnings().is_empty());
}

#[test]
fn r05_retries_have_a_budget() {
    // "Try again at once", every time.
    let busy = br#"{"error":"busy"}"#;
    let provider = Standin::start(move |_, _| {
        vec![Step::Whole(
            429,
            vec![("retry-after", "0".into())],
            busy.to_vec(),
        )]
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, false));
    // Three sends and no more; then the provider's own answer, as it came.
    assert_eq!(provider.seen().len(), 3);
    assert_eq!(reply.status, 429);
    assert_eq!(reply.body(), busy);
    assert_eq!(reply.header("x-pill-origin"), Some("provider"));
    assert_eq!(world.records(1)[0].attempts, 3);
}

#[test]
fn r05_moves_have_a_budget() {
    let busy = |name: &'static str| {
        Standin::start(move |_, _| {
            vec![Step::Whole(
                429,
                vec![("retry-after", "3600".into())],
                format!("busy at {name}").into_bytes(),
            )]
        })
    };
    let (a, b, c) = (busy("a"), busy("b"), busy("c"));
    let world = World::start(
        vec![
            account("a", "messages", a.addr),
            account("b", "messages", b.addr),
            account("c", "messages", c.addr),
        ],
        |_| {},
    );
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, false));
    // On "a", locked for an hour; moved to "b", locked too; and there it
    // stops. One request moves its thread once.
    assert_eq!((a.seen().len(), b.seen().len(), c.seen().len()), (1, 1, 0));
    assert_eq!(reply.status, 429);
    assert_eq!(reply.text(), "busy at b");
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 2);
    assert_eq!(
        (bindings[0].account.as_str(), &bindings[0].from),
        ("a", &None)
    );
    assert_eq!(
        (bindings[1].account.as_str(), bindings[1].from.as_deref()),
        ("b", Some("a"))
    );
    assert!(matches!(bindings[1].why, Why::Locked { .. }));
    assert_eq!(world.records(1)[0].moved_from.as_deref(), Some("a"));
}

// 6. An error says where it came from, the hub or the provider, and a
//    provider's error passes through unchanged. A fault in a request is not
//    held against the account. "No room" is never answered as "not found":
//    a short lock waits, a long one answers "try again after".

#[test]
fn r06_an_error_says_where_it_came_from_and_a_providers_passes_through_unchanged() {
    let theirs =
        br#"{"type":"error","error":{"type":"invalid_request_error","message":"too long by far"}}"#;
    let provider = Standin::start(move |_, _| {
        let headers = vec![
            ("content-type", "application/json".into()),
            ("x-their-id", "req-77".into()),
        ];
        vec![Step::Whole(400, headers, theirs.to_vec())]
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let token = world.thread(1);
    run(async {
        // The provider's error: as it came, and marked as the provider's.
        let reply = ask_messages(world.addr, &token, false).await;
        assert_eq!(reply.status, 400);
        assert_eq!(reply.body(), theirs);
        assert_eq!(reply.header("x-their-id"), Some("req-77"));
        assert_eq!(reply.header("x-pill-origin"), Some("provider"));

        // The gateway's own: it says so in the header, in the body and in the words.
        let reply = ask(
            world.addr,
            "POST",
            "/v1/messages",
            &[],
            messages_body(MODEL, false).as_bytes(),
        )
        .await;
        assert_eq!(reply.status, 401);
        assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
        assert_eq!(reply.json()["error"]["origin"], "gateway");
        assert!(reply.json()["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("pill.dev gateway: "));

        // A fault in the request is not held against the account: the next goes to it at once.
        let again = ask_messages(world.addr, &token, false).await;
        assert_eq!(again.status, 400);
    });
    assert_eq!(provider.seen().len(), 2);
    assert!(world.hub.accounts.learnings().is_empty());
    let account = world.hub.accounts.get("a").unwrap();
    assert!(account.locks.is_empty() && account.state == AccountState::Ok);
    let records = world.records(3);
    let origins: Vec<String> = records
        .iter()
        .map(|r| format!("{} {:?}", r.status, r.origin))
        .collect();
    assert_eq!(origins, ["400 Provider", "401 Gateway", "400 Provider"]);
}

#[test]
fn r06_no_room_is_never_answered_as_not_found() {
    let provider = Standin::start(|_, _| messages_whole());
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let token = world.thread(1);
    let accounts = world.hub.accounts.clone();
    run(async {
        // A long lock: "try again after", with the time.
        let lock = |until: i64| {
            vec![ModelLock {
                model: MODEL.into(),
                until,
            }]
        };
        accounts.change("a", |a| a.locks = lock(now_ms() + 3_600_000));
        let reply = ask_messages(world.addr, &token, false).await;
        assert_eq!(reply.status, 503);
        assert_eq!(reply.json()["error"]["code"], "no_room");
        let after: u64 = reply.header("retry-after").unwrap().parse().unwrap();
        assert!((3_590..=3_600).contains(&after), "retry-after {after}");

        // Signed out, and switched off: no room either, and never "not found".
        for state in [AccountState::SignIn, AccountState::Off] {
            accounts.change("a", |a| (a.locks, a.state) = (vec![], state));
            let reply = ask_messages(world.addr, &token, false).await;
            assert_eq!(reply.status, 503, "{state:?}");
            assert_eq!(reply.json()["error"]["code"], "no_room");
            assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
        }
        assert!(provider.seen().is_empty());

        // A short lock is waited for: no refusal at all.
        accounts.change("a", |a| {
            (a.locks, a.state) = (lock(now_ms() + 400), AccountState::Ok)
        });
        let reply = ask_messages(world.addr, &token, false).await;
        assert_eq!(reply.status, 200);
        assert!(
            reply.ended_after >= ms(300),
            "answered after {:?}",
            reply.ended_after
        );

        // Only a model no account lists is "not found".
        let bearer = format!("Bearer {token}");
        let body = messages_body("never-heard-of", false);
        let reply = ask(
            world.addr,
            "POST",
            "/v1/messages",
            &[("authorization", bearer.as_str())],
            body.as_bytes(),
        )
        .await;
        assert_eq!(reply.status, 404);
        assert_eq!(reply.json()["error"]["code"], "no_such_model");
    });
    assert_eq!(provider.seen().len(), 1);
    let waited = world.records(5).iter().map(|r| r.waited_ms).max().unwrap();
    assert!(waited >= 300, "the wait was recorded as {waited} ms");
}

// 7. Waiting times form one chain: the caller waits longer than the
//    hub, and the hub longer than the provider. During a long silence the
//    hub sends something to keep the line open, and the thread shows that
//    an answer is arriving and how much so far.

#[test]
fn r07_the_waits_form_one_chain_and_a_long_silence_is_filled() {
    // A chain out of order does not start.
    let mut config = Config {
        listen: vec!["127.0.0.1:0".parse().unwrap()],
        ..Config::default()
    };
    config.waits.first_byte_ms = config.waits.total_ms + 1;
    let refused = Gateway::start(config, MemoryHub::default().hub())
        .err()
        .expect("it started");
    assert!(refused.contains("first_byte_ms"), "{refused}");
    // What a caller is to be given is longer than the gateway's own at every step.
    let waits = Config::default().waits;
    let callers = waits.for_callers();
    assert!(callers.total_ms > waits.total_ms);
    assert!(
        callers.first_byte_ms > waits.first_byte_plain_ms && callers.silence_ms > waits.silence_ms
    );
    assert!(waits.first_byte_plain_ms < waits.total_ms && waits.silence_ms < waits.total_ms);

    // An answer that starts, falls silent for 1.3 s, and ends. It has
    // begun to say something before the silence: an opening that says
    // nothing yet is held back until it does, before the caller is answered.
    let first = [
        event("message_start", r#"{"type":"message_start","message":{"usage":{"input_tokens":3}}}"#),
        event("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"an"}}"#),
    ]
    .concat();
    let last = event("message_stop", r#"{"type":"message_stop"}"#);
    let (one, two) = (first.clone(), last.clone());
    let provider = Standin::start(move |_, _| {
        vec![
            Step::Head(200, event_stream()),
            Step::Piece(one.clone()),
            Step::Sleep(1_300),
            Step::Piece(two.clone()),
            Step::End,
        ]
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |c| {
        c.waits.keep_alive_ms = 100
    });
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200);
    assert!(!reply.broken);

    // During the silence something came about every 100 ms.
    let filler = pill_gateway::format::messages::Messages.keep_alive();
    let fillers = reply
        .pieces
        .iter()
        .filter(|(_, bytes)| bytes == filler)
        .count();
    assert!(fillers >= 8, "{fillers} pieces during 1.3 s of silence");
    let longest_gap = reply
        .pieces
        .windows(2)
        .map(|w| w[1].0 - w[0].0)
        .max()
        .unwrap();
    assert!(
        longest_gap < ms(400),
        "the line was quiet for {longest_gap:?}"
    );
    // Without them the answer is the provider's, byte for byte.
    let theirs: Vec<u8> = reply
        .pieces
        .iter()
        .filter(|(_, bytes)| bytes != filler)
        .flat_map(|(_, bytes)| bytes.clone())
        .collect();
    assert_eq!(theirs, [first.clone(), last.clone()].concat());

    // And the hub was told that an answer was arriving, and how much so far.
    world.gateway.flush();
    let told = world.hub.reports.arriving.lock().unwrap().clone();
    assert!(
        told.iter()
            .any(|a| a.thread == thread_id(1) && a.bytes == first.len() as u64),
        "{told:?}"
    );
    assert_eq!(
        told.last().unwrap().bytes,
        (first.len() + last.len()) as u64
    );
    // What it recorded counts the provider's bytes only.
    assert_eq!(
        world.records(1)[0].bytes_out,
        (first.len() + last.len()) as u64
    );
}

// 8. Liveness is answered off the data path, within every caller's own
//    deadline.

#[test]
fn r08_liveness_is_answered_off_the_data_path() {
    let provider = Standin::start(|_, _| messages_whole());
    let world = freezing_world(vec![account("a", "messages", provider.addr)], 1_500, |c| {
        c.stuck_after_ms = 60_000;
    });
    let live = world.gateway.live_addr().unwrap();
    let addr = world.addr;
    run(async {
        let bearer = format!("Bearer {LIVE_TOKEN}");
        let token = [("authorization", bearer.as_str())];
        let calm = ask(live, "GET", "/live", &token, b"").await;
        assert_eq!(calm.status, 200);
        assert_eq!(calm.json()["ok"], true);
        // Where the allocator can be asked, it says what the allocator has
        // in use and what it holds, so that a process that grows can be
        // told from one that holds more.
        if cfg!(all(target_os = "linux", target_env = "gnu")) {
            let memory = &calm.json()["memory"];
            let of = |name: &str| memory[name].as_u64().unwrap_or_default();
            assert!(of("in_use") > 0 && of("in_use") <= of("held"), "{memory}");
            assert!(of("resident") > 0, "{memory}");
        }

        // The one worker's loop stops for a second and a half.
        let stopped_at = Instant::now();
        let freezer = tokio::spawn(async move { ask_messages(addr, FREEZE, false).await });
        tokio::time::sleep(ms(200)).await;
        let (mut slowest, mut oldest_beat) = (Duration::ZERO, 0);
        for _ in 0..5 {
            let reply = ask(live, "GET", "/live", &token, b"").await;
            assert_eq!(reply.status, 200);
            slowest = slowest.max(reply.ended_after);
            oldest_beat =
                oldest_beat.max(reply.json()["workers"][0]["beat_age_ms"].as_u64().unwrap());
            tokio::time::sleep(ms(100)).await;
        }
        assert!(
            stopped_at.elapsed() < ms(1_400),
            "the loop was running again before the last look"
        );
        // Answered at once, each time, and it shows the loop that is not running.
        assert!(
            slowest < ms(250),
            "liveness took {slowest:?} while the loop was stopped"
        );
        assert!(
            oldest_beat >= 300,
            "the oldest beat seen was {oldest_beat} ms"
        );

        // It checks a token like every other address.
        assert_eq!(ask(live, "GET", "/live", &[], b"").await.status, 401);
        assert_eq!(
            ask(
                live,
                "GET",
                "/live",
                &[("authorization", "Bearer guess")],
                b""
            )
            .await
            .status,
            401
        );
        assert_eq!(
            ask(live, "GET", "/v1/models", &token, b"").await.status,
            404
        );
        let _ = freezer.await;
    });
}

// 9. One refresh of a sign-in runs at a time, and a result never overwrites
//    a newer one.

/// A source of credentials that counts how many renewals run at once.
struct Renewing {
    calls: AtomicUsize,
    at_once: AtomicUsize,
    most_at_once: AtomicUsize,
    /// A renewal waits here until it is let through, if this is set.
    held: Option<tokio::sync::Semaphore>,
    started: tokio::sync::Notify,
}

impl Renewing {
    fn new(held: bool) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            at_once: AtomicUsize::new(0),
            most_at_once: AtomicUsize::new(0),
            held: held.then(|| tokio::sync::Semaphore::new(0)),
            started: tokio::sync::Notify::new(),
        }
    }
}

fn credential(secret: &str, version: u64) -> Credential {
    Credential {
        secret: Secret::new(secret),
        version,
        expires_at: None,
        account_id: None,
                project: None,
    }
}

impl Credentials for Renewing {
    fn current<'a>(&'a self, _: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async { Ok(credential("old", 1)) })
    }

    fn refresh<'a>(
        &'a self,
        _: &'a AccountView,
        stale: &'a Credential,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let now = self.at_once.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_at_once.fetch_max(now, Ordering::SeqCst);
            self.started.notify_one();
            match &self.held {
                Some(gate) => gate.acquire().await.unwrap().forget(),
                None => tokio::time::sleep(ms(150)).await,
            }
            self.at_once.fetch_sub(1, Ordering::SeqCst);
            Ok(credential("new", stale.version + 1))
        })
    }
}

#[test]
fn r09_one_renewal_runs_at_a_time() {
    // The provider refuses the old credential and takes the new one.
    let provider = Standin::start(|seen, _| {
        if seen.header("x-api-key") == Some("new") {
            messages_whole()
        } else {
            vec![Step::Whole(
                401,
                json(),
                br#"{"error":"token expired"}"#.to_vec(),
            )]
        }
    });
    let source = Arc::new(Renewing::new(false));
    let credentials = source.clone();
    let signed_in = account("a", "messages", provider.addr);
    let world = World::start_with(
        MemoryHub::default(),
        vec![signed_in],
        |c| c.workers = 4,
        move |hub| {
            let mut wired = hub.hub();
            wired.credentials = credentials;
            wired
        },
    );
    let addr = world.addr;
    // Twenty requests at once, all refused, all needing the renewal.
    let tokens: Vec<String> = (1..=20).map(|n| world.thread(n)).collect();
    let statuses = run(async {
        let asks: Vec<_> = tokens
            .iter()
            .map(|token| {
                let token = token.clone();
                tokio::spawn(async move { ask_messages(addr, &token, false).await.status })
            })
            .collect();
        let mut statuses = Vec::new();
        for ask in asks {
            statuses.push(ask.await.unwrap());
        }
        statuses
    });
    assert_eq!(statuses, vec![200; 20]);
    assert_eq!(
        source.calls.load(Ordering::SeqCst),
        1,
        "more than one renewal was made"
    );
    assert_eq!(source.most_at_once.load(Ordering::SeqCst), 1);
    // Nobody was signed out over it.
    assert!(world.hub.accounts.learnings().is_empty());
}

#[test]
fn r09_a_renewal_never_overwrites_a_newer_credential() {
    let source = Arc::new(Renewing::new(true));
    let keeper = Arc::new(Keeper::new(source.clone()));
    let mut signed_in = account("a", "messages", "127.0.0.1:1".parse().unwrap());
    signed_in.kind = AccountKind::SignIn;
    run(async {
        let first = keeper.get(&signed_in, 0).await.unwrap();
        assert_eq!(first.version, 1);
        // A renewal starts, and is slow to come back.
        let (its_keeper, its_account, seen) = (keeper.clone(), signed_in.clone(), first.clone());
        let renewal = tokio::spawn(async move { its_keeper.renew(&its_account, &seen, 0).await });
        source.started.notified().await;
        // Meanwhile a person signs the account in again: a newer credential arrives another way.
        keeper.install(&signed_in, credential("signed in again", 5));
        // The slow renewal comes back with an older one.
        source.held.as_ref().unwrap().add_permits(1);
        let got = renewal.await.unwrap().unwrap();
        assert_eq!(
            got.version, 5,
            "the late renewal took the newer one's place"
        );
        assert_eq!(keeper.held("a").unwrap(), credential("signed in again", 5));

        // Forty asks for a renewal of what is now held: one renewal, one result for all.
        let before = source.calls.load(Ordering::SeqCst);
        source.held.as_ref().unwrap().add_permits(1);
        let seen = keeper.held("a").unwrap();
        let asks: Vec<_> = (0..40)
            .map(|_| {
                let (keeper, account, seen) = (keeper.clone(), signed_in.clone(), seen.clone());
                tokio::spawn(async move { keeper.renew(&account, &seen, 0).await.unwrap().version })
            })
            .collect();
        for ask in asks {
            assert_eq!(ask.await.unwrap(), 6);
        }
        assert_eq!(source.calls.load(Ordering::SeqCst), before + 1);
        assert_eq!(source.most_at_once.load(Ordering::SeqCst), 1);
    });
}

/// A source that counts what it is asked, and whose renewals fail for good.
#[derive(Default)]
struct Counted {
    currents: AtomicUsize,
    renewals: AtomicUsize,
    /// The version it hands out.
    version: AtomicUsize,
}

impl Credentials for Counted {
    fn current<'a>(&'a self, _: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        self.currents.fetch_add(1, Ordering::SeqCst);
        let version = self.version.load(Ordering::SeqCst) as u64;
        Box::pin(async move {
            tokio::time::sleep(ms(50)).await;
            Ok(credential("as it is now", version))
        })
    }

    fn refresh<'a>(
        &'a self,
        _: &'a AccountView,
        _: &'a Credential,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        self.renewals.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(CredentialError::SignIn("it was signed out".into())) })
    }
}

#[test]
fn r09_an_accounts_first_credential_is_asked_for_once() {
    let source = Arc::new(Counted::default());
    let keeper = Arc::new(Keeper::new(source.clone()));
    let account = account("a", "messages", "127.0.0.1:1".parse().unwrap());
    run(async {
        // Forty requests need it at once, and nobody holds it yet.
        let asks: Vec<_> = (0..40)
            .map(|_| {
                let (keeper, account) = (keeper.clone(), account.clone());
                tokio::spawn(async move { keeper.get(&account, 0).await.map(|c| c.version) })
            })
            .collect();
        for ask in asks {
            assert_eq!(ask.await.unwrap(), Ok(0));
        }
    });
    assert_eq!(source.currents.load(Ordering::SeqCst), 1);
}

#[test]
fn r09_an_account_signed_in_again_is_asked_for_anew() {
    let source = Arc::new(Counted::default());
    let keeper = Keeper::new(source.clone());
    let mut signed_in = account("a", "messages", "127.0.0.1:1".parse().unwrap());
    signed_in.kind = AccountKind::SignIn;
    run(async {
        let first = keeper.get(&signed_in, 0).await.unwrap();
        // It is refused, and cannot be renewed: the account needs signing
        // in again.
        let error = keeper.renew(&signed_in, &first, 1_000).await.unwrap_err();
        assert!(matches!(error, CredentialError::SignIn(_)));
        // Whoever asks soon after is told the same, and the source is not
        // asked again.
        assert!(keeper.renew(&signed_in, &first, 2_000).await.is_err());
        assert_eq!(keeper.get(&signed_in, 2_000).await.unwrap().version, 0);
        assert_eq!(source.renewals.load(Ordering::SeqCst), 1);
        assert_eq!(source.currents.load(Ordering::SeqCst), 1);

        // The hub stops offering such an account. When it is offered again
        // a while after, somebody has signed it in: what was held is let
        // go, and the source is asked for what it has now.
        source.version.store(7, Ordering::SeqCst);
        let again = keeper.get(&signed_in, 6_000).await.unwrap();
        assert_eq!(again.version, 7);
        assert_eq!(source.currents.load(Ordering::SeqCst), 2);
        assert_eq!(keeper.held("a").unwrap().version, 7);
    });
}

#[test]
fn r09_an_account_removed_and_added_again_never_keeps_the_old_credential() {
    let source = Arc::new(Counted::default());
    let keeper = Keeper::new(source.clone());
    let mut first = account("a", "messages", "127.0.0.1:1".parse().unwrap());
    first.created_rev = pill_proto::Revision(3);
    run(async {
        source.version.store(9, Ordering::SeqCst);
        assert_eq!(keeper.get(&first, 0).await.unwrap().version, 9);
        // Removed: what was held for it goes with it.
        keeper.keep_only(&[]);
        assert!(keeper.held("a").is_none());
        assert_eq!(keeper.holding(), 0);

        // Added again under the same name, with a key kept anew whose
        // version is lower than the old one's (a store that started its
        // count again): the old credential is not used.
        assert_eq!(keeper.get(&first, 0).await.unwrap().version, 9);
        let mut again = first.clone();
        again.created_rev = pill_proto::Revision(8);
        source.version.store(1, Ordering::SeqCst);
        // Never seen gone in between: still another account.
        assert_eq!(keeper.get(&again, 0).await.unwrap().version, 1);
        assert_eq!(keeper.held("a").unwrap().version, 1);
        // Or naming another credential.
        let mut renamed = again.clone();
        renamed.credential = "another".into();
        source.version.store(2, Ordering::SeqCst);
        assert_eq!(keeper.get(&renamed, 0).await.unwrap().version, 2);
        assert_eq!(source.currents.load(Ordering::SeqCst), 4);
        // Accounts still there are kept.
        keeper.keep_only(std::slice::from_ref(&renamed));
        assert_eq!(keeper.holding(), 1);
    });
}

#[test]
fn r09_a_credential_held_for_one_address_is_not_given_for_another() {
    let source = Arc::new(Counted::default());
    let keeper = Keeper::new(source.clone());
    let before = account("a", "messages", "127.0.0.1:1".parse().unwrap());
    let mut moved = before.clone();
    moved.address = "http://127.0.0.1:2".into();
    run(async {
        source.version.store(9, Ordering::SeqCst);
        assert_eq!(keeper.get(&before, 0).await.unwrap().version, 9);
        // The same account at another address: asked for anew, and its
        // version is not weighed against the one held for the other.
        source.version.store(4, Ordering::SeqCst);
        assert_eq!(keeper.get(&moved, 0).await.unwrap().version, 4);
        assert_eq!(source.currents.load(Ordering::SeqCst), 2);
        // What is held for an address goes as its account leaves it.
        keeper.keep_only(std::slice::from_ref(&moved));
        assert_eq!(keeper.holding(), 1);
        keeper.keep_only(std::slice::from_ref(&before));
        assert_eq!(keeper.holding(), 0);
    });
}

// 10. The gateway is its own process or loop, apart from everything else
//     the hub does, and can be restarted without a thread losing its
//     account. (The same across two runs of the program itself is in
//     `tests/process.rs`.)

#[test]
fn r10_a_gateway_can_be_restarted_without_a_thread_losing_its_account() {
    let north = Standin::start(|_, _| messages_whole());
    let south = Standin::start(|_, _| messages_whole());
    let hub = MemoryHub::default();
    let accounts = vec![
        account("a", "messages", north.addr),
        account("b", "messages", south.addr),
    ];

    let first = World::start_with(hub.clone(), accounts, |_| {}, |hub| hub.hub());
    let token = first.thread(1);
    assert_eq!(run(ask_messages(first.addr, &token, false)).status, 200);
    assert_eq!(hub.accounts.bound_now()[&thread_id(1)], "a");
    // The gateway stops. Nothing of it is left.
    drop(first);

    // A new one starts on the same hub. A new thread would now be put on
    // "b"; the old thread is still on "a".
    let second = World::start_with(hub.clone(), vec![], |_| {}, |hub| hub.hub());
    let newcomer = second.thread(2);
    assert_eq!(run(ask_messages(second.addr, &token, false)).status, 200);
    assert_eq!(run(ask_messages(second.addr, &newcomer, false)).status, 200);
    assert_eq!((north.seen().len(), south.seen().len()), (2, 1));
    let bindings = hub.accounts.bindings();
    assert_eq!(bindings.len(), 2, "{bindings:?}");
    assert!(
        bindings.iter().all(|b| b.from.is_none()),
        "a thread was moved: {bindings:?}"
    );
}

// 11. Every request carries a token, and it is checked on every address the
//     hub listens on, its own machine's included. The hub listens only
//     where the owner set it to.

#[test]
fn r11_it_listens_only_where_it_is_told_to() {
    // No address is a default: with none given it does not start.
    let hub = pill_gateway::memory::MemoryHub::default();
    let refused = pill_gateway::Gateway::start(pill_gateway::Config::default(), hub.hub())
        .err()
        .expect("a gateway with no address to listen on must not start");
    assert!(refused.contains("only where it is told to"), "{refused}");

    // And it takes the addresses it was given, and no other.
    let provider = Standin::start(|_, _| messages_whole());
    let world = World::start(vec![account("a", "messages", provider.addr)], |_| {});
    let addrs = world.gateway.addrs().to_vec();
    assert_eq!(addrs.len(), 1);
    assert!(addrs[0].ip().is_loopback());
}

#[test]
fn r11_every_request_carries_a_token_checked_on_every_address() {
    let provider = Standin::start(|_, _| messages_whole());
    // Two addresses, both on the gateway's own machine.
    let world = World::start(vec![account("a", "messages", provider.addr)], |c| {
        c.listen = vec![
            "127.0.0.1:0".parse().unwrap(),
            "127.0.0.1:0".parse().unwrap(),
        ];
    });
    let token = world.thread(1);
    let ended = world.thread(2);
    world.hub.threads.end(&thread_id(2));
    let addrs = world.gateway.addrs().to_vec();
    assert_eq!(addrs.len(), 2);
    let live = world.gateway.live_addr().unwrap();
    let body = messages_body(MODEL, false);

    run(async {
        let ended = format!("Bearer {ended}");
        let asked = [
            ("POST", "/v1/messages"),
            ("POST", "/v1/messages/count_tokens"),
            ("POST", "/v1/responses"),
            ("POST", "/v1/alpha/search"),
            ("GET", "/v1/models"),
            ("GET", "/anything/else"),
            ("HEAD", "/api/hello"),
        ];
        for addr in &addrs {
            for (method, path) in asked {
                let body = if method == "POST" {
                    body.as_bytes()
                } else {
                    &b""[..]
                };
                let said = |reply: &Reply| {
                    reply.json()["error"]["code"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                };
                // No token.
                let reply = ask(*addr, method, path, &[], body).await;
                assert_eq!(reply.status, 401, "{method} {path} with no token");
                assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
                if method != "HEAD" {
                    assert_eq!(said(&reply), "no_token");
                }
                // A token nobody has.
                for header in [
                    ("authorization", "Bearer made-up"),
                    ("x-api-key", "made-up"),
                ] {
                    let reply = ask(*addr, method, path, &[header], body).await;
                    assert_eq!(reply.status, 401, "{method} {path} with a made-up token");
                }
                // The token of a thread that has ended.
                let reply = ask(
                    *addr,
                    method,
                    path,
                    &[("authorization", ended.as_str())],
                    body,
                )
                .await;
                assert_eq!(
                    reply.status, 401,
                    "{method} {path} with an ended thread's token"
                );
                if method != "HEAD" {
                    assert_eq!(said(&reply), "thread_ended");
                    assert!(reply.json()["error"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("has ended"));
                }
            }
        }
        assert_eq!(ask(live, "GET", "/live", &[], b"").await.status, 401);
        assert_eq!(
            ask(
                live,
                "GET",
                "/live",
                &[("authorization", "Bearer made-up")],
                b""
            )
            .await
            .status,
            401
        );
        // None of it reached a provider.
        assert!(provider.seen().is_empty());

        // With a thread's token, each address serves.
        for addr in &addrs {
            assert_eq!(ask_messages(*addr, &token, false).await.status, 200);
        }
    });

    // The token went no further than the gateway: the provider saw the account's key.
    let seen = provider.seen();
    assert_eq!(seen.len(), 2);
    for request in &seen {
        assert_eq!(request.header("x-api-key"), Some(key_of("a").as_str()));
        assert_eq!(request.header("authorization"), None);
        assert!(!format!("{:?}", request.headers).contains(&token));
    }
    // And it listens nowhere it was not told to.
    let nowhere = Config::default();
    assert!(nowhere.listen.is_empty());
    let refused = Gateway::start(nowhere, MemoryHub::default().hub())
        .err()
        .expect("it started");
    assert!(refused.contains("no address"), "{refused}");
}
