//! A model down with no request left to try it comes back up by itself:
//! the gateway asks an address that stopped answering on its own, with no
//! tokens spent, and backs off while it gets nowhere.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_gateway::hub::ModelState;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn quick_probes(config: &mut pill_gateway::Config) {
    config.rules.probe_down_ms = 40;
    config.rules.probe_down_max_ms = 320;
    config.rules.probe_timeout_ms = 500;
}

fn state(world: &World) -> Option<ModelState> {
    world.gateway.flush();
    world.hub.reports.state_of(MODEL)
}

fn is_down(world: &World) -> bool {
    matches!(state(world), Some(ModelState::Down { .. }))
}

/// The `POST`s a stand-in was sent: real requests.
fn sends(provider: &Standin) -> Vec<Seen> {
    provider.seen().into_iter().filter(|seen| seen.method == "POST").collect()
}

/// The `GET`s a stand-in was sent: the gateway's probes.
fn probes(provider: &Standin) -> Vec<Seen> {
    provider.seen().into_iter().filter(|seen| seen.method == "GET").collect()
}

/// The model goes down while its address is not reached; nothing more is
/// sent (every turn held by the hub, every thread that failed archived).
/// The address comes back as a proxy that serves only `POST
/// /v1/messages` (a 404 for its list of models): a probe finds it, the
/// model is up again with no request having tried it, and the next request
/// is served.
#[test]
fn a_model_down_with_no_request_to_try_it_comes_back_up_when_its_address_answers() {
    // Held for the provider to come: nobody answers at it yet, and no other
    // test can take it meanwhile.
    let held = Held::port();
    let at = held.addr();
    let world = World::start(vec![account("a", "messages", at)], quick_probes);
    let token = world.thread(1);
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &token, false).await.status, 502);
        }
        assert!(is_down(&world), "{:?}", state(&world));
        // Not reached: the probes find nothing, and it stays down.
        tokio::time::sleep(ms(200)).await;
        assert!(is_down(&world), "a probe that reached nothing lifted it");

        let back = Standin::start_held(held, |seen, _| {
            if seen.method == "GET" {
                vec![Step::Whole(404, json(), br#"{"error":"not found"}"#.to_vec())]
            } else {
                messages_whole()
            }
        });
        let began = Instant::now();
        assert!(within(3_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        assert!(began.elapsed() < ms(2_000), "up only after {:?}", began.elapsed());

        // Only probes reached it: a GET of its list, with its key, and no
        // request that spends a token.
        let seen = back.seen();
        assert!(!seen.is_empty());
        assert!(seen.iter().all(|seen| seen.method == "GET" && seen.path.starts_with("/v1/models")), "{seen:?}");
        assert_eq!(seen[0].header("x-api-key"), Some(key_of("a").as_str()));
        assert!(seen[0].body.is_empty());

        // The request the hub lets through now is served.
        assert_eq!(ask_messages(world.addr, &token, false).await.status, 200);
        assert_eq!(state(&world), Some(ModelState::Up));
    });
}

/// A list of models, or a 503 where it is not `up`.
fn listed(up: bool) -> Vec<Step> {
    if up {
        vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
    } else {
        vec![Step::Whole(503, json(), b"{}".to_vec())]
    }
}

/// A stand-in whose list answers once `up` is set, and that serves every
/// send.
fn listing_once(up: &Arc<AtomicBool>) -> Standin {
    let up = up.clone();
    Standin::start(move |seen, _| if seen.method == "GET" { listed(up.load(Ordering::SeqCst)) } else { messages_whole() })
}

/// An account moves while a probe of it is out. The address it left
/// answers that probe, and its new one answers nothing yet: its model stays
/// down, and comes up once a probe of the new address is answered.
#[test]
fn a_probe_answered_by_the_address_an_account_left_does_not_bring_its_model_up() {
    let up = Arc::new(AtomicBool::new(false));
    let new = listing_once(&up);
    let hub = pill_gateway::memory::MemoryHub::default();
    let (accounts, to) = (hub.accounts.clone(), account("a", "messages", new.addr).address);
    let old = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            accounts.change("a", |row| row.address = to.clone());
            return listed(true);
        }
        vec![Step::Whole(503, json(), b"{}".to_vec())]
    });
    let world = World::start_with(hub, vec![account("a", "messages", old.addr)], quick_probes, |hub| hub.hub());
    let token = world.thread(1);
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &token, false).await.status, 503);
        }
        assert!(is_down(&world), "{:?}", state(&world));
        // The second probe of the new address goes only once the word of the
        // one before it, and of the old address's, is taken.
        assert!(within(5_000, || probes(&new).len() >= 2).await, "the new address was never probed");
        assert_eq!(probes(&old).len(), 1);
        assert!(is_down(&world), "{:?}", state(&world));
        let told = world.hub.reports.states.lock().unwrap().clone();
        assert!(matches!(told.last(), Some((_, ModelState::Down { .. }))), "{told:?}");
        assert_eq!(told.iter().filter(|(_, state)| matches!(state, ModelState::Down { .. })).count(), 1, "up in between: {told:?}");

        up.store(true, Ordering::SeqCst);
        assert!(within(5_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        assert_eq!(ask_messages(world.addr, &token, false).await.status, 200);
    });
    assert_eq!(sends(&new).len(), 1);
}

