//! Antigravity on an account leased from pill-router's grant broker, through
//! the hub's runner with a stand-in node and a stand-in router: a lease is
//! asked for off the runner's loop (a slow router holds up no other thread),
//! a router that says to wait holds the turn instead of refusing it, one
//! that refuses the model refuses it with why, and a turn Google turned away
//! is reported and tried again on another account, never the same one.
//!
//! Run with `cargo test -p pill-hub --test limits antigravity_lease::`.

use crate::common;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{Applied, GrantWrite, HubFrame, NodeFrame, StartTurn, TurnAuth, TurnEnd, TurnGrant, TurnMark, TurnOutcome, SESSION_ROTATION_FEATURE};
use pill_proto::ThreadId;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const QUICK: Duration = Duration::from_secs(20);

/// A request the stand-in router took: its path and body.
#[derive(Clone, Debug)]
struct Took {
    path: String,
    body: Value,
}

/// A stand-in for pill-router: answers each request with the next of its
/// answers (the last again once they run out). In an answer,
/// `__retry_after` is sent as its `Retry-After` header and `__delay_ms`
/// is waited before answering. Where it [`Router::sticks`] to a lease, a
/// lease asked with nothing left out is answered with it instead, as
/// pill-router answers a node's session bound to an account.
struct Router {
    url: String,
    took: Arc<Mutex<Vec<Took>>>,
    answers: Arc<Mutex<VecDeque<(u16, Value)>>>,
    sticky: Arc<Mutex<Option<(u16, Value)>>>,
}

