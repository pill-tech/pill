//! B75: the queue never runs its rows one after another into an agent that
//! keeps failing, and its owner can clear the rows only it knows are stale.
//!
//! - A turn the queue began of itself that ends in an error pauses the queue:
//!   the next row waits for an explicit send (as after a Stop), rather than
//!   going straight in 20 ms later and failing again.
//! - A turn someone sent that fails still releases the queue once: a queued
//!   follow-up is not stranded by its turn's failure. So does a send parked
//!   for the end of the queue's failing turn, and a queue turn that fails
//!   with nothing behind it leaves no mark on a later turn someone sends.
//! - The pause holds however a drain falls against the failing turn's end:
//!   each drain step reads the session once, so it never sees the turn still
//!   running and then, a moment later, no longer in flight.
//! - `drop_queued_where` takes out exactly the rows picked, under the drain
//!   lock, and none of them reaches the agent afterwards; the rest go as ever.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;

use zeron_doc::SessionCommandPayload;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode};

const CHAT: &str = "chat-queue-after-error";

/// A turn-boundary agent whose every turn runs until the test ends it, with
/// the status the test says: one status sent ends exactly one turn.
struct EndingHarness {
    ends: Arc<tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<DoneStatus>>>,
    ended: Arc<AtomicUsize>,
    prompts: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Harness for EndingHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Ending"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.prompts.lock().unwrap().push(request.prompt.clone());
        let (ends, ended) = (self.ends.clone(), self.ended.clone());
        let started = futures::stream::iter(vec![Ok(AgentEvent::SessionStarted {
            harness: HarnessId::Mock,
            model: "mock-1".into(),
            tools: vec![],
            cwd: request.cwd.clone(),
            session_id: "sess-after-error".into(),
            assistant_message_id: format!("a-{}", request.prompt),
        })]);
        let done = futures::stream::once(async move {
            let status = ends.lock().await.recv().await.unwrap_or(DoneStatus::Completed);
            ended.fetch_add(1, Ordering::SeqCst);
            let error = (status == DoneStatus::Errored).then(|| "the provider failed".to_owned());
            Ok(AgentEvent::Done { status, result: None, error, session_id: Some("sess-after-error".into()) })
        });
        Ok(started.chain(done).boxed())
    }
}

struct Fixture {
    core: EngineCore,
    ends: tokio::sync::mpsc::UnboundedSender<DoneStatus>,
    ended: Arc<AtomicUsize>,
    prompts: Arc<Mutex<Vec<String>>>,
}

impl Fixture {
    async fn new() -> Self {
        let path = tempfile::tempdir().unwrap().keep();
        let (ends, statuses) = tokio::sync::mpsc::unbounded_channel();
        let ended = Arc::new(AtomicUsize::new(0));
        let prompts = Arc::new(Mutex::new(Vec::new()));
        let registry = HarnessRegistry::new();
        registry.register(Arc::new(EndingHarness {
            ends: Arc::new(tokio::sync::Mutex::new(statuses)),
            ended: ended.clone(),
            prompts: prompts.clone(),
        }));
        let core = EngineCore::assemble(&path.join("data"), Arc::new(registry), HarnessId::Mock, None)
            .expect("engine core assembles");
        core.sessions.set_no_ipc_port();
        let client = zeron_rpc::memory_client(core.rpc_service());
        client
            .call(
                zeron_rpc::methods::MUTATE,
                serde_json::json!({ "op": "createChat", "chatId": CHAT, "deviceId": core.device_id }),
            )
            .await
            .expect("createChat");
        core.workspace.rename_chat(CHAT, "Pre-titled").expect("rename chat");
        Fixture { core, ends, ended, prompts }
    }

    fn prompted(&self, text: &str) -> bool {
        self.prompts.lock().unwrap().iter().any(|p| p == text)
    }

    fn queue(&self) -> Vec<String> {
        self.core
            .doc_host
            .open(CHAT)
            .ok()
            .and_then(|h| h.doc().read_queue().ok())
            .unwrap_or_default()
            .into_iter()
            .map(|row| row.text)
            .collect()
    }

    /// End the turn running now with `status` (one turn, never the next),
    /// and wait until the agent has said so.
    async fn end(&self, status: DoneStatus) {
        let before = self.ended.load(Ordering::SeqCst);
        let _ = self.ends.send(status);
        wait_for(|| self.ended.load(Ordering::SeqCst) > before, "the turn to end").await;
    }

    /// Send a turn explicitly, as a client's Run does (not the queue's own).
    fn run(&self, template: &RunRequest, message_id: &str, prompt: &str) {
        let mut request = template.clone();
        request.prompt = prompt.into();
        self.core
            .doc_host
            .queue_command(CHAT, SessionCommandPayload::Run { message_id: message_id.into(), request })
            .expect("queue run command");
    }