/// An account goes down at one address and moves, and a probe finds its new
/// address not answering either. An answer the old address was still to
/// give says nothing of that: its model stays down until the new address
/// answers.
#[test]
fn a_late_answer_lifts_nothing_once_a_probe_found_the_new_address_not_answering() {
    let (up, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let new = listing_once(&up);
    let (told, posts) = (go.clone(), AtomicUsize::new(0));
    let old = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            return listed(false);
        }
        if posts.fetch_add(1, Ordering::SeqCst) > 0 {
            return vec![Step::Whole(503, json(), b"{}".to_vec())];
        }
        let mut steps = vec![Step::Until(told.clone())];
        steps.extend(messages_whole());
        steps
    });
    let tweak = |c: &mut pill_gateway::Config| {
        quick_probes(c);
        c.rules.down_after = 1;
    };
    let world = World::start(vec![account("a", "messages", old.addr)], tweak);
    let (first, second, addr) = (world.thread(1), world.thread(2), world.addr);
    let to = account("a", "messages", new.addr).address;
    run(async {
        let late = tokio::spawn(async move { ask_messages(addr, &first, false).await.status });
        assert!(within(5_000, || sends(&old).len() == 1).await, "never sent");
        assert_eq!(ask_messages(addr, &second, false).await.status, 503);
        assert!(is_down(&world), "{:?}", state(&world));
        world.hub.accounts.change("a", |row| row.address = to);
        // Two: what the first found is taken before the second goes.
        assert!(within(5_000, || probes(&new).len() >= 2).await, "the new address was never probed");

        go.store(true, Ordering::SeqCst);
        assert_eq!(late.await.unwrap(), 200);
        assert!(is_down(&world), "{:?}", state(&world));

        up.store(true, Ordering::SeqCst);
        assert!(within(5_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
    });
}

/// While every address answers, the gateway sends nothing of its own.
#[test]
fn nothing_is_probed_while_the_address_answers() {
    let provider = Standin::start(|_, _| messages_whole());
    let world = World::start(vec![account("a", "messages", provider.addr)], quick_probes);
    let token = world.thread(1);
    run(async {
        assert_eq!(ask_messages(world.addr, &token, false).await.status, 200);
        tokio::time::sleep(ms(300)).await;
    });
    assert!(probes(&provider).is_empty(), "{:?}", probes(&provider));
    assert_eq!(provider.seen().len(), 1);
}

/// An address that lists its models while every send to it fails: each
/// probe lifts it and the send it lets through first (its canary) puts it
/// down again at once. The wait before each probe grows, and a real answer
/// alone starts it again.
#[test]
fn an_address_that_lists_its_models_while_its_sends_fail_is_probed_less_and_less() {
    let failing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let fails = failing.clone();
    let provider = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
        } else if fails.load(std::sync::atomic::Ordering::Relaxed) {
            vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        } else {
            messages_whole()
        }
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], quick_probes);
    let token = world.thread(1);
    run(async {
        // Down, lifted by a probe, down again: three times. The wait
        // before the probe that lifts it doubles each time (40, 80, 160).
        // Down first on three failures in a row; lifted by a probe, on its
        // canary's failure alone.
        let mut waited = Vec::new();
        for round in 0..3 {
            let before = probes(&provider).len();
            for _ in 0..if round == 0 { 3 } else { 1 } {
                assert_eq!(ask_messages(world.addr, &token, false).await.status, 503);
            }
            let down_at = Instant::now();
            assert!(is_down(&world));
            assert!(within(3_000, || probes(&provider).len() > before).await, "never probed");
            waited.push(down_at.elapsed());
            assert!(within(3_000, || state(&world) == Some(ModelState::Up)).await);
        }
        assert!(waited[1] >= ms(70), "{waited:?}");
        assert!(waited[2] >= ms(150), "{waited:?}");

        // A real answer: the wait starts again from the first.
        failing.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(ask_messages(world.addr, &token, false).await.status, 200);
        failing.store(true, std::sync::atomic::Ordering::Relaxed);
        let before = probes(&provider).len();
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &token, false).await.status, 503);
        }
        let down_at = Instant::now();
        assert!(is_down(&world));
        assert!(within(3_000, || probes(&provider).len() > before).await);
        // 40 again, not the 320 the waits had grown to.
        assert!(down_at.elapsed() < ms(250), "the wait was not started again: {:?}", down_at.elapsed());
    });
}