impl Router {
    async fn start(answers: Vec<(u16, Value)>) -> Router {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let took = Arc::new(Mutex::new(Vec::new()));
        let answers = Arc::new(Mutex::new(VecDeque::from(answers)));
        let sticky: Arc<Mutex<Option<(u16, Value)>>> = Arc::new(Mutex::new(None));
        let (took2, answers2, sticky2) = (took.clone(), answers.clone(), sticky.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let (took, answers, sticky) = (took2.clone(), answers2.clone(), sticky2.clone());
                tokio::spawn(async move {
                    let mut read = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head_end = loop {
                        let Ok(n) = stream.read(&mut chunk).await else { return };
                        if n == 0 {
                            return;
                        }
                        read.extend_from_slice(&chunk[..n]);
                        if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&read[..head_end]).to_string();
                    let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                    while read.len() < head_end + length {
                        let Ok(n) = stream.read(&mut chunk).await else { return };
                        if n == 0 {
                            break;
                        }
                        read.extend_from_slice(&chunk[..n]);
                    }
                    let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                    let body: Value = serde_json::from_slice(&read[head_end..]).unwrap_or(Value::Null);
                    let leaves_nothing_out = body["exclude_accounts"].as_array().is_none_or(|all| all.is_empty());
                    took.lock().unwrap().push(Took { path: path.clone(), body });
                    let stuck = sticky.lock().unwrap().clone().filter(|_| leaves_nothing_out && !path.ends_with("/feedback"));
                    let (status, mut answer) = if path.ends_with("/feedback") {
                        (200, json!({ "ok": true, "locked": true }))
                    } else if head.starts_with("GET ") {
                        // A look at what it can do (`GET /v1/capabilities`,
                        // the hub's at start): not found, never a lease's
                        // answer.
                        (404, json!({}))
                    } else if let Some(stuck) = stuck {
                        stuck
                    } else {
                        let mut answers = answers.lock().unwrap();
                        if answers.len() > 1 { answers.pop_front().unwrap() } else { answers.front().cloned().unwrap_or((500, json!({}))) }
                    };
                    let object = answer.as_object_mut();
                    let delay = object.as_ref().and_then(|o| o.get("__delay_ms")).and_then(Value::as_u64).unwrap_or(0);
                    let header = object.as_ref().and_then(|o| o.get("__retry_after")).and_then(Value::as_u64).map(|s| format!("retry-after: {s}\r\n")).unwrap_or_default();
                    if let Some(object) = answer.as_object_mut() {
                        object.remove("__delay_ms");
                        object.remove("__retry_after");
                    }
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    let answer = answer.to_string();
                    let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n{header}content-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Router { url, took, answers, sticky }
    }

    /// Answers every lease asked with nothing left out with `answer`.
    fn sticks(&self, answer: (u16, Value)) {
        *self.sticky.lock().unwrap() = Some(answer);
    }

    fn leases(&self) -> Vec<Took> {
        self.took.lock().unwrap().iter().filter(|t| t.path == "/v1/grants/antigravity").cloned().collect()
    }

    fn feedback(&self) -> Vec<Took> {
        self.took.lock().unwrap().iter().filter(|t| t.path.ends_with("/feedback")).cloned().collect()
    }

    fn answer(&self, answers: Vec<(u16, Value)>) {
        *self.answers.lock().unwrap() = answers.into();
    }
}

fn leased(account: &str, token: &str) -> (u16, Value) {
    let at = now_ms() + 3_600_000;
    (200, json!({ "account_id": account, "access_token": token, "token_type": "Bearer", "expires_at_ms": at, "project_id": "proj-1" }))
}

async fn a_turn(node: &mut StandIn, within: Duration) -> StartTurn {
    tokio::time::timeout(
        within,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

/// Answers the node's frames for a while; a turn among them is a failure.
async fn no_turn(node: &mut StandIn, quiet: Duration) {
    let until = Instant::now() + quiet;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) => panic!("a refused turn reached the node: {}", turn.message.text),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why.contains("no frame in time") => return,
            Err(why) => panic!("the line closed: {why}"),
        }
    }
}

/// The leased token a turn carries.
fn token_of(turn: &StartTurn) -> (String, String) {
    let Some(TurnAuth::Account { grant: Some(grant) }) = &turn.auth else { panic!("a leased grant: {:?}", turn.auth) };
    let file = grant.files.iter().find(|f| f.path.ends_with("acp_token.json")).expect("acp_token.json");
    let GrantWrite::Whole { body } = &file.write else { panic!("the whole file") };
    let token: Value = serde_json::from_str(body).unwrap();
    (grant.account.clone(), token["token"].as_str().unwrap_or_default().to_owned())
}

async fn run(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64, end: TurnMark) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

fn failed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

struct Setup {
    /// The hub's folder: bound by every test for as long as its hub runs
    /// (`_scratch`, never left to `..`), since dropping it removes the
    /// folder, and with it the record and transcripts the hub reads.
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    /// The node's id and key, to dial again after a restart.
    paired: (String, String),
}

async fn setup(name: &str, router: &Router, env: &[(&str, &str)]) -> Setup {
    let scratch = Scratch::new(name);
    let mut all = vec![("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL", router.url.as_str()), ("PILL_HUB_RETRY_LEAST_MS", "100")];
    all.extend_from_slice(env);
    let hub = HubProcess::start(&scratch.dir, &all);
    let mut client = hub.client();
    client.harness("antigravity");
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    Setup { _scratch: scratch, hub, client, node, paired: (node_id, key) }
}

/// M3: a lease is asked for off the runner's loop. With the router slow to
/// answer, another thread's turn starts at once; the Antigravity turn
/// starts once the lease is in, on the node's session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_broker_holds_up_no_other_thread() {
    let (status, mut slow) = leased("ag-1", "ya29.slow");
    slow["__delay_ms"] = json!(4_000);
    let router = Router::start(vec![(status, slow)]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-slow", &router, &[]).await;
    let agy = client.created("thread.create", json!({ "title": "On a lease", "harness": "antigravity" }));
    let other = client.created("thread.create", json!({ "title": "Elsewhere", "harness": "a-harness" }));
    let at = Instant::now();
    client.done("thread.send", json!({ "thread": agy, "text": "Lease me" }));
    // Asked for, and not answered for four seconds.
    wait("the lease asked for", QUICK, || (!router.leases().is_empty()).then_some(()));
    client.done("thread.send", json!({ "thread": other, "text": "Run now" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(first.thread.as_str(), other, "the other thread's turn first");
    assert!(at.elapsed() < Duration::from_millis(3_500), "held up by the router: {:?}", at.elapsed());
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(second.thread.as_str(), agy);
    assert!(at.elapsed() >= Duration::from_millis(3_900), "{:?}", at.elapsed());
    assert_eq!(token_of(&second), ("pill-router:ag-1".to_owned(), "ya29.slow".to_owned()));
    let asked = &router.leases()[0].body;
    assert!(asked["session"].as_str().unwrap().starts_with("node:nod_"), "{asked}");
    assert_eq!(asked["min_validity_secs"], 1800);
    assert_eq!(router.leases().len(), 1);
}

/// M5: a router that says to wait (429 with `Retry-After`) holds the turn,
/// still running, and it is leased once the wait is over; it is never
/// refused for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_at_its_limit_holds_the_turn_and_it_runs_once_leased() {
    let router = Router::start(vec![(429, json!({ "__retry_after": 1, "error": { "type": "rate_limit_error" } })), leased("ag-1", "ya29.later")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-429", &router, &[("PILL_HUB_RETRY_MS", "60000")]).await;
    let thread = client.created("thread.create", json!({ "title": "Wait for it", "harness": "antigravity" }));
    let at = Instant::now();
    client.done("thread.send", json!({ "thread": thread, "text": "Lease me later" }));
    wait("the first lease refused", QUICK, || (!router.leases().is_empty()).then_some(()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "held, not refused: {row}");
    let turn = a_turn(&mut node, QUICK).await;
    assert!(at.elapsed() >= Duration::from_millis(900), "the second the router named: {:?}", at.elapsed());
    assert_eq!(turn.message.text, "Lease me later");
    assert_eq!(token_of(&turn).1, "ya29.later");
    assert_eq!(router.leases().len(), 2);
}

/// Minor 2: a router that leases nothing for the model refuses the turn,
/// saying so, not telling the member to set the hub's key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_model_the_broker_does_not_lease_refuses_the_turn_with_why() {
    let router = Router::start(vec![(403, json!({ "error": { "type": "model_not_allowed", "message": "not on these plans" } }))]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-403", &router, &[]).await;
    let thread = client.created("thread.create", json!({ "title": "Not this model", "harness": "antigravity" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Lease me" }));
    // Refused: no turn reaches the node, the turn ends failed and its
    // message stays queued.
    let deadline = Instant::now() + QUICK;
    let row = loop {
        no_turn(&mut node, Duration::from_millis(250)).await;
        let (row, _) = client.thread(&thread);
        if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
            break row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for the refusal: {row}");
    };
    assert_eq!(row["queued"][0]["text"], "Lease me", "{row}");
    let events = client.events().iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
    assert!(events.contains("model_not_allowed"), "{events}");
    assert!(!events.contains("BROKER_KEY"), "{events}");
    assert_eq!(router.leases().len(), 1, "a refusal is not asked again");
}

/// B129 (Review 1 P2-4): a model Antigravity cannot run (the literal
/// `default`, or another maker's like `ergo-abliterated`) fails the turn
/// before any lease is asked for or any turn reaches the node, saying which
/// model, its message still queued; one it runs is still leased and started.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_model_antigravity_cannot_run_fails_before_any_lease_or_turn() {
    let router = Router::start(vec![leased("ag-1", "ya29.ok")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-bad-model", &router, &[]).await;
    for (model, said) in [("ergo-abliterated", "Antigravity can't run ergo-abliterated"), ("default", "Antigravity has no model called")] {
        let thread = client.created("thread.create", json!({ "title": format!("On {model}"), "harness": "antigravity", "model": model }));
        client.done("thread.send", json!({ "thread": thread, "text": "Run me" }));
        let deadline = Instant::now() + QUICK;
        let row = loop {
            no_turn(&mut node, Duration::from_millis(250)).await;
            let (row, _) = client.thread(&thread);
            if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
                break row;
            }
            assert!(Instant::now() < deadline, "waited {QUICK:?} for the refusal of {model}: {row}");
        };
        assert_eq!(row["queued"][0]["text"], "Run me", "{model}: {row}");
        let events = client.events().iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
        assert!(events.contains(said), "{model}: {events}");
        assert!(router.leases().is_empty(), "{model}: nothing leased for a model it cannot run");
    }
    let thread = client.created("thread.create", json!({ "title": "On Neon", "harness": "antigravity", "model": "gemini-4-neon" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Lease me" }));
    let turn = a_turn(&mut node, QUICK).await;
    assert_eq!(turn.thread.as_str(), thread);
    assert_eq!(turn.message.text, "Lease me");
    assert_eq!(token_of(&turn).1, "ya29.ok");
    assert_eq!(router.leases().len(), 1);
}

/// C1: a turn Google turned away is reported as a day's limit with its
/// token, and tried again on another account, the one it failed on left
/// out of the lease; the same account never comes back to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_turned_away_is_reported_and_tried_again_on_another_account() {
    let router = Router::start(vec![leased("ag-1", "ya29.one"), leased("ag-2", "ya29.two")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-tos", &router, &[]).await;
    let thread = client.created("thread.create", json!({ "title": "Turned away", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first).0, "pill-router:ag-1");
    run(&mut node, &tid, &first, 1, failed("403 PERMISSION_DENIED: TOS_VIOLATION")).await;
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&second), ("pill-router:ag-2".to_owned(), "ya29.two".to_owned()));
    // Reported before it was tried again, as a day's limit with its token.
    let told = router.feedback();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].body["outcome"], "rate_limited");
    assert_eq!(told[0].body["retry_after_secs"], 86_400);
    assert_eq!((told[0].body["account_id"].as_str(), told[0].body["access_token"].as_str()), (Some("ag-1"), Some("ya29.one")));
    let asked = router.leases();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].body["exclude_accounts"], json!(["ag-1"]));
    // It gets through on the other account.
    run(&mut node, &tid, &second, 3, ended(TurnOutcome::Completed)).await;
    let row = wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");

    // A stopped turn is never reported.
    router.answer(vec![leased("ag-2", "ya29.two")]);
    client.done("thread.send", json!({ "thread": thread, "text": "Once more" }));
    let third = a_turn(&mut node, QUICK).await;
    let stopped = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false, turn_id: None };
    run(&mut node, &tid, &third, 5, stopped).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(router.feedback().len(), 1, "a stopped turn was reported");
}

/// R1 of #18886 (Review 1 P2-1 of its fix), through the runner: a node that
/// says the grant each turn ran on (it said one at a turn's end) fails a
/// leased turn with none said, its process's sign-in having moved while it
/// started, at a limit whose reset is hours away. The account it was handed
/// is never reported, yet the turn is still a leased failure: tried again
/// at once on another account, that one left out of its lease alone, not
/// held for the limit's whole wait nor its model limited for everyone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_a_grant_reporting_node_says_no_grant_for_moves_on_unreported() {
    let router = Router::start(vec![leased("ag-2", "ya29.two")]).await;
    router.sticks(leased("ag-1", "ya29.one"));
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-no-grant", &router, &[("PILL_HUB_RETRY_MS", "60000")]).await;
    let thread = client.created("thread.create", json!({ "title": "Drifted", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    // A turn that says its grant at its end: the node says its grants.
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()));
    let grant = TurnGrant { account: "pill-router:ag-1".into(), token_digest: TurnGrant::token_digest_of("ya29.one"), auth_rejected: false };
    run(&mut node, &tid, &first, 1, TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: Some(TurnEnd::Done), grant: Some(grant), prompt_persisted: false, turn_id: None }).await;
    wait("the first turn's end", QUICK, || (client.thread(&thread).0["state"] != "running").then_some(()));
    // The next, handed ag-1 again, fails with no grant said, at a limit
    // hours away.
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(second.message.text, "Second");
    let limit = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";
    run(&mut node, &tid, &second, 3, failed(limit)).await;
    // Tried again at once on another account, ag-1 left out of that lease.
    let third = a_turn(&mut node, QUICK).await;
    assert_eq!(third.message.text, "Second", "tried again with its own message");
    assert_eq!(token_of(&third), ("pill-router:ag-2".to_owned(), "ya29.two".to_owned()));
    let asked = router.leases();
    assert_eq!(asked.last().map(|took| took.body["exclude_accounts"].clone()), Some(json!(["ag-1"])), "{asked:?}");
    // ag-1 was never reported: the node would not vouch for it.
    assert!(router.feedback().is_empty(), "{:?}", router.feedback());
    run(&mut node, &tid, &third, 5, ended(TurnOutcome::Completed)).await;
    let row = wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(router.feedback().is_empty(), "never reported afterwards either");
}

/// What Antigravity's session says on an account that does not offer the
/// model asked for, at any effort.
const NOT_OFFERED: &str = "harness protocol error: agent does not advertise requested model gemini-4-neon-high; available models: gemini-helium, gemini-4-hydrogen";

/// `thread`'s row once its turn failed for good, answering the node
/// meanwhile: any turn it is handed is a failure.
async fn failed_for_good(client: &mut Client, node: &mut StandIn, thread: &str) -> Value {
    let deadline = Instant::now() + QUICK;
    loop {
        no_turn(node, Duration::from_millis(250)).await;
        let (row, _) = client.thread(thread);
        if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
            return row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for the failure: {row}");
    }
}

/// itm_01MARJKEF6446M2YJA965PA7P1: a leased account that does not offer the
/// turn's model, with a router that keeps the node's session on it unless it
/// is left out. The turn is tried again at once on another account, on the
/// very same model, and completes; the router is told nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_whose_account_does_not_offer_its_model_moves_to_another_account_on_the_same_model() {
    let router = Router::start(vec![leased("ag-2", "ya29.two")]).await;
    router.sticks(leased("ag-1", "ya29.one"));
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-unadvertised", &router, &[("PILL_HUB_RETRY_MS", "60000")]).await;
    let thread = client.created("thread.create", json!({ "title": "On Neon", "harness": "antigravity", "model": "gemini-4-neon" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()));
    run(&mut node, &tid, &first, 1, failed(NOT_OFFERED)).await;
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(second.message.text, "Do the thing", "with its own message");
    assert_eq!(token_of(&second), ("pill-router:ag-2".to_owned(), "ya29.two".to_owned()));
    assert!(first.model.is_some());
    assert_eq!(second.model, first.model, "never another model");
    let asked = router.leases();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!((&asked[0].body["exclude_accounts"], &asked[1].body["exclude_accounts"]), (&json!([]), &json!(["ag-1"])));
    assert!(asked[0].body["model"].is_string());
    assert_eq!(asked[1].body["model"], asked[0].body["model"], "never another model");
    run(&mut node, &tid, &second, 3, ended(TurnOutcome::Completed)).await;
    let row = wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(router.feedback().is_empty(), "{:?}", router.feedback());
}

/// Every account the router can lease lacks the model: the turn fails
/// saying so, with what the last one said, and never as at a usage limit.
/// It is not watched: the router is never asked again for it, though an
/// account frees up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_model_no_account_offers_fails_the_turn_saying_so_and_is_not_watched() {
    let router = Router::start(vec![leased("ag-2", "ya29.two"), (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }))]).await;
    router.sticks(leased("ag-1", "ya29.one"));
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-unadvertised-all", &router, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]).await;
    let thread = client.created("thread.create", json!({ "title": "On Neon", "harness": "antigravity", "model": "gemini-4-neon" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    for (n, account) in ["pill-router:ag-1", "pill-router:ag-2"].into_iter().enumerate() {
        let turn = a_turn(&mut node, QUICK).await;
        assert_eq!(token_of(&turn).0, account);
        run(&mut node, &tid, &turn, 1 + 2 * n as u64, failed(NOT_OFFERED)).await;
    }
    let row = failed_for_good(&mut client, &mut node, &thread).await;
    let reason = row["last_turn"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("does not advertise the requested model") && reason.contains(NOT_OFFERED), "{row}");
    assert!(!reason.contains("usage limit"), "{row}");
    assert_eq!(row["queued"][0]["text"], "Do the thing", "its message is kept: {row}");
    let asked = router.leases();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert_eq!(asked[2].body["exclude_accounts"], json!(["ag-1", "ag-2"]));
    // Not watched: over several of the watch's looks, nothing is asked.
    router.answer(vec![leased("ag-3", "ya29.three")]);
    no_turn(&mut node, Duration::from_millis(3_500)).await;
    assert_eq!(router.leases().len(), 3, "never asked again");
    assert!(router.feedback().is_empty(), "{:?}", router.feedback());
}

/// More accounts lack the model than a turn is tried on at once: it stops
/// after those tries, failing with what the harness said, and is told to
/// nobody nor tried again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_tries_only_so_many_accounts_that_do_not_offer_its_model() {
    let tries = pill_hub::grants::MOST_ROTATIONS as usize + 1;
    let router = Router::start((2..=tries + 1).map(|n| leased(&format!("ag-{n}"), &format!("ya29.{n}"))).collect()).await;
    router.sticks(leased("ag-1", "ya29.1"));
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-unadvertised-cap", &router, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]).await;
    let thread = client.created("thread.create", json!({ "title": "On Neon", "harness": "antigravity", "model": "gemini-4-neon" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    for n in 1..=tries {
        let turn = a_turn(&mut node, QUICK).await;
        assert_eq!(token_of(&turn).0, format!("pill-router:ag-{n}"));
        run(&mut node, &tid, &turn, 2 * n as u64 - 1, failed(NOT_OFFERED)).await;
    }
    let row = failed_for_good(&mut client, &mut node, &thread).await;
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains(NOT_OFFERED) && !why.contains("usage limit")), "{row}");
    no_turn(&mut node, Duration::from_millis(2_500)).await;
    let asked = router.leases();
    assert_eq!(asked.len(), tries, "{asked:?}");
    let left_out: Vec<String> = (1..tries).map(|n| format!("ag-{n}")).collect();
    assert_eq!(asked[tries - 1].body["exclude_accounts"], json!(left_out));
    assert!(router.feedback().is_empty(), "{:?}", router.feedback());
}

/// The model is there under another effort, or the session listed none at
/// all (B129): no other account would change that. The turn fails at once,
/// on its one try, and no account is left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_model_offered_at_another_effort_or_a_session_listing_none_fails_at_once() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-unadvertised-control", &router, &[]).await;
    for error in [
        "harness protocol error: agent does not advertise requested model gemini-4-neon-high; available models: gemini-4-neon, gemini-helium",
        "harness protocol error: agent does not advertise requested model gemini-4-neon-high: the session advertised no models",
    ] {
        let thread = client.created("thread.create", json!({ "title": "On Neon", "harness": "antigravity", "model": "gemini-4-neon" }));
        let tid = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
        let turn = a_turn(&mut node, QUICK).await;
        assert_eq!(turn.thread, tid);
        run(&mut node, &tid, &turn, 1, failed(error)).await;
        let row = failed_for_good(&mut client, &mut node, &thread).await;
        assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains(error)), "{row}");
        no_turn(&mut node, Duration::from_millis(1_500)).await;
    }
    let asked = router.leases();
    assert!(asked.iter().all(|took| took.body["exclude_accounts"] == json!([])), "{asked:?}");
    assert!(router.feedback().is_empty(), "{:?}", router.feedback());
}

/// Review 1 P1-1: Antigravity's usage-limit banner on the only account the
/// router can lease, before it wrote anything. Reported as `quota_exhausted`
/// with its whole reset, the turn is tried again on another account with
/// the member's own message (its harness never read it); there is none, so
/// it fails, saying every account it could lease is at a usage limit, and
/// that message goes back at the head of the queue under a `failed-` id.
/// It is no dead end: its harness's watch asks the router again on its
/// cadence, and once an account is leased the thread is resumed with that
/// message, never swapped for a carry-on, once: nothing is queued twice and
/// no other turn follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_banner_on_the_last_account_is_watched_and_resumed_once_one_is_leased() {
    const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.";
    let router = Router::start(vec![leased("ag-1", "ya29.one"), (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }))]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-last-account", &router, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]).await;
    let thread = client.created("thread.create", json!({ "title": "One account", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first).0, "pill-router:ag-1");
    run(&mut node, &tid, &first, 1, failed(BANNER)).await;
    // Tried again on another account: there is none.
    let row = wait("the turn failed with no account left", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("every Antigravity account it could lease is at a usage limit") && why.contains("reset in 51 minutes, 9 seconds")), "{row}");
    // The member's message, never read, waits at the head of the queue.
    assert_eq!(row["queued"][0]["text"], "Do the thing", "{row}");
    assert!(row["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "{row}");
    let told = router.feedback();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].body["outcome"], "quota_exhausted");
    assert_eq!(told[0].body["retry_after_secs"], 51 * 60 + 9);
    // Watched: the router is asked again on the watch's cadence, and while
    // it has no account the thread waits.
    let asked = router.leases().len();
    wait("the watch asked the router again", QUICK, || (router.leases().len() > asked).then_some(()));
    // An account frees up: the thread is resumed with the member's own
    // message, never a carry-on in its place.
    router.answer(vec![leased("ag-2", "ya29.two")]);
    let resumed = a_turn(&mut node, QUICK).await;
    assert_eq!(resumed.thread, tid);
    assert_eq!(resumed.message.text, "Do the thing");
    assert!(resumed.message.id.starts_with("failed-"), "{}", resumed.message.id);
    assert_eq!(token_of(&resumed), ("pill-router:ag-2".to_owned(), "ya29.two".to_owned()));
    run(&mut node, &tid, &resumed, 3, ended(TurnOutcome::Completed)).await;
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{row}");
    no_turn(&mut node, Duration::from_millis(2_500)).await;
}

/// What the notices of `thread` say.
fn notices_of(client: &mut Client, thread: &str) -> Vec<String> {
    let notices = client.get("rows", json!({ "kind": "notice" }));
    notices.as_array().unwrap().iter().filter_map(|n| n["row"]["text"].as_str()).filter(|text| text.contains(thread)).map(str::to_owned).collect()
}

/// The router's answers for a thread on its last account: one account
/// leased, then none.
async fn one_account_router() -> Router {
    Router::start(vec![leased("ag-1", "ya29.one"), (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }))]).await
}