    async fn shutdown(self) {
        self.core.shutdown().await;
    }
}

async fn wait_for<F: FnMut() -> bool>(mut predicate: F, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

/// How long nothing has to happen for "it did not run" to be believed: far
/// beyond the 21–111 ms the stale rows went out in.
const QUIET: Duration = Duration::from_millis(600);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_the_queue_began_that_errors_pauses_the_queue() {
    let f = Fixture::new().await;
    // The queue begins this turn itself (the agent was idle).
    f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
    wait_for(|| f.prompted("opening"), "the queue's own turn").await;
    let template = f.core.sessions.last_request(CHAT).expect("a request");
    f.core.doc_host.queue_message(CHAT, "stale one", Vec::new()).expect("queue");
    f.core.doc_host.queue_message(CHAT, "stale two", Vec::new()).expect("queue");

    f.end(DoneStatus::Errored).await;
    tokio::time::sleep(QUIET).await;
    assert!(!f.prompted("stale one"), "no row goes straight into an agent whose queued turn just failed");
    assert_eq!(f.queue(), ["stale one", "stale two"], "the rows stay, waiting");
    assert!(!f.core.sessions.turn_in_flight(CHAT), "no turn began of itself");

    // An explicit send is what lets the queue go again, as after a Stop.
    f.run(&template, "m-asked", "asked for");
    wait_for(|| f.prompted("asked for"), "the explicit turn").await;
    f.end(DoneStatus::Completed).await;
    wait_for(|| f.prompted("stale one"), "the queue to go again after an explicit send").await;
    assert_eq!(f.queue(), ["stale two"]);
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_turn_someone_sent_still_releases_its_follow_up_once() {
    let f = Fixture::new().await;
    f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
    wait_for(|| f.prompted("opening"), "the first turn").await;
    let template = f.core.sessions.last_request(CHAT).expect("a request");
    f.end(DoneStatus::Completed).await;

    // A turn sent explicitly, with two follow-ups queued behind it.
    f.run(&template, "m-sent", "sent");
    wait_for(|| f.prompted("sent"), "the sent turn").await;
    f.core.doc_host.queue_message(CHAT, "follow-up", Vec::new()).expect("queue");
    let last = f.core.doc_host.queue_message(CHAT, "after that", Vec::new()).expect("queue");

    // The sent turn fails: its follow-up still goes, as before.
    f.end(DoneStatus::Errored).await;
    wait_for(|| f.prompted("follow-up"), "the follow-up after the sent turn failed").await;
    // That turn was the queue's own: its failure holds the rest.
    f.end(DoneStatus::Errored).await;
    tokio::time::sleep(QUIET).await;
    assert!(!f.prompted("after that"), "a second failure in a row stops the queue");
    assert_eq!(f.queue(), ["after that"]);

    // Send now still sends it.
    assert!(f.core.doc_host.send_queued_now(CHAT, &last).await.expect("send now"));
    wait_for(|| f.prompted("after that"), "send now to deliver the held row").await;
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completed_queue_turns_flush_the_queue_as_ever() {
    let f = Fixture::new().await;
    f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
    wait_for(|| f.prompted("opening"), "the first turn").await;
    f.core.doc_host.queue_message(CHAT, "second", Vec::new()).expect("queue");
    f.core.doc_host.queue_message(CHAT, "third", Vec::new()).expect("queue");
    f.end(DoneStatus::Completed).await;
    wait_for(|| f.prompted("second"), "the second row").await;
    f.end(DoneStatus::Completed).await;
    wait_for(|| f.prompted("third"), "the third row").await;
    assert!(f.queue().is_empty());
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rows_dropped_by_their_owner_never_reach_the_agent_and_the_rest_go() {
    let f = Fixture::new().await;
    f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
    wait_for(|| f.prompted("opening"), "the first turn").await;
    // A steer held for the turn end (as a node before B67 gave the hub's
    // reminder), and the member's own follow-up.
    f.core
        .doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Steer {
                prompt: "Hourly check-in: stale".into(),
                prompt_prefix: None,
                message_id: Some("m-hub".into()),
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive: false,
                attachments: Vec::new(),
            },
        )
        .expect("queue steer");
    f.core.doc_host.queue_message(CHAT, "keep me", Vec::new()).expect("queue");
    wait_for(|| f.queue() == ["Hourly check-in: stale", "keep me"], "both rows queued, the steer first").await;

    let taken = f.core.doc_host.drop_queued_where(CHAT, |row| row.id == "m-hub").await.expect("drop");
    assert_eq!(taken.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["m-hub"]);
    assert_eq!(f.queue(), ["keep me"]);
    let again = f.core.doc_host.drop_queued_where(CHAT, |row| row.id == "m-hub").await.expect("drop again");
    assert!(again.is_empty(), "taking it twice takes nothing");

    // The member's row goes at the turn end; the dropped one never does.
    f.end(DoneStatus::Completed).await;
    wait_for(|| f.prompted("keep me"), "the member's row").await;
    f.end(DoneStatus::Completed).await;
    tokio::time::sleep(QUIET).await;
    assert!(!f.prompted("Hourly check-in: stale"), "a dropped row never reaches the agent");
    assert!(f.queue().is_empty());
    f.shutdown().await;
}

/// Review 1, P2-2: a send someone made while the queue's own turn ran is
/// parked for that turn's end. The turn failing never holds it back: it is
/// an explicit send, the very gesture that lets the queue go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_parked_behind_a_failing_queue_turn_still_goes() {
    let f = Fixture::new().await;
    f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
    wait_for(|| f.prompted("opening"), "the queue's own turn").await;
    let template = f.core.sessions.last_request(CHAT).expect("a request");

    // Sent while the queue's turn runs: a turn-boundary agent parks it.
    f.run(&template, "m-parked", "parked send");
    wait_for(|| f.queue() == ["parked send"], "the send to be parked for the turn's end").await;
    assert!(!f.prompted("parked send"));

    f.end(DoneStatus::Errored).await;
    wait_for(|| f.prompted("parked send"), "the parked send to go after the queue's turn failed").await;
    assert!(f.queue().is_empty());
    f.shutdown().await;
}

/// Review 1, P2-2: the end of a turn the queue began is read even with
/// nothing queued behind it, so it is never taken later for the end of a
/// turn someone sent: that one, failing, still releases its follow-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queue_turn_that_fails_with_nothing_behind_it_leaves_no_mark() {
    let f = Fixture::new().await;
    f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
    wait_for(|| f.prompted("opening"), "the queue's own turn").await;
    let template = f.core.sessions.last_request(CHAT).expect("a request");
    f.end(DoneStatus::Errored).await;
    tokio::time::sleep(QUIET).await;
    assert!(f.queue().is_empty());

    // A turn sent explicitly, a follow-up queued behind it, and it fails.
    f.run(&template, "m-sent", "sent");
    wait_for(|| f.prompted("sent"), "the sent turn").await;
    f.core.doc_host.queue_message(CHAT, "follow-up", Vec::new()).expect("queue");
    f.end(DoneStatus::Errored).await;
    wait_for(|| f.prompted("follow-up"), "the follow-up after the sent turn failed").await;
    f.shutdown().await;
}

/// How many times the race below is set up: one round rarely lands a drain
/// in the window, the base code failed within a handful.
const RACE_ROUNDS: usize = 25;

/// Drains run hard against the end of a failing queue turn (as the status
/// watcher's do at the run's end, from every notification it makes) never
/// send the next row. A drain that read the queue's turn as still running
/// (no outcome yet) and then, from a second reading, as no longer in flight
/// sent it into the agent that had just failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drains_racing_a_failing_queue_turns_end_never_send_the_next_row() {
    for round in 0..RACE_ROUNDS {
        let f = Fixture::new().await;
        f.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
        wait_for(|| f.prompted("opening"), "the queue's own turn").await;
        wait_for(|| f.core.sessions.turn_in_flight(CHAT), "the queue's turn to be in flight").await;
        f.core.doc_host.queue_message(CHAT, "stale", Vec::new()).expect("queue");

        let handle = f.core.doc_host.open(CHAT).expect("open chat");
        let stop = Arc::new(AtomicBool::new(false));
        let drains: Vec<_> = (0..3)
            .map(|_| {
                let (host, handle, stop) = (f.core.doc_host.clone(), handle.clone(), stop.clone());
                tokio::spawn(async move {
                    while !stop.load(Ordering::Acquire) {
                        host.drain_queue(&handle).await;
                        tokio::task::yield_now().await;
                    }
                })
            })
            .collect();

        f.end(DoneStatus::Errored).await;
        // Settled, or the row went (a new turn): the assertion below says which.
        wait_for(|| !f.core.sessions.turn_in_flight(CHAT) || f.prompted("stale"), "the failed turn to settle").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.store(true, Ordering::Release);
        for drain in drains {
            drain.await.expect("drain task");
        }
        drop(handle);

        assert!(!f.prompted("stale"), "round {round}: a drain sent the next row into the agent that just failed");
        assert_eq!(f.queue(), ["stale"], "round {round}: the row stays, waiting");
        f.shutdown().await;
    }
}