/// A stand-in whose `GET` (its list) always answers, and whose sends fail
/// with a 503 while `failing`, else are served after `slow_ms`.
fn listing_while_sends(failing: std::sync::Arc<std::sync::atomic::AtomicBool>, slow_ms: u64) -> Standin {
    Standin::start(move |seen, _| {
        if seen.method == "GET" {
            vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
        } else if failing.load(std::sync::atomic::Ordering::Relaxed) {
            vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        } else {
            let mut steps = vec![Step::Sleep(slow_ms)];
            steps.extend(messages_whole());
            steps
        }
    })
}

/// The address a probe found answering is sent one real request first, its
/// canary, while every other request waits for its word. Served, the rest
/// all go at once, none waiting on another (Track C R1 Minor 8).
#[test]
fn a_probe_lifted_address_is_sent_one_canary_first_and_its_answer_lets_the_rest_go_together() {
    let failing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    // Slow enough that every other request arrives while the canary is out.
    let provider = listing_while_sends(failing.clone(), 300);
    let world = World::start(vec![account("a", "messages", provider.addr)], quick_probes);
    let tokens: Vec<String> = (1..=4).map(|n| world.thread(n)).collect();
    let addr = world.addr;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 503);
        }
        assert!(is_down(&world));
        failing.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(within(3_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let before = sends(&provider).len();

        // The turns the model's recovery woke, all asking at once.
        let asks: Vec<_> = tokens.iter().cloned().map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await.status })).collect();
        for ask in asks {
            assert_eq!(ask.await.unwrap(), 200, "every request is served");
        }
        let sent = sends(&provider)[before..].to_vec();
        assert_eq!(sent.len(), 4, "each request sent once");
        // The canary alone went first: every other arrived once it was
        // answered (300 ms on), and together, not one after another.
        let canary = sent[0].at;
        for later in &sent[1..] {
            assert!(later.at.duration_since(canary) >= ms(250), "sent while the canary was out: {:?}", later.at.duration_since(canary));
        }
        let spread = sent[3].at.duration_since(sent[1].at);
        assert!(spread < ms(250), "the rest went one after another: {spread:?}");
        assert_eq!(state(&world), Some(ModelState::Up));
    });
}