/// Antigravity, on the last account the router can lease, writes part of
/// its answer to "Do the thing", then shows its usage-limit banner. Its
/// turn, tried again on another account, finds none and fails saying every
/// account it could lease is at a usage limit, with the banner as it said
/// it, and never that its message is still queued (its harness had read
/// it): the hub keeps its carry-on, and says it carries on. The thread's
/// id, by its text and as parsed.
async fn output_then_banner_on_the_last_account(client: &mut Client, node: &mut StandIn, router: &Router) -> (String, ThreadId) {
    const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.";
    let thread = client.created("thread.create", json!({ "title": "One account", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    let first = a_turn(node, QUICK).await;
    assert_eq!(token_of(&first).0, "pill-router:ag-1");
    // It writes, then stops at the banner.
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Doing the thing now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed(BANNER)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    // Tried again on another account: there is none.
    let row = wait("the turn failed with no account left", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let reason = row["last_turn"]["reason"].as_str().unwrap_or_default().to_owned();
    assert!(reason.contains("every Antigravity account it could lease is at a usage limit"), "{reason}");
    assert!(reason.contains("Your limit will reset in 51 minutes, 9 seconds"), "the banner as it said it: {reason}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "its message was read: nothing of it is queued again: {row}");
    // The hub ends the turn in the record first and posts its notice after
    // (`Runner::fail_turn`): the turn's end seen above is no sign the notice
    // is in yet. Its own notice (every one `fail_turn` posts says the turn
    // "could not start") is waited for, then what it says is checked, so a
    // change of wording fails here with what was said, never a blind wait.
    let told = wait("the notice that the turn could not start", QUICK, || {
        let told = notices_of(client, &thread);
        told.iter().any(|text| text.contains("could not start")).then_some(told)
    });
    assert!(told.iter().any(|text| text.contains("every Antigravity account it could lease is at a usage limit") && text.contains("It carries on once it can run again.")), "{told:?}");
    assert!(told.iter().all(|text| !text.contains("Its message is still queued")), "a message said queued that is not: {told:?}");
    assert_eq!(router.feedback().len(), 1);
    (thread, tid)
}

/// The thread of [`output_then_banner_on_the_last_account`], resumed on
/// `ag-2`, is told to carry on, and runs that once: it ends, nothing waits
/// in its queue, and no other turn follows.
async fn carries_on_once_on_the_next_account(client: &mut Client, node: &mut StandIn, router: &Router, thread: &str, tid: &ThreadId) {
    router.answer(vec![leased("ag-2", "ya29.two")]);
    let resumed = a_turn(node, QUICK).await;
    assert_eq!(&resumed.thread, tid);
    assert!(resumed.message.text.contains("Carry on from where it stopped"), "{:?}", resumed.message.text);
    assert_eq!(token_of(&resumed), ("pill-router:ag-2".to_owned(), "ya29.two".to_owned()));
    run(node, tid, &resumed, 4, ended(TurnOutcome::Completed)).await;
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{row}");
    no_turn(node, Duration::from_millis(2_500)).await;
}

/// Review 2 P2-A, with no restart: the carry-on the hub kept for a thread
/// whose harness wrote before the banner on the last account runs once the
/// watch's probe leases an account, once: never a second carry-on queued
/// beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_banner_after_output_on_the_last_account_carries_on_once_one_is_leased() {
    let router = one_account_router().await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-last-account-output", &router, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]).await;
    let (thread, tid) = output_then_banner_on_the_last_account(&mut client, &mut node, &router).await;
    // Watched: the router is asked again on the watch's cadence, and while
    // it has no account the thread waits.
    let asked = router.leases().len();
    wait("the watch asked the router again", QUICK, || (router.leases().len() > asked).then_some(()));
    no_turn(&mut node, Duration::from_millis(1_500)).await;
    carries_on_once_on_the_next_account(&mut client, &mut node, &router, &thread, &tid).await;
}

/// Review 2 P2-A: as above, with the hub restarted while the router still
/// has no account. The turn's end, read again, is a limit, so the thread
/// is watched again; once the router leases an account it is resumed, told
/// to carry on, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_banner_after_output_on_the_last_account_is_watched_again_after_a_restart() {
    let router = one_account_router().await;
    let Setup { _scratch: scratch, mut hub, mut client, mut node, paired: (node_id, key) } = setup("lease-last-account-restart", &router, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]).await;
    let (thread, tid) = output_then_banner_on_the_last_account(&mut client, &mut node, &router).await;
    drop(node);
    hub.stop();
    let asked = router.leases().len();
    hub.start_again();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let mut client = hub.client();
    // Watched again, as the restarted hub's log says once it has looked.
    let log = scratch.dir.join("hub.log");
    wait("the restarted hub watched the thread again", QUICK, || {
        std::fs::read_to_string(&log).ok().filter(|said| said.contains("1 threads stopped at a limit before the restart are watched again")).map(|_| ())
    });
    // The router is asked on the watch's cadence.
    wait("the watch asked the router again after the restart", QUICK, || (router.leases().len() > asked).then_some(()));
    no_turn(&mut node, Duration::from_millis(1_500)).await;
    carries_on_once_on_the_next_account(&mut client, &mut node, &router, &thread, &tid).await;
}

/// P0 (Review 1 P2-2): a node that comes back while its leased turn is
/// open (it says the turn is live) is never handed that turn again, nor
/// leased for it again: the hub waits for the turn's own end. Handed again,
/// the turn's failure would be blamed on the second lease, though its
/// process ran on the first.
///
/// The node never says it took the turn before it drops, so the message
/// stays queued with the transcript naming it as sent: on its return the
/// hub reads it as handed, and only the turn being open keeps it from going
/// again. Its account is spoiled first, by a sibling thread's limit on the
/// same lease, so going again would lease another account (`ag-b`), not
/// reuse the node's. The sibling's own retry is held a minute, out of the
/// way. The late acknowledgement then dequeues the message, and the turn's
/// own end ends it, with no second turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_open_on_a_node_that_comes_back_is_never_handed_or_leased_again() {
    let router = Router::start(vec![leased("ag-a", "tok-a"), leased("ag-b", "tok-b")]).await;
    let Setup { _scratch, hub, mut client, mut node, paired } = setup("lease-open-back", &router, &[("PILL_HUB_RETRY_LEAST_MS", "60000")]).await;
    let thread = client.created("thread.create", json!({ "title": "Long work", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Take a while" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first), ("pill-router:ag-a".to_owned(), "tok-a".to_owned()));
    assert_eq!(router.leases().len(), 1);
    // The turn runs and writes, its start never acknowledged: its message
    // is still queued, and handed.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Working on it"))).await;
    node.until("the turn's words, acknowledged", |frame| acked(frame, &tid, 2)).await;
    let (row, _) = client.thread(&thread);
    let queued = row["queued"].as_array().cloned().unwrap_or_default();
    assert_eq!(queued.len(), 1, "{row}");
    assert_eq!(queued[0]["text"], "Take a while", "{row}");
    // A sibling on the node's lease hits a limit on `ag-a`: it is reported,
    // and spoiled, so the open turn handed again would lease `ag-b`.
    let sibling = client.created("thread.create", json!({ "title": "Spoils A", "harness": "antigravity" }));
    let sib_tid = thread_id(&sibling);
    client.done("thread.send", json!({ "thread": sibling, "text": "Spoil A" }));
    let sib_turn = a_turn(&mut node, QUICK).await;
    assert_eq!(sib_turn.thread, sib_tid);
    assert_eq!(token_of(&sib_turn), ("pill-router:ag-a".to_owned(), "tok-a".to_owned()), "the node's lease, reused");
    assert_eq!(router.leases().len(), 1);
    run(&mut node, &sib_tid, &sib_turn, 1, failed("429 RESOURCE_EXHAUSTED")).await;
    wait("the sibling's limit reported", QUICK, || (router.feedback().len() == 1).then_some(()));
    let told = router.feedback();
    assert_eq!(told[0].body["account_id"], "ag-a", "{told:?}");
    assert_eq!(router.leases().len(), 1, "the sibling's retry is held: {:?}", router.leases());
    // The node drops and comes back, the turn still live on it.
    node.close().await;
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &paired.0, &paired.1, std::slice::from_ref(&tid)).await;
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if turn.thread == tid => panic!("the open turn was handed again: {} (leases {:?})", turn.id, router.leases()),
            Ok(HubFrame::StartTurn(turn)) if turn.thread == sib_tid => panic!("the sibling's held retry was handed: {}", turn.id),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why.contains("no frame in time") => break,
            Err(why) => panic!("the line closed: {why}"),
        }
    }
    assert_eq!(router.leases().len(), 1, "leased once: {:?}", router.leases());
    let (row, _) = client.thread(&thread);
    let queued = row["queued"].as_array().cloned().unwrap_or_default();
    assert_eq!(queued.len(), 1, "still queued, still handed: {row}");
    assert_eq!(queued[0]["text"], "Take a while", "{row}");
    // The late acknowledgement takes it off the queue; its own end ends it,
    // as any.
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let row = wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "dequeued, never run again: {row}");
    assert_eq!(router.leases().len(), 1);
    let told = router.feedback();
    assert_eq!(told.len(), 1, "only the sibling's limit: {told:?}");
    assert_eq!(told[0].body["account_id"], "ag-a", "{told:?}");
}

/// Answers the node's frames for a while; a turn among them, a grant taking
/// the node's lease back, or a grant of any account but `held` (the lease
/// the node holds, sent again as it comes back) is a failure.
async fn nothing_sent(node: &mut StandIn, quiet: Duration, held: Option<&str>) {
    let until = Instant::now() + quiet;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) => panic!("a turn reached the node while the record could not be read: {}", turn.message.text),
            Ok(HubFrame::Grant(grant)) if grant.revoked => panic!("the node's grant was taken back while the record could not be read: {}", grant.account),
            Ok(HubFrame::Grant(grant)) if Some(grant.account.as_str()) != held => panic!("a grant reached the node while the record could not be read: {}", grant.account),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why.contains("no frame in time") => return,
            Err(why) => panic!("the line closed: {why}"),
        }
    }
}

/// P2-1 and the P0 revocation trap: while the record cannot say how
/// Antigravity is signed in (its routing, its accounts), a turn is neither
/// leased for (never on the environment's broker for want of a routing),
/// nor started, nor is the node's lease taken back; each turn starts once
/// the record answers, the second on the node's lease as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unread_record_never_leases_from_nothing_nor_takes_the_nodes_lease_back() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    // Its turns wait for their node as long as it takes, and the node may be
    // away a while without its turns being cut.
    let Setup { _scratch, hub, mut client, node, paired: (node_id, key) } = setup("lease-unread", &router, &[("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", "600000")]).await;
    // An account Antigravity does not run on: every read of all the
    // accounts meets it (what a lease is asked with, the grants' upkeep),
    // and no other read this turn's start makes (the thread names no model).
    client.done("account.add", json!({ "name": "Unreadable", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "zz-model": "" } }));
    let agy = client.created("thread.create", json!({ "title": "Leased", "harness": "antigravity" }));
    let id = thread_id(&agy);
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let (row, body): (String, String) = db.query_row("SELECT id, body FROM r_account WHERE body LIKE '%Unreadable%'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    let unreadable = || db.execute("UPDATE r_account SET body = ?1 WHERE id = ?2", rusqlite::params!["{ not json", row]).unwrap();
    let readable = || db.execute("UPDATE r_account SET body = ?1 WHERE id = ?2", rusqlite::params![body, row]).unwrap();

    // Each turn is admitted (the record reads the accounts to run it) while
    // its node is away, then the accounts become unreadable and the node
    // comes back: the turn's start meets the unread record.
    node.close().await;
    client.done("thread.send", json!({ "thread": agy, "text": "First" }));
    wait("the first turn admitted", QUICK, || (client.thread(&agy).0["state"] == "running").then_some(()));
    unreadable();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    // Unread: nothing leased, granted or started.
    nothing_sent(&mut node, Duration::from_secs(3), None).await;
    assert!(router.leases().is_empty(), "leased on a routing read as nothing: {:?}", router.leases());
    readable();
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(first.message.text, "First");
    assert_eq!(token_of(&first), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()));
    run(&mut node, &id, &first, 1, ended(TurnOutcome::Completed)).await;
    // The hub acknowledging the end is not the record ending the turn:
    // until it has, the thread still reads as running, and the second
    // turn's admission below would be seen in the first turn, then made to
    // meet the unread record instead of the turn's start.
    let row = wait("the first turn's end", QUICK, || {
        let (row, _) = client.thread(&agy);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");

    // The node holds its lease. Unread again: it is never taken back (it is
    // only sent again, as it was, as the node comes back).
    node.close().await;
    client.done("thread.send", json!({ "thread": agy, "text": "Second" }));
    wait("the second turn admitted", QUICK, || (client.thread(&agy).0["state"] == "running").then_some(()));
    unreadable();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    nothing_sent(&mut node, Duration::from_secs(3), Some("pill-router:ag-1")).await;
    assert_eq!(router.leases().len(), 1, "not leased again while unread");
    readable();
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(second.message.text, "Second");
    assert_eq!(token_of(&second), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()), "the node's lease, as it was");
    assert_eq!(router.leases().len(), 1, "leased once");
}

// --- itm_01M9Q9STNRRZ24BHBQKCRAK3E0: the limit watch's wake clears the
// accounts a turn was limited on -----------------------------------------

/// An Antigravity quota error, as Google says it.
const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";

/// pill-router with every account it can lease left out: 429, wait.
fn every_one_left_out() -> (u16, Value) {
    (429, json!({ "__retry_after": 120, "error": { "type": "rate_limit_error", "message": "every eligible account is excluded" } }))
}

/// The accounts a lease was asked with left out.
fn left_out(took: &Took) -> Vec<String> {
    took.body["exclude_accounts"].as_array().map(|all| all.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

/// How long a failed account is left out of every thread's leases: the
/// report's bound and the shared moment after.
fn shared_left_out() -> Duration {
    pill_hub::grant_broker::FEEDBACK_WITHIN + Duration::from_millis(pill_hub::grants::RECENT_FAILURE_MS as u64)
}

/// Waits for the limit watch's probe to ask pill-router with nothing left
/// out (among the leases asked after the first `after`): the moment every
/// thread left the failed accounts out is past, so the next probe may be
/// leased one of them. Waited for as the router sees it, never guessed from
/// a clock (a loaded hub reports a failure late). How many leases were asked
/// by then.
fn a_probe_leaves_nothing_out(router: &Router, after: usize) -> usize {
    wait("the watch's probe asked with nothing left out", shared_left_out() + QUICK, || {
        let asked = router.leases();
        asked.iter().skip(after).any(|took| left_out(took).is_empty()).then_some(asked.len())
    })
}

/// A thread whose turn fails on `ag-1`..`ag-4` in turn, each at `errors`'
/// error (every rotation a turn has), and is then held for a lease: the
/// router, asked with all four left out, answers 429. Returns the thread,
/// its id, and how many leases were asked by then.
async fn held_after_every_rotation(client: &mut Client, node: &mut StandIn, router: &Router, errors: [&str; 4]) -> (String, ThreadId, usize) {
    let thread = client.created("thread.create", json!({ "title": "Every account at a limit", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    for (k, error) in errors.into_iter().enumerate() {
        let turn = a_turn(node, QUICK).await;
        assert_eq!(turn.message.text, "Do the thing");
        assert_eq!(token_of(&turn).0, format!("pill-router:ag-{}", k + 1));
        run(node, &tid, &turn, 1 + 2 * k as u64, failed(error)).await;
    }
    wait("the lease asked with every account left out", QUICK, || (router.leases().len() >= 5).then_some(()));
    let asked = router.leases();
    assert_eq!(left_out(&asked[4]), vec!["ag-1", "ag-2", "ag-3", "ag-4"], "{:?}", asked[4].body);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "held, not refused: {row}");
    (thread, tid, 5)
}

/// The live spin (P1): a turn limited on every account it rotated
/// through is held for a lease (429). Once those limits are past, the
/// watch's probe leases one of them, `ag-1`, for the node, and wakes the
/// turn: it runs on the node's lease, with no call to the router. Before,
/// it still left out every account it had been limited on, refused the
/// node's lease, asked the router with them all left out, was answered 429
/// and held again, woken every 30s, for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_woken_by_the_limit_watch_runs_on_the_nodes_recovered_lease() {
    let router = Router::start(vec![leased("ag-1", "ya29.one"), leased("ag-2", "ya29.two"), leased("ag-3", "ya29.three"), leased("ag-4", "ya29.four"), every_one_left_out()]).await;
    let env = [("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_RETRY_MS", "120000"), ("PILL_HUB_RETRY_MOST_MS", "120000")];
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-wake-limited", &router, &env).await;
    let (thread, tid, held) = held_after_every_rotation(&mut client, &mut node, &router, [QUOTA; 4]).await;
    // Every thread leaves those accounts out a moment: the probe is
    // answered 429 meanwhile, and the turn waits.
    let asked = a_probe_leaves_nothing_out(&router, held);
    // `ag-1`'s limit is past: the probe is leased it, and the node's
    // session stays bound to it (a confirmation of it, however late under
    // load, gets it again); anything asked with accounts left out is
    // answered 429.
    router.sticks(leased("ag-1", "ya29.back"));
    router.answer(vec![every_one_left_out()]);
    let woken = a_turn(&mut node, QUICK).await;
    assert_eq!(woken.thread, tid);
    assert_eq!(woken.message.text, "Do the thing");
    assert_eq!(token_of(&woken), ("pill-router:ag-1".to_owned(), "ya29.back".to_owned()), "the node's recovered lease");
    // Only the watch's probes asked since, nothing left out: the woken
    // turn never asked with its stale exclusions.
    let after: Vec<Took> = router.leases().split_off(asked);
    assert!(!after.is_empty() && after.iter().all(|took| left_out(took).is_empty()), "{after:?}");
    let asked = router.leases().len();
    run(&mut node, &tid, &woken, 9, ended(TurnOutcome::Completed)).await;
    let row = wait("the woken turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(router.leases().len(), asked, "never asked again");
}

/// Long enough for the node's lease to need confirming again.
fn past_its_confirmation() -> Duration {
    Duration::from_millis(pill_hub::grants::CONFIRM_FOR_MS as u64 + 1_000)
}

/// Review 1 P1-1, at the runner: the node's lease, refused by the router
/// (its account switched off: 503), is never run on when the router then
/// cannot answer. The watch's probes that fail to reach it wake nothing,
/// and the turn stays held. Once the router leases it again, the held turn
/// runs on it. A lease the router never refused, past its confirmation
/// with the router unreachable, carries the next turn as it is
/// (`KeptUnconfirmed`), asked about first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_lease_is_never_run_on_while_the_router_then_cannot_answer() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let env = [("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_RETRY_MS", "120000"), ("PILL_HUB_RETRY_MOST_MS", "120000")];
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-refused-then-down", &router, &env).await;
    let thread = client.created("thread.create", json!({ "title": "Switched off", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()));
    run(&mut node, &tid, &first, 1, ended(TurnOutcome::Completed)).await;
    wait("the first turn's end", QUICK, || (client.thread(&thread).0["state"] != "running").then_some(()));

    // Past its confirmation, `ag-1` switched off in pill-router: the next
    // turn's confirmation is refused, and it is held.
    tokio::time::sleep(past_its_confirmation()).await;
    router.answer(vec![(503, json!({ "error": { "type": "no_eligible_account", "message": "no enabled Antigravity account is configured for this request" } }))]);
    let before = router.leases().len();
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    wait("the confirmation refused", QUICK, || (router.leases().len() > before).then_some(()));
    // The router then cannot answer: the watch's probes fail and wake
    // nothing; the refused lease is never run on.
    router.answer(vec![(502, json!({ "error": { "message": "bad gateway" } }))]);
    let probed = router.leases().len();
    wait("the watch's probe", QUICK, || (router.leases().len() > probed).then_some(()));
    no_turn(&mut node, Duration::from_secs(4)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "held");

    // The router back, leasing it again: the held turn runs on it.
    router.answer(vec![leased("ag-1", "ya29.one")]);
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(second.message.text, "Second");
    assert_eq!(token_of(&second), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()));
    run(&mut node, &tid, &second, 3, ended(TurnOutcome::Completed)).await;
    wait("the second turn's end", QUICK, || (client.thread(&thread).0["state"] != "running").then_some(()));

    // Past its confirmation again, the router unreachable: a lease it
    // never refused carries the next turn as it is, asked about first.
    tokio::time::sleep(past_its_confirmation()).await;
    router.answer(vec![(502, json!({ "error": { "message": "bad gateway" } }))]);
    let before = router.leases().len();
    client.done("thread.send", json!({ "thread": thread, "text": "Third" }));
    let third = a_turn(&mut node, QUICK).await;
    assert_eq!(third.message.text, "Third");
    assert_eq!(token_of(&third), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()), "kept unconfirmed");
    assert!(router.leases().len() > before, "asked to confirm it first");
}

/// As above, with the turn's first account turned away by Google: the
/// wake leases the limited accounts again, never the banned one. The
/// probe leases the banned account for the node; the woken turn refuses
/// it and asks for a lease with it alone left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_woken_by_the_limit_watch_still_leaves_its_banned_account_out() {
    let router = Router::start(vec![leased("ag-1", "ya29.one"), leased("ag-2", "ya29.two"), leased("ag-3", "ya29.three"), leased("ag-4", "ya29.four"), every_one_left_out()]).await;
    let env = [("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_RETRY_MS", "120000"), ("PILL_HUB_RETRY_MOST_MS", "120000")];
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-wake-banned", &router, &env).await;
    let (thread, tid, held) = held_after_every_rotation(&mut client, &mut node, &router, ["403 PERMISSION_DENIED: TOS_VIOLATION", QUOTA, QUOTA, QUOTA]).await;
    let asked = a_probe_leaves_nothing_out(&router, held);
    router.answer(vec![leased("ag-1", "ya29.back"), leased("ag-2", "ya29.two-back"), every_one_left_out()]);
    let woken = a_turn(&mut node, QUICK).await;
    assert_eq!(woken.thread, tid);
    assert_eq!(token_of(&woken), ("pill-router:ag-2".to_owned(), "ya29.two-back".to_owned()), "a limited account, leased again");
    // The probe (nothing left out), then the woken turn's own, with the
    // ban alone left out.
    let mut after: Vec<Took> = router.leases().split_off(asked);
    let own = after.pop().expect("the turn's own lease");
    assert_eq!(left_out(&own), vec!["ag-1"], "the ban alone: {:?}", own.body);
    assert!(!after.is_empty() && after.iter().all(|took| left_out(took).is_empty()), "{after:?}");
    run(&mut node, &tid, &woken, 9, ended(TurnOutcome::Completed)).await;
    let row = wait("the woken turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// Review 1 P2-1: a wake keeps the limit the turn stopped at. The turn's
/// first account was turned away by Google (`ag-1`), the others limited;
/// held for a lease (429), it is woken once the probe leases `ag-1` for the
/// node. It refuses `ag-1`, still banned for it, and asks pill-router with
/// it alone left out: there is none (503). It fails as at a usage limit,
/// with the limit it hit, and is watched, never left for a person: the
/// watch resumes it on its own, with the message its harness never read,
/// and it runs to its end. (Resumed, the message runs as a turn of its own,
/// which the failed turn's ban does not hold to: the node's lease does.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_woken_turn_with_a_ban_and_no_account_left_fails_at_its_limit_and_is_watched() {
    let no_account = (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }));
    let router = Router::start(vec![leased("ag-1", "ya29.one"), leased("ag-2", "ya29.two"), leased("ag-3", "ya29.three"), leased("ag-4", "ya29.four"), every_one_left_out()]).await;
    let env = [("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_RETRY_MS", "120000"), ("PILL_HUB_RETRY_MOST_MS", "120000")];
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-wake-banned-none", &router, &env).await;
    let (thread, tid, held) = held_after_every_rotation(&mut client, &mut node, &router, ["403 PERMISSION_DENIED: TOS_VIOLATION", QUOTA, QUOTA, QUOTA]).await;
    let asked = a_probe_leaves_nothing_out(&router, held);
    // The probe's lease binds the node's session to `ag-1`: asked again
    // with nothing left out (a confirmation of it), the router gives it
    // again; with `ag-1` left out, it has none.
    router.sticks(leased("ag-1", "ya29.back"));
    router.answer(vec![no_account]);
    // Woken, it asks with the ban alone left out, and fails as at a limit.
    let row = wait("the woken turn failed with no account left", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    let own = router.leases().split_off(asked).into_iter().find(|took| !left_out(took).is_empty()).expect("the woken turn's own lease");
    assert_eq!(left_out(&own), vec!["ag-1"], "the ban alone: {:?}", own.body);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let reason = row["last_turn"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("every Antigravity account it could lease is at a usage limit"), "failed as at a limit, so watched: {row}");
    assert!(reason.contains("Your quota will reset after 2h32m0s"), "the limit it hit, as it said it: {reason}");
    assert_eq!(row["queued"][0]["text"], "Do the thing", "its message, never read, waits at the head of the queue: {row}");
    // Watched: resumed by the watch with no person asked, on the node's
    // lease, and it runs to its end.
    let leased_before = router.leases().len();
    let resumed = a_turn(&mut node, QUICK).await;
    assert_eq!(resumed.thread, tid);
    assert_eq!(resumed.message.text, "Do the thing");
    assert!(resumed.message.id.starts_with("failed-"), "{}", resumed.message.id);
    assert_eq!(token_of(&resumed), ("pill-router:ag-1".to_owned(), "ya29.back".to_owned()), "the node's lease");
    assert!(router.leases().split_off(leased_before).iter().all(|took| left_out(took).is_empty()), "no lease asked with the failed turn's exclusions");
    run(&mut node, &tid, &resumed, 9, ended(TurnOutcome::Completed)).await;
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// A thread stopped at a limit on its last account (the router had no
/// other to lease) is resumed once the watch's probe leases that very
/// account again, past its limit: on the node's lease, with no call to the
/// router. Coverage of the resume path, not a red/green test of its clear:
/// the resumed message runs as a turn of its own, which the stopped turn's
/// exclusions never matched (a turn the record names no turn for is
/// `grants::tests::a_limit_watch_wake_clears_a_turn_with_no_name_and_nothing_else`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_stopped_on_its_last_account_resumes_on_that_account_once_recovered() {
    let router = one_account_router().await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-resume-limited", &router, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]).await;
    let thread = client.created("thread.create", json!({ "title": "One account", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Do the thing" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&first).0, "pill-router:ag-1");
    run(&mut node, &tid, &first, 1, failed(QUOTA)).await;
    let row = wait("the turn failed with no account left", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    // Its first lease asked nothing left out: only the watch's probes after
    // it are looked at.
    let asked = a_probe_leaves_nothing_out(&router, 1);
    no_turn(&mut node, Duration::from_millis(200)).await;
    router.answer(vec![leased("ag-1", "ya29.back"), (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }))]);
    let resumed = a_turn(&mut node, QUICK).await;
    assert_eq!(resumed.thread, tid);
    assert_eq!(resumed.message.text, "Do the thing");
    assert_eq!(token_of(&resumed), ("pill-router:ag-1".to_owned(), "ya29.back".to_owned()), "the node's recovered lease");
    let after: Vec<Took> = router.leases().split_off(asked);
    assert!(!after.is_empty() && after.iter().all(|took| left_out(took).is_empty()), "only the watch's probes asked: {after:?}");
    run(&mut node, &tid, &resumed, 3, ended(TurnOutcome::Completed)).await;
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

// --- itm_01M9SRR380281AG4G1YX9KR6W5: an admission the store could not read
// for is asked for again --------------------------------------------------

/// A message queued on a warm thread while the record cannot read what
/// admitting its turn reads (an unrelated account's row) is not dropped:
/// nothing reaches the node and no lease is taken while unread, and once
/// the record reads again it starts by itself, on the node's lease as it
/// was, with nothing else sent, dialled or done to wake it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unread_record_at_admission_retries_and_starts_once_readable() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub, mut client, mut node, .. } = setup("lease-unread-admission", &router, &[("PILL_HUB_RETRY_MOST_MS", "500")]).await;
    client.done("account.add", json!({ "name": "Unreadable", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "zz-model": "" } }));
    let agy = client.created("thread.create", json!({ "title": "Admitted", "harness": "antigravity" }));
    let id = thread_id(&agy);
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let (row, body): (String, String) = db.query_row("SELECT id, body FROM r_account WHERE body LIKE '%Unreadable%'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();

    // The first turn runs and ends: the thread is warm, the node holds its
    // lease.
    client.done("thread.send", json!({ "thread": agy, "text": "First" }));
    let first = a_turn(&mut node, QUICK).await;
    assert_eq!(first.message.text, "First");
    run(&mut node, &id, &first, 1, ended(TurnOutcome::Completed)).await;
    let row_after = wait("the first turn's end", QUICK, || {
        let (row, _) = client.thread(&agy);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row_after["last_turn"]["how"], "completed", "{row_after}");
    assert_eq!(router.leases().len(), 1);

    // Unread before the second message: its admission meets the unread row.
    db.execute("UPDATE r_account SET body = ?1 WHERE id = ?2", rusqlite::params!["{ not json", row]).unwrap();
    client.done("thread.send", json!({ "thread": agy, "text": "Second" }));
    nothing_sent(&mut node, Duration::from_secs(3), Some("pill-router:ag-1")).await;
    assert_eq!(router.leases().len(), 1, "not leased again while unread");
    let (held, _) = client.thread(&agy);
    assert_ne!(held["state"], "running", "not admitted while unread: {held}");
    assert!(held["queued"].as_array().is_some_and(|queued| queued.iter().any(|message| message["text"] == "Second")), "still queued: {held}");

    // Readable again, and nothing else: the second turn starts by itself.
    db.execute("UPDATE r_account SET body = ?1 WHERE id = ?2", rusqlite::params![body, row]).unwrap();
    let second = a_turn(&mut node, QUICK).await;
    assert_eq!(second.message.text, "Second");
    assert_eq!(token_of(&second), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()), "the node's lease, as it was");
    run(&mut node, &id, &second, 3, ended(TurnOutcome::Completed)).await;
    let done = wait("the second turn's end", QUICK, || {
        let (row, _) = client.thread(&agy);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(done["last_turn"]["how"], "completed", "{done}");
    assert_eq!(router.leases().len(), 1, "leased once");
}

/// The second message of a warm Antigravity thread, sent while the record
/// cannot read an unrelated account's row (what admitting it reads): the
/// thread, its node, and how to make the row unreadable and readable again.
struct Unread {
    agy: String,
    id: ThreadId,
    db: rusqlite::Connection,
    row: String,
    body: String,
}

impl Unread {
    fn unreadable(&self) {
        self.db.execute("UPDATE r_account SET body = ?1 WHERE id = ?2", rusqlite::params!["{ not json", self.row]).unwrap();
    }

    fn readable(&self) {
        self.db.execute("UPDATE r_account SET body = ?1 WHERE id = ?2", rusqlite::params![self.body, self.row]).unwrap();
    }
}

/// Runs a first turn to its end (the thread warm, the node holding its
/// lease), then makes the account unreadable and queues "Second".
async fn second_while_unread(hub: &HubProcess, client: &mut Client, node: &mut StandIn) -> Unread {
    client.done("account.add", json!({ "name": "Unreadable", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "zz-model": "" } }));
    let agy = client.created("thread.create", json!({ "title": "Admitted", "harness": "antigravity" }));
    let id = thread_id(&agy);
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let (row, body): (String, String) = db.query_row("SELECT id, body FROM r_account WHERE body LIKE '%Unreadable%'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    client.done("thread.send", json!({ "thread": agy, "text": "First" }));
    let first = a_turn(node, QUICK).await;
    assert_eq!(first.message.text, "First");
    run(node, &id, &first, 1, ended(TurnOutcome::Completed)).await;
    let ended_row = wait("the first turn's end", QUICK, || {
        let (row, _) = client.thread(&agy);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(ended_row["last_turn"]["how"], "completed", "{ended_row}");
    let unread = Unread { agy, id, db, row, body };
    unread.unreadable();
    client.done("thread.send", json!({ "thread": unread.agy, "text": "Second" }));
    unread
}

/// Past its tries, an admission the record could not read for is given up:
/// its message refused and still queued, the member told so (never to send
/// it again), no turn failed (none was admitted), and nothing starts by
/// itself once the record reads again. A member's new message lifts the
/// refusal and the queue runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admission_unread_past_its_tries_is_refused_queued_and_told() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub, mut client, mut node, .. } = setup("lease-unread-give-up", &router, &[("PILL_HUB_RETRY_MOST_MS", "200"), ("PILL_HUB_RETRY_TRIES", "2")]).await;
    let unread = second_while_unread(&hub, &mut client, &mut node).await;
    let thread = unread.id.to_string();
    let told = wait("the member told", QUICK, || {
        let notices = notices_of(&mut client, &thread);
        notices.into_iter().find(|text| text.contains("could not be asked for"))
    });
    assert!(told.contains("Its message is still queued."), "{told}");
    assert!(!told.to_lowercase().contains("send it again"), "{told}");
    nothing_sent(&mut node, Duration::from_secs(2), Some("pill-router:ag-1")).await;
    let (held, _) = client.thread(&unread.agy);
    assert_ne!(held["state"], "running", "{held}");
    assert_eq!(held["last_turn"]["how"], "completed", "no turn failed: {held}");
    assert!(held["queued"].as_array().is_some_and(|queued| queued.iter().any(|message| message["text"] == "Second")), "still queued: {held}");

    // Readable again: refused, so nothing starts by itself.
    unread.readable();
    nothing_sent(&mut node, Duration::from_secs(2), Some("pill-router:ag-1")).await;
    assert_eq!(router.leases().len(), 1);

    // A member's new message lifts the refusal: the queue runs.
    client.done("thread.send", json!({ "thread": unread.agy, "text": "Third" }));
    let next = a_turn(&mut node, QUICK).await;
    assert!(next.message.text.contains("Second"), "the refused head runs first: {}", next.message.text);
    assert_eq!(token_of(&next), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()), "the node's lease, as it was");
}

/// A member's message wakes an admission held for the record at once, not
/// at the end of a long wait: with every wait a minute, the second turn
/// starts within seconds of the record reading again and a member nudging.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_message_wakes_an_admission_held_for_the_record() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub, mut client, mut node, .. } = setup("lease-unread-wake", &router, &[("PILL_HUB_RETRY_LEAST_MS", "60000"), ("PILL_HUB_RETRY_MOST_MS", "60000")]).await;
    let unread = second_while_unread(&hub, &mut client, &mut node).await;
    // Held: its first try failed, its next is a minute off.
    nothing_sent(&mut node, Duration::from_secs(2), Some("pill-router:ag-1")).await;
    unread.readable();
    let woken = Instant::now();
    client.done("thread.send", json!({ "thread": unread.agy, "text": "Nudge" }));
    let next = a_turn(&mut node, Duration::from_secs(15)).await;
    assert!(woken.elapsed() < Duration::from_secs(30), "woken, not waited out: {:?}", woken.elapsed());
    assert!(next.message.text.contains("Second"), "the held head runs: {}", next.message.text);
    assert_eq!(token_of(&next), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()), "the node's lease, as it was");
}

/// R1: the thread's node coming back wakes an admission held for the
/// record at once, not at the end of a long wait: with every wait a minute,
/// the second turn starts within seconds of the record reading again and
/// the node dialling back in, with no message sent to wake it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_coming_back_wakes_an_admission_held_for_the_record() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub, mut client, mut node, paired } = setup("lease-unread-node-up", &router, &[("PILL_HUB_RETRY_LEAST_MS", "60000"), ("PILL_HUB_RETRY_MOST_MS", "60000")]).await;
    let unread = second_while_unread(&hub, &mut client, &mut node).await;
    // Held: its first try failed, its next is a minute off.
    nothing_sent(&mut node, Duration::from_secs(2), Some("pill-router:ag-1")).await;
    unread.readable();
    node.close().await;
    let woken = Instant::now();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &paired.0, &paired.1).await;
    let next = a_turn(&mut node, Duration::from_secs(15)).await;
    assert!(woken.elapsed() < Duration::from_secs(30), "woken, not waited out: {:?}", woken.elapsed());
    assert!(next.message.text.contains("Second"), "the held head runs: {}", next.message.text);
    assert_eq!(token_of(&next).0, "pill-router:ag-1", "leased on its one account");
}

/// R4: a change through the record that may repair what admitting reads
/// (here an account added, which reads as usable again) wakes an admission
/// held for the record at once, with nothing refused for a reconcile to
/// lift: with every wait a minute, the second turn starts within seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_usable_again_wakes_an_admission_held_for_the_record() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub, mut client, mut node, .. } = setup("lease-unread-repair", &router, &[("PILL_HUB_RETRY_LEAST_MS", "60000"), ("PILL_HUB_RETRY_MOST_MS", "60000")]).await;
    let unread = second_while_unread(&hub, &mut client, &mut node).await;
    nothing_sent(&mut node, Duration::from_secs(2), Some("pill-router:ag-1")).await;
    unread.readable();
    let woken = Instant::now();
    client.done("account.add", json!({ "name": "Spare", "kind": "sign_in", "provider": "codex", "format": "", "address": "", "models": { "gpt-x": "" } }));
    let next = a_turn(&mut node, Duration::from_secs(15)).await;
    assert!(woken.elapsed() < Duration::from_secs(30), "woken, not waited out: {:?}", woken.elapsed());
    assert!(next.message.text.contains("Second"), "the held head runs: {}", next.message.text);
    assert_eq!(token_of(&next), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()), "the node's lease, as it was");
}