/// A stand-in whose `GET` (its list) always answers, and whose `POST`s fail
/// with a 503 for the first `failing` of them, then are served at once.
fn listing_while_first_sends_fail(failing: usize) -> Standin {
    let posts = Arc::new(AtomicUsize::new(0));
    Standin::start(move |seen, _| {
        if seen.method == "GET" {
            vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
        } else if posts.fetch_add(1, Ordering::SeqCst) < failing {
            vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        } else {
            messages_whole()
        }
    })
}

/// The gateway's own refusal of a request bound only for accounts not
/// answering: a `503 no_room` of its own, told not to send the same request
/// again (`x-should-retry: false`) and when the next probe is due
/// (`retry-after`, at most a minute), in words that say the accounts are
/// not answering.
fn assert_refused_not_answering(reply: &Reply) {
    let what = reply.text();
    assert_eq!(reply.status, 503, "{what}");
    assert_eq!(reply.json()["error"]["code"], "no_room", "{what}");
    // Never `overloaded_error`, which Claude Code sends again as a 529
    // whatever `x-should-retry` says.
    assert_eq!(reply.json()["error"]["type"], "api_error", "{what}");
    assert_eq!(reply.header("x-pill-origin"), Some("gateway"), "{what}");
    assert_eq!(reply.header("x-should-retry"), Some("false"), "{what}");
    let after: u64 = reply.header("retry-after").and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("no retry-after: {what}"));
    assert!((1..=60).contains(&after), "retry-after {after}: {what}");
    assert!(what.contains(&format!("pill.dev gateway: every account that serves `{MODEL}` is not answering right now")), "{what}");
}

/// A canary that fails puts its address down again at once, and every
/// other request bound only for it is refused at once, none sent and none
/// parked (not for a short lock, two minutes in production), however many
/// the model's recovery woke: at most one send per probe. The next probe
/// finds it answering and lets one more canary go: served, the requests
/// after it are served together and the trial ends. Which sends fail is
/// fixed by their count (the three that put it down, then one canary),
/// never by a flag raced against the probes.
#[test]
fn a_canary_that_fails_refuses_the_rest_at_once_until_a_later_probes_canary_is_served() {
    let provider = listing_while_first_sends_fail(3 + 1);
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        quick_probes(config);
        // The next probe after a lift (2 s) well after the refusals below.
        config.rules.probe_down_ms = 1_000;
        config.rules.probe_down_max_ms = 10_000;
        // A short lock as long as production's: nothing may wait for it.
        config.rules.short_lock_ms = 120_000;
    });
    let tokens: Vec<String> = (1..=4).map(|n| world.thread(n)).collect();
    let addr = world.addr;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 503);
        }
        assert!(is_down(&world));
        assert!(within(5_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let (before, seen_before) = (sends(&provider).len(), provider.seen().len());

        // The turns the model's recovery woke, all asking at once.
        let began = Instant::now();
        let asks: Vec<_> = tokens
            .iter()
            .cloned()
            .map(|token| tokio::spawn(async move { (ask_messages(addr, &token, false).await, Instant::now()) }))
            .collect();
        let mut replies = Vec::new();
        for ask in asks {
            replies.push(ask.await.unwrap());
        }
        for (reply, at) in &replies {
            assert_eq!(reply.status, 503, "{}", reply.text());
            assert!(at.duration_since(began) < ms(500), "parked behind the shut trial: {:?}", at.duration_since(began));
        }
        // The canary's own answer, as it came; the rest refused by the
        // gateway, none sent.
        let (theirs, ours): (Vec<_>, Vec<_>) = replies.iter().map(|(reply, _)| reply).partition(|reply| reply.header("x-pill-origin") == Some("provider"));
        assert_eq!(theirs.len(), 1, "one canary");
        assert_eq!(theirs[0].text(), r#"{"error":{"message":"overloaded"}}"#);
        assert_eq!(ours.len(), tokens.len() - 1);
        for reply in ours {
            assert_refused_not_answering(reply);
        }
        assert_eq!(sends(&provider).len(), before + 1, "only the canary was sent");
        assert!(is_down(&world));

        // Asked again while the trial is shut: refused at once, nothing sent.
        let again = Instant::now();
        let reply = ask_messages(addr, &tokens[1], false).await;
        assert!(again.elapsed() < ms(250), "parked: {:?}", again.elapsed());
        assert_refused_not_answering(&reply);
        assert_eq!(sends(&provider).len(), before + 1, "nothing more sent while shut");

        // The next probe lifts it: its canary is served, and the rest with it.
        assert!(within(8_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let seen_lifted = provider.seen().len();
        let asks: Vec<_> = tokens.iter().cloned().map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await.status })).collect();
        for ask in asks {
            assert_eq!(ask.await.unwrap(), 200, "served once a later canary is");
        }
        assert_eq!(sends(&provider).len(), before + 1 + tokens.len(), "each request sent once");
        assert_eq!(state(&world), Some(ModelState::Up));
        assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 200, "the trial is over");

        // While it was shut, every send followed a probe of its own: no two
        // with no probe between.
        let methods: Vec<String> = provider.seen()[seen_before..seen_lifted].iter().map(|seen| seen.method.clone()).collect();
        let mut since_probe = 0;
        for method in &methods {
            if method == "GET" {
                since_probe = 0;
            } else {
                since_probe += 1;
                assert!(since_probe <= 1, "two sends with no probe between: {methods:?}");
            }
        }
    });
}