/// TEAR-W10-FU1 P2-1: a turn whose first send waits on its lease (handed by
/// `on_leased`, never by the record's start) is a first send all the same:
/// its brief is stamped with the rotation it tells. A rotation changed
/// since it was first asked (a second note) is ended by the one fresh
/// session that told it, and the turn after it is not fresh again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_told_by_a_lease_held_first_send_starts_one_fresh_session() {
    let (status, mut slow) = leased("ag-1", "ya29.rotated");
    slow["__delay_ms"] = json!(300);
    let router = Router::start(vec![(status, slow)]).await;
    let scratch = Scratch::new("lease-rotation");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL", router.url.as_str()), ("PILL_HUB_RETRY_LEAST_MS", "100")]);
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = match StandIn::hello_full(&hub.address(), &node_id, &key, None, false, &["durable_steer", SESSION_ROTATION_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let thread = client.created("thread.create", json!({ "title": "Rotated on a lease", "harness": "antigravity" }));
    let id: ThreadId = thread.parse().unwrap();
    // Asked for, then changed (its note replaced): changed since it was
    // first asked.
    client.done("thread.rotate", json!({ "thread": thread, "handoff": "Note one." }));
    client.done("thread.rotate", json!({ "thread": thread, "handoff": "Note two: ship the PDF." }));
    let (row, _) = client.thread(&thread);
    assert!(row["rotation_pending"]["rev"].as_u64() > row["rotation_pending"]["floor_rev"].as_u64(), "{row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    wait("the lease asked for", QUICK, || (!router.leases().is_empty()).then_some(()));
    let first = a_turn(&mut node, QUICK).await;
    assert!(first.fresh_session, "the rotation pending is told");
    assert!(first.rotation_brief.as_deref().unwrap_or_default().contains("Note two: ship the PDF."), "{:?}", first.rotation_brief);
    node.send(&NodeFrame::Applied(Applied { id: first.id.clone(), ok: true, error: None, stopped: false, rotated: true })).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &id, 2)).await;
    let row = wait("the fresh session, noted", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["session_generation"].as_u64() == Some(1)).then_some(row)
    });
    assert!(row.get("rotation_pending").is_none(), "one ask, one fresh session: {row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Carry on" }));
    let second = a_turn(&mut node, QUICK).await;
    assert!(!second.fresh_session && second.rotation_brief.is_none(), "never a second fresh session for the same ask");
}