/// pill-router's dry-pool 503 for the model, its reset within five
/// minutes: no `x-should-retry: false`, a `retry-after`.
const ROUTER_DRY: &[u8] = br#"{"type":"error","error":{"type":"api_error","message":"no capacity for `small-one`: every tier is exhausted or ineligible"}}"#;

/// A canary pill-router answers with its 503 for the one model it has no
/// room for answered: its trial ends cleanly, never shut, the model stays
/// up, and the requests behind it go to the account and are served, none
/// refused as "not answering". The account went down for real first (three
/// plain 503s), and a probe opened the trial.
#[test]
fn a_canary_answered_with_a_router_503_for_its_model_ends_its_trial_and_the_rest_go() {
    let posts = Arc::new(AtomicUsize::new(0));
    let provider = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            return vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())];
        }
        let n = posts.fetch_add(1, Ordering::SeqCst);
        if n < 3 {
            vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        } else if n == 3 {
            // The canary: slow enough that the rest arrive while it is out.
            let mut head = json();
            head.push(("retry-after", "120".to_owned()));
            vec![Step::Sleep(300), Step::Whole(503, head, ROUTER_DRY.to_vec())]
        } else {
            messages_whole()
        }
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        quick_probes(config);
        // No later probe in the way of what is asserted below.
        config.rules.probe_down_ms = 1_000;
        config.rules.probe_down_max_ms = 10_000;
    });
    let tokens: Vec<String> = (1..=4).map(|n| world.thread(n)).collect();
    let addr = world.addr;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 503);
        }
        assert!(is_down(&world));
        assert!(within(5_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let before = sends(&provider).len();

        // The turns the model's recovery woke, all asking at once.
        let asks: Vec<_> = tokens.iter().cloned().map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await })).collect();
        let mut replies = Vec::new();
        for ask in asks {
            replies.push(ask.await.unwrap());
        }
        for reply in &replies {
            assert!(!reply.text().contains("is not answering right now"), "{}", reply.text());
            assert_eq!(reply.header("x-pill-origin"), Some("provider"), "{}", reply.text());
        }
        // The canary's answer, the router's own, as it came; the rest served.
        let (refused, served): (Vec<_>, Vec<_>) = replies.iter().partition(|reply| reply.status == 503);
        assert_eq!(refused.len(), 1, "one canary");
        assert_eq!(refused[0].body(), ROUTER_DRY);
        assert_eq!(refused[0].header("retry-after"), Some("120"));
        assert_eq!(served.len(), tokens.len() - 1);
        for reply in served {
            assert_eq!(reply.status, 200, "{}", reply.text());
        }
        assert_eq!(sends(&provider).len(), before + tokens.len(), "each request sent once");
        assert_eq!(state(&world), Some(ModelState::Up), "its trial was never shut");

        // The trial is over: the next request goes at once and is served.
        let reply = ask_messages(addr, &tokens[0], false).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(state(&world), Some(ModelState::Up));
    });
}