/// Lease wait (#37110): a turn held for its lease says so on its row, for
/// its screen, instead of a silent spinner: the harness, why (every account
/// at its quota), since when, when the hub asks again, the broker's later
/// reset where it said one, and the attempt. Asked again, the attempt and
/// when it asks next move on; leased and handed on, it is gone at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_held_for_its_lease_says_so_until_it_is_leased() {
    let none = || (503, json!({ "__retry_after": 120, "error": { "message": "no account free" } }));
    let router = Router::start(vec![none(), none(), leased("ag-1", "ya29.later")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-wait-shown", &router, &[("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_MOST_MS", "3000")]).await;
    let thread = client.created("thread.create", json!({ "title": "Wait for it", "harness": "antigravity" }));
    let at = u64::try_from(now_ms()).unwrap();
    client.done("thread.send", json!({ "thread": thread, "text": "Lease me later" }));
    let first = wait("the first wait shown", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["lease_wait"]["attempt"] == 1).then_some(row)
    });
    assert_eq!(first["state"], "running", "held, not refused: {first}");
    let shown = &first["lease_wait"];
    assert_eq!(shown["harness"], "antigravity", "{shown}");
    assert_eq!(shown["kind"], "quota", "{shown}");
    assert!(shown["reason"].as_str().unwrap().contains("503"), "{shown}");
    assert!(!shown["reason"].as_str().unwrap().contains('{'), "no raw JSON: {shown}");
    let since = shown["since"].as_u64().unwrap();
    let retry_at = shown["retry_at"].as_u64().unwrap();
    let reset_at = shown["reset_at"].as_u64().unwrap();
    assert!(since >= at.saturating_sub(1_000), "{shown}");
    assert!(retry_at > since && retry_at <= since + 3_500, "clamped to the most it waits: {shown}");
    assert!(reset_at > retry_at + 100_000, "the broker's later reset: {shown}");
    let second = wait("the second wait shown", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["lease_wait"]["attempt"] == 2).then_some(row)
    });
    let again = &second["lease_wait"];
    assert_eq!(again["since"].as_u64(), Some(since), "waiting since the first: {again}");
    assert!(again["retry_at"].as_u64().unwrap() > retry_at, "{again}");
    let turn = a_turn(&mut node, QUICK).await;
    assert_eq!(turn.message.text, "Lease me later");
    let (row, _) = client.thread(&thread);
    assert!(row["lease_wait"].is_null(), "leased and handed on: gone at once: {row}");
    assert_eq!(router.leases().len(), 3);
}