/// A stand-in whose `GET` always answers and whose `POST`s always fail.
fn listing_while_sends_fail() -> Standin {
    Standin::start(|seen, _| {
        if seen.method == "GET" {
            vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
        } else {
            vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        }
    })
}

/// Its canary shut the trial of "a", and another account can serve: the
/// threads bound to "a" go there at once, never parked behind the shut
/// trial until "a"'s next probe, its time to be tried again come or not
/// (Track C FU P1-1). Nothing more is sent to "a".
#[test]
fn a_canary_that_fails_sends_the_threads_bound_to_its_account_to_another_that_serves() {
    let a = listing_while_sends_fail();
    let b = Standin::start(|_, _| messages_whole());
    let world = World::start(vec![account("a", "messages", a.addr)], |config| {
        quick_probes(config);
        // Its next probe after a lift long after anything here.
        config.rules.probe_down_ms = 300;
        config.rules.probe_down_max_ms = 10_000;
        config.rules.retry_down_ms = 20;
    });
    let tokens: Vec<String> = (1..=3).map(|n| world.thread(n)).collect();
    let addr = world.addr;
    run(async {
        // Each thread bound to "a", and "a" down.
        for token in &tokens {
            assert_eq!(ask_messages(addr, token, false).await.status, 503);
        }
        assert!(is_down(&world));
        assert!(within(3_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        // Lifted by a probe: on trial. Now "b" serves too.
        let other = account("b", "messages", b.addr);
        world.hub.secrets.put(&other.credential, &key_of("b"));
        world.hub.accounts.put(other);

        // The canary fails on "a", and goes to "b".
        let before = sends(&a).len();
        assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 200);
        assert_eq!(sends(&a).len(), before + 1, "the canary went to a");
        let probes_then = probes(&a).len();

        // Past "a"'s time to be tried again, well before its next probe.
        tokio::time::sleep(ms(100)).await;
        let began = Instant::now();
        let asks: Vec<_> = tokens[1..].iter().cloned().map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await.status })).collect();
        for ask in asks {
            assert_eq!(ask.await.unwrap(), 200, "served by b");
        }
        assert!(began.elapsed() < ms(250), "parked behind a's shut trial: {:?}", began.elapsed());
        assert_eq!(sends(&a).len(), before + 1, "nothing more sent to a");
        assert_eq!(probes(&a).len(), probes_then, "no probe of a let them go");
        assert_eq!(sends(&b).len(), 3, "b served the canary and the rest");
        let bound = world.hub.accounts.bound_now();
        for n in 1..=3 {
            assert_eq!(bound.get(&thread_id(n)).map(String::as_str), Some("b"), "thread {n}");
        }
    });
}