/// Lease wait (#37110): a turn held for its lease whose retry comes due
/// with nowhere to run it (its node gone) says it waits for a lease no
/// more, rather than `Retrying…` until it is placed: it still runs, waiting
/// for a machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lease_wait_is_cleared_once_its_retry_finds_no_machine() {
    let router = Router::start(vec![(503, json!({ "__retry_after": 60, "error": { "message": "no account free" } }))]).await;
    let Setup { _scratch, hub: _hub, mut client, node, .. } = setup("lease-wait-no-node", &router, &[("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_MOST_MS", "800"), ("PILL_HUB_NO_NODE_MS", "60000")]).await;
    let thread = client.created("thread.create", json!({ "title": "Nowhere to go", "harness": "antigravity" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Lease me" }));
    wait("the wait shown", QUICK, || {
        let (row, _) = client.thread(&thread);
        row["lease_wait"].is_object().then_some(())
    });
    node.close().await;
    let row = wait("the wait cleared once its retry finds no machine", QUICK, || {
        let (row, _) = client.thread(&thread);
        row["lease_wait"].is_null().then_some(row)
    });
    assert_eq!(row["state"], "running", "still waiting for a machine, not refused: {row}");
}

/// Lease wait (#37110): a broker that cannot answer for its accounts is
/// named as the broker, not a quota; a turn refused past its tries fails
/// and its row says it waits no more; and a turn stopped while held says
/// nothing of waiting either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lease_wait_names_the_broker_and_is_gone_once_given_up_or_stopped() {
    let router = Router::start(vec![(502, json!({ "error": { "message": "upstream down" } }))]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-wait-gone", &router, &[("PILL_HUB_RETRY_MS", "400"), ("PILL_HUB_RETRY_TRIES", "2")]).await;
    let given_up = client.created("thread.create", json!({ "title": "Give up", "harness": "antigravity" }));
    client.done("thread.send", json!({ "thread": given_up, "text": "Lease me" }));
    let held = wait("the broker's wait shown", QUICK, || {
        let (row, _) = client.thread(&given_up);
        row["lease_wait"].is_object().then_some(row)
    });
    assert_eq!(held["lease_wait"]["kind"], "broker", "{held}");
    assert_eq!(held["lease_wait"]["harness"], "antigravity", "{held}");
    let deadline = Instant::now() + QUICK;
    let ended = loop {
        no_turn(&mut node, Duration::from_millis(250)).await;
        let (row, _) = client.thread(&given_up);
        if row["state"] != "running" {
            break row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for it to give up: {row}");
    };
    assert_eq!(ended["last_turn"]["how"], "failed", "{ended}");
    assert!(ended["lease_wait"].is_null(), "given up: it waits no more: {ended}");

    // Stopped while held: gone with the turn.
    router.answer(vec![(503, json!({ "__retry_after": 60, "error": { "message": "no account free" } }))]);
    let stopped = client.created("thread.create", json!({ "title": "Stop it", "harness": "antigravity" }));
    client.done("thread.send", json!({ "thread": stopped, "text": "Lease me" }));
    wait("the stopped thread's wait shown", QUICK, || {
        let (row, _) = client.thread(&stopped);
        row["lease_wait"].is_object().then_some(())
    });
    client.done("thread.interrupt", json!({ "thread": stopped }));
    let deadline = Instant::now() + QUICK;
    let row = loop {
        no_turn(&mut node, Duration::from_millis(250)).await;
        let (row, _) = client.thread(&stopped);
        if row["state"] != "running" {
            break row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for the stop: {row}");
    };
    assert!(row["lease_wait"].is_null(), "stopped: it waits no more: {row}");
}

/// A thread that ran on its machine once, its next turn held for a lease
/// there, is stopped as that machine's line drops: the machine was never
/// handed the turn. Back without it, and the lease to be had again, it is
/// sent the thread's next message, never the stopped one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_stopped_while_held_for_its_lease_never_runs_once_its_machine_is_back() {
    let router = Router::start(vec![leased("ag-1", "ya29.first"), (503, json!({ "__retry_after": 60, "error": { "message": "no account free" } }))]).await;
    let Setup { _scratch, hub, mut client, mut node, paired: (node_id, key) } = setup("lease-wait-stopped-line-dropped", &router, &[("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_NODE_AWAY_MS", "600000")]).await;
    let thread = client.created("thread.create", json!({ "title": "Stop it", "harness": "antigravity" }));
    let tid: ThreadId = thread.parse().unwrap();
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = a_turn(&mut node, QUICK).await;
    run(&mut node, &tid, &first, 1, ended(TurnOutcome::Completed)).await;
    client.at_rest(&thread, 1, QUICK);
    // The first turn's lease is handed on as it is this long: past it, the
    // broker is asked again, and refuses.
    tokio::time::sleep(Duration::from_millis(pill_hub::grants::CONFIRM_FOR_MS as u64 + 1_000)).await;

    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let turn = wait("the second turn held for its lease", QUICK, || {
        let (row, _) = client.thread(&thread);
        row["lease_wait"].is_object().then(|| row["turn"].as_str().unwrap_or_default().to_owned())
    });
    client.done("thread.interrupt", json!({ "thread": thread }));
    node.close().await;

    router.answer(vec![leased("ag-1", "ya29.later")]);
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!((row["last_turn"]["turn"].as_str(), row["last_turn"]["how"].as_str()), (Some(turn.as_str()), Some("interrupted")), "{row}");
    assert_eq!(row["queued"].as_array().map(Vec::len).unwrap_or(0), 0, "its message left the queue: {row}");
    client.done("thread.send", json!({ "thread": thread, "text": "Third" }));
    assert_eq!(a_turn(&mut node, QUICK).await.message.text, "Third");
}

/// A broker that itself did not answer is asked again within moments, not
/// after the hub's whole interval: a turn is never minutes behind a broker
/// that is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_that_did_not_answer_is_asked_again_soon() {
    let router = Router::start(vec![(502, json!({ "error": { "message": "upstream down" } })), leased("ag-1", "ya29.one")]).await;
    let env = [("PILL_HUB_RETRY_MS", "600000"), ("PILL_HUB_RETRY_MOST_MS", "600000"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")];
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-broker-blip", &router, &env).await;
    let thread = client.created("thread.create", json!({ "title": "A blip", "harness": "antigravity" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Lease me" }));
    let turn = a_turn(&mut node, QUICK).await;
    assert_eq!(token_of(&turn), ("pill-router:ag-1".to_owned(), "ya29.one".to_owned()));
    assert_eq!(router.leases().len(), 2);
}

// --- #44174: a lease lapsed on the node, and a node back to a restarted
// hub -------------------------------------------------------------------

/// The node's own Cloud Code proxy refusing a lease that lapsed there before
/// the hub's renewal came, as agy streams it: a newer node's `410`.
const LAPSED_GONE: &str = concat!(
    "Antigravity ended the turn on a provider error: HTTP 410 UNAVAILABLE \u{2014} \u{26a0} request failed (code 502): Antigravity leased token expired before renewal.\n",
    "Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased token expired before renewal., Status: UNAVAILABLE",
);

/// The same, as an older node says it: `(HTTP 401)`.
const LAPSED_LEGACY: &str = concat!(
    "Antigravity ended the turn on a provider error: HTTP 401 UNAUTHENTICATED \u{2014} \u{26a0} request failed (code 502): Antigravity leased token expired before renewal (HTTP 401).\n",
    "Error 401, Message: \u{26a0} request failed (code 502): Antigravity leased token expired before renewal (HTTP 401)., Status: UNAUTHENTICATED",
);

/// #44174 Review 1 P2-4 (a): a turn failed on the node's proxy refusing its
/// lease as lapsed, in either wording (`410`, or an older node's `(HTTP
/// 401)`), runs again by itself on a lease asked afresh (never handed the
/// lapsed one again, though it was confirmed a moment ago), with no account
/// reported to the broker, set aside or left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_failed_on_a_lease_lapsed_on_its_node_runs_again_on_a_fresh_lease_unreported() {
    lapsed_on_its_node_runs_again("lease-lapsed-node", false).await;
}

/// #44174 Review 2 Minor 1: the same, from a node that says the grant each
/// turn ran on: the failed end names the lapsed token by its digest, which
/// is the one the node holds, so the lease is dropped all the same
/// (`Grants::invalidate_expired_lease`, a grant said and matching), never
/// kept as though a newer token had come since the turn began.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_failed_on_a_lease_lapsed_on_its_node_saying_its_grant_runs_again_on_a_fresh_lease_unreported() {
    lapsed_on_its_node_runs_again("lease-lapsed-node-grant", true).await;
}

/// A turn failed on a lease lapsed on its node, in either wording, runs
/// again on a fresh lease, unreported; `says_grant`: its end says the grant
/// it ran on (a node that says its grants), else none.
async fn lapsed_on_its_node_runs_again(name: &str, says_grant: bool) {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup(name, &router, &[]).await;
    let thread = client.created("thread.create", json!({ "title": "Lapsed", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    let mut seq = 1;
    let mut held = "ya29.one".to_owned();
    // The grant an end says it ran on: the token's digest, on every end of a
    // node that says its grants.
    let said = |token: &str| says_grant.then(|| TurnGrant { account: "pill-router:ag-1".into(), token_digest: TurnGrant::token_digest_of(token), auth_rejected: false });
    for (error, fresh) in [(LAPSED_GONE, "ya29.one-b"), (LAPSED_LEGACY, "ya29.one-c")] {
        client.done("thread.send", json!({ "thread": thread, "text": format!("Work on it ({fresh})") }));
        let turn = a_turn(&mut node, QUICK).await;
        assert_eq!(token_of(&turn), ("pill-router:ag-1".to_owned(), held.clone()), "the node's lease, as it is");
        let asked = router.leases().len();
        // The broker leases the same account a fresh token once asked.
        router.answer(vec![leased("ag-1", fresh)]);
        run(&mut node, &tid, &turn, seq, TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: said(&held), prompt_persisted: false, turn_id: None }).await;
        seq += 2;
        let again = a_turn(&mut node, QUICK).await;
        assert_eq!(again.thread, tid, "{error}");
        assert_eq!(token_of(&again), ("pill-router:ag-1".to_owned(), fresh.to_owned()), "leased afresh, never handed the lapsed one: {error}");
        let leases = router.leases();
        assert_eq!(leases.len(), asked + 1, "asked once for the run again: {error}: {leases:?}");
        assert_eq!(leases.last().map(left_out), Some(Vec::<String>::new()), "no account left out: {error}");
        assert!(router.feedback().is_empty(), "never reported: {error}: {:?}", router.feedback());
        run(&mut node, &tid, &again, seq, TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: said(fresh), prompt_persisted: false, turn_id: None }).await;
        seq += 2;
        let row = wait("the run again's end", QUICK, || {
            let (row, _) = client.thread(&thread);
            (row["state"] != "running").then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], "completed", "{error}: {row}");
        held = fresh.to_owned();
    }
    assert!(router.feedback().is_empty(), "{:?}", router.feedback());
}

/// #44174 Review 1 P2-4 (b): the hub restarts (what it has out is held in
/// memory only) while an Antigravity turn is open on a node. The node back,
/// saying the turn is live, is pushed a lease leased for it at once, at a
/// version newer than the one it held, before any turn, with the router
/// asked exactly once; the open turn is never handed again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_to_a_restarted_hub_with_an_open_turn_is_pushed_a_fresh_lease_at_once() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let away = [("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", "600000")];
    let Setup { _scratch, mut hub, mut client, mut node, paired: (node_id, key) } = setup("lease-rehydrate", &router, &away).await;
    let thread = client.created("thread.create", json!({ "title": "Long work", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Take a while" }));
    let first = a_turn(&mut node, QUICK).await;
    let Some(TurnAuth::Account { grant: Some(before) }) = &first.auth else { panic!("a leased grant: {:?}", first.auth) };
    let before = before.version;
    // Open, and still running as the hub goes.
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Working on it"))).await;
    node.until("the turn's words, acknowledged", |frame| acked(frame, &tid, 2)).await;
    assert_eq!(router.leases().len(), 1);
    drop(client);
    drop(node);
    hub.stop();
    router.answer(vec![leased("ag-1", "ya29.two")]);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    let grant = node
        .until("a lease pushed", |frame| match frame {
            HubFrame::Grant(grant) if !grant.revoked => Some(grant.clone()),
            HubFrame::StartTurn(turn) => panic!("a turn before the lease: {}", turn.id),
            _ => None,
        })
        .await;
    assert_eq!(grant.account, "pill-router:ag-1");
    assert!(grant.version > before, "newer than the one it held: {} <= {before}", grant.version);
    let file = grant.files.iter().find(|f| f.path.ends_with("acp_token.json")).expect("acp_token.json");
    let GrantWrite::Whole { body } = &file.write else { panic!("the whole file") };
    assert_eq!(serde_json::from_str::<Value>(body).unwrap()["token"], "ya29.two");
    // Asked once, and nothing more: no turn handed again, no second lease.
    no_turn(&mut node, Duration::from_secs(2)).await;
    assert_eq!(router.leases().len(), 2, "asked exactly once after the restart: {:?}", router.leases());
    assert!(router.feedback().is_empty());
    // The open turn's own end ends it.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let row = wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(router.leases().len(), 2);
}

/// A node's word that `thread`'s harness holds work in the background with
/// no turn running.
fn held_work(thread: &ThreadId, at: i64) -> NodeFrame {
    NodeFrame::State(pill_proto::wire::StateFrame { thread: thread.clone(), state: pill_proto::wire::LiveState::Warm, at, last_seq: 0, holds_work: true, holds_background: true })
}

/// #44174 Review 1 P2-1: a node back to a restarted hub, its Antigravity
/// thread run lately, is leased for once; the broker at its limit (429,
/// saying how long to wait) or unavailable (503) is not asked again as the
/// node says, again and again, that its harness holds work: each failure
/// sets a wait before the next ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_that_cannot_lease_a_node_back_is_asked_once_however_often_it_says_its_work() {
    for (name, refusal) in [
        ("lease-held-work-429", (429, json!({ "__retry_after": 600, "error": { "type": "rate_limit_error", "message": "slow down" } }))),
        ("lease-held-work-503", (503, json!({ "error": { "type": "no_eligible_account", "message": "none now" } }))),
    ] {
        let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
        let away = [("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", "600000")];
        let Setup { _scratch, mut hub, mut client, mut node, paired: (node_id, key) } = setup(name, &router, &away).await;
        let thread = client.created("thread.create", json!({ "title": "Background work", "harness": "antigravity" }));
        let tid = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Start it" }));
        let turn = a_turn(&mut node, QUICK).await;
        run(&mut node, &tid, &turn, 1, ended(TurnOutcome::Completed)).await;
        assert_eq!(router.leases().len(), 1, "{name}");
        drop(client);
        drop(node);
        hub.stop();
        router.answer(vec![refusal]);
        hub.start_again();
        let _client = hub.client();
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        // Its welcome leases for it once, and is refused.
        wait("the lease asked as it came back", QUICK, || (router.leases().len() == 2).then_some(()));
        for at in 1..6 {
            node.send(&held_work(&tid, at)).await;
        }
        no_turn(&mut node, Duration::from_secs(2)).await;
        assert_eq!(router.leases().len(), 2, "{name}: asked once until its wait is over: {:?}", router.leases());
    }
}

/// #44174 Review 1 m4 (b): a thread known to run another harness never has
/// an Antigravity lease leased for it as its node says it holds work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_held_by_another_harness_never_leases_antigravity() {
    let router = Router::start(vec![leased("ag-1", "ya29.one")]).await;
    let Setup { _scratch, hub: _hub, mut client, mut node, .. } = setup("lease-held-work-other-harness", &router, &[]).await;
    let thread = client.created("thread.create", json!({ "title": "Elsewhere", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Start it" }));
    let turn = a_turn(&mut node, QUICK).await;
    run(&mut node, &tid, &turn, 1, ended(TurnOutcome::Completed)).await;
    for at in 1..4 {
        node.send(&held_work(&tid, at)).await;
    }
    no_turn(&mut node, Duration::from_secs(2)).await;
    assert!(router.leases().is_empty(), "{:?}", router.leases());
}