/// One account, whose `GET` answers while its sends fail: its canary shuts
/// its trial and nothing else can serve. What would park behind it is
/// refused at once, even with a short lock of two minutes, and told the
/// model's accounts are not answering, with nothing more sent: never parked
/// for a short lock nor until the next probe, its SDK's own retries told
/// not to land on the same refusal again (Track C FU P2-1; the 10-minute
/// silent Claude turns of 2026-12-20).
#[test]
fn requests_behind_a_shut_trial_are_refused_at_once_never_parked_for_a_short_lock() {
    let provider = listing_while_sends_fail();
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        quick_probes(config);
        // The next probe after a lift (2 s) well after the refusals below.
        config.rules.probe_down_ms = 1_000;
        config.rules.probe_down_max_ms = 10_000;
        config.rules.short_lock_ms = 120_000;
    });
    let tokens: Vec<String> = (1..=3).map(|n| world.thread(n)).collect();
    let addr = world.addr;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 503);
        }
        assert!(is_down(&world));
        assert!(within(5_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let (before, probes_then) = (sends(&provider).len(), probes(&provider).len());

        let began = Instant::now();
        let asks: Vec<_> = tokens
            .iter()
            .cloned()
            .map(|token| tokio::spawn(async move { (ask_messages(addr, &token, false).await, Instant::now()) }))
            .collect();
        let mut replies = Vec::new();
        for ask in asks {
            replies.push(ask.await.unwrap());
        }
        for (reply, at) in &replies {
            assert_eq!(reply.status, 503, "{}", reply.text());
            assert!(at.duration_since(began) < ms(500), "parked behind the shut trial: {:?}", at.duration_since(began));
        }
        // The canary's own answer, as it came; the rest told by the
        // gateway that the model's accounts are not answering.
        let texts: Vec<String> = replies.iter().map(|(reply, _)| reply.text()).collect();
        let ours: Vec<&Reply> = replies.iter().map(|(reply, _)| reply).filter(|reply| reply.header("x-pill-origin") == Some("gateway")).collect();
        assert_eq!(ours.len(), tokens.len() - 1, "{texts:?}");
        for reply in ours {
            assert_refused_not_answering(reply);
        }
        assert_eq!(texts.iter().filter(|text| *text == r#"{"error":{"message":"overloaded"}}"#).count(), 1, "{texts:?}");
        assert_eq!(sends(&provider).len(), before + 1, "only the canary was sent");

        // Every later request while shut: refused at once, nothing sent.
        for token in &tokens {
            let again = Instant::now();
            let reply = ask_messages(addr, token, false).await;
            assert!(again.elapsed() < ms(250), "parked: {:?}", again.elapsed());
            assert_refused_not_answering(&reply);
        }
        assert_eq!(sends(&provider).len(), before + 1, "nothing more sent while shut");
        assert_eq!(probes(&provider).len(), probes_then, "no probe came between");
        assert!(is_down(&world));
    });
}

/// A canary that ends with no verdict of its address (no first byte in
/// its time) ends its trial: the requests parked behind it go together,
/// before the canary's own due time, never one more canary after another
/// each waiting its whole time (Track C FU P2-2).
#[test]
fn a_canary_with_no_first_byte_in_time_lets_the_rest_go_together() {
    // The first three sends fail fast (down); every later one is slower
    // than its first byte may be.
    let posts = Arc::new(AtomicUsize::new(0));
    let provider = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
        } else if posts.fetch_add(1, Ordering::SeqCst) < 3 {
            vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        } else {
            let mut steps = vec![Step::Sleep(3_000)];
            steps.extend(messages_whole());
            steps
        }
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        quick_probes(config);
        config.waits.connect_ms = 100;
        // A whole answer's first byte: 300 ms. A canary's due time: half a
        // stream's, 1 s, long after.
        config.waits.first_byte_plain_ms = 300;
        config.waits.first_byte_ms = 2_000;
    });
    let tokens: Vec<String> = (1..=4).map(|n| world.thread(n)).collect();
    let addr = world.addr;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 503);
        }
        assert!(is_down(&world));
        assert!(within(3_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let before = sends(&provider).len();

        let asks: Vec<_> = tokens.iter().cloned().map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await.status })).collect();
        for ask in asks {
            assert_eq!(ask.await.unwrap(), 504, "no first byte in time");
        }
        let sent = sends(&provider)[before..].to_vec();
        assert_eq!(sent.len(), tokens.len(), "each request sent once");
        let canary = sent[0].at;
        for later in &sent[1..] {
            let after = later.at.duration_since(canary);
            assert!(after >= ms(250), "sent while the canary was out: {after:?}");
            assert!(after < ms(800), "held until the canary's due time, not let go by its end: {after:?}");
        }
        let spread = sent[3].at.duration_since(sent[1].at);
        assert!(spread < ms(200), "the rest went one after another: {spread:?}");
    });
}

/// A request that waits behind a slow canary as long as a short lock may
/// is refused with nothing sent, in words of its own: the account is being
/// tried with one request first and its short wait ran out. Never the
/// "may not move it again" of a thread's account that cannot serve, and
/// never told not to send it again (no `x-should-retry: false`): the canary
/// may yet be served, and once it is, the request sent again is (Track C FU
/// R2 m3).
#[test]
fn a_request_whose_short_wait_runs_out_behind_a_slow_canary_may_be_sent_again() {
    // The first three sends fail fast (down); every later one answers, the
    // canary's after a while.
    let posts = Arc::new(AtomicUsize::new(0));
    let provider = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())]
        } else {
            match posts.fetch_add(1, Ordering::SeqCst) {
                0..=2 => vec![Step::Whole(503, json(), br#"{"error":{"message":"overloaded"}}"#.to_vec())],
                3 => {
                    let mut steps = vec![Step::Sleep(1_200)];
                    steps.extend(messages_whole());
                    steps
                }
                _ => messages_whole(),
            }
        }
    });
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        quick_probes(config);
        // A whole answer's first byte: 3 s; a canary's due time, half a
        // stream's: 2 s. Both long after the short lock (200 ms).
        config.waits.connect_ms = 100;
        config.waits.first_byte_plain_ms = 3_000;
        config.waits.first_byte_ms = 4_000;
        config.rules.short_lock_ms = 200;
    });
    let (first, second) = (world.thread(1), world.thread(2));
    let addr = world.addr;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(addr, &first, false).await.status, 503);
        }
        assert!(is_down(&world));
        assert!(within(3_000, || state(&world) == Some(ModelState::Up)).await, "{:?}", state(&world));
        let before = sends(&provider).len();

        let canary = tokio::spawn(async move { ask_messages(addr, &first, false).await.status });
        assert!(within(1_000, || sends(&provider).len() == before + 1).await, "the canary went");
        let began = Instant::now();
        let reply = ask_messages(addr, &second, false).await;
        let waited = began.elapsed();
        let what = reply.text();
        assert_eq!(reply.status, 503, "{what}");
        assert!(waited >= ms(150) && waited < ms(1_000), "waited its short lock, not the canary: {waited:?}");
        assert_eq!(reply.header("x-pill-origin"), Some("gateway"), "{what}");
        assert_eq!(reply.json()["error"]["code"], "no_room", "{what}");
        assert_ne!(reply.header("x-should-retry"), Some("false"), "may be sent again: {what}");
        let after: u64 = reply.header("retry-after").and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("no retry-after: {what}"));
        assert!((1..=60).contains(&after), "retry-after {after}: {what}");
        assert!(what.contains("account `a` serving") && what.contains("is being tried again with one request first"), "{what}");
        assert!(what.contains("short wait for that answer ran out with nothing sent"), "{what}");
        assert!(!what.contains("may not move it again"), "{what}");
        assert_eq!(sends(&provider).len(), before + 1, "nothing sent for the refused request");

        // The canary is served, and the request sent again with it.
        assert_eq!(canary.await.unwrap(), 200);
        assert_eq!(ask_messages(addr, &second, false).await.status, 200, "sent again: served");
    });
}
