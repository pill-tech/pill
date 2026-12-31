//! HC-R2: a thread is taken up again by itself, silently, after its harness
//! crashed under it (C4) or its hub, node or host restarted in the middle
//! of a turn (C6), with a stand-in node:
//!
//! - C4: a harness killed mid-turn (`SIGKILL`, an out-of-memory kill) is
//!   picked up again on a new turn (its run epoch moves on), told the
//!   recovery prompt word for word as the hub's own system message, with
//!   no ask and no notice; and it runs to its end;
//! - the crash-loop guard: progress resets the count, so a turn that gets
//!   somewhere between crashes goes on past the cap, while crashes in a row
//!   with none stop being picked up after `PILL_HUB_MAX_CRASH_RESUMES`;
//! - C6: a node that comes back without its turns (a full hub and node
//!   restart among them) picks them up in Ranked Outcomes order, spread
//!   apart; a host away past `node_away_ms` picks its turn up once back,
//!   with no "interrupted" notice; and a hub restarted between a cut and
//!   its carry-on picks the turn up rather than ending it;
//! - a turn a member stopped is never picked up again, whether its harness
//!   crashed after the stop or the hub and node restarted;
//! - HC-R2 FU: a pickup parked in its queue while its node is away, let out
//!   again (another node back, a message, a restart) or let in from a wait
//!   for room, parks again with no notice (R1), and is let go past its time
//!   across a restart (R2); a member's words a stop kept stay theirs and
//!   wait for them (M1, M2); a crashed turn waiting for room behind another
//!   is picked up after a restart (M4);
//! - Review 2 residuals: kept words cancelled with another message moved
//!   ahead of them let the queue run (A); words kept on archive are queued
//!   once it is brought back (B); words folded into a carry-on waiting for
//!   room stay theirs when stopped after a restart (C), and are told as
//!   theirs alone when run (Review 1 P2-1);
//! - #25070: the routing changing after such a stop leaves the hub
//!   standing and the running thread untouched.
//!
//! Run with `cargo test -p pill-hub --test restarts crash_and_restart_recovery::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::{ActionState, EntryBody, MessageFrom};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const WITHIN: Duration = Duration::from_secs(20);

/// The prompt a thread is picked up with, word for word.
const PICKUP: &str = "Continue where you left off. If you were editing local files or drafts, check what is already saved before continuing. If you were in the middle of an outside or irreversible action, double-check whether it already completed before repeating it.";

/// No restart or reconnect here counts as the node away unless a test says
/// so, the hub's own watches (a turn its node shows nothing of, a turn with
/// no node) are left short and on, and a crashed harness is picked up again
/// a moment after.
const ENV: [(&str, &str); 5] = [
    ("PILL_HUB_NODE_AWAY_MS", "5000"),
    ("PILL_HUB_NO_NODE_MS", "4000"),
    ("PILL_HUB_GHOST_TURN_MS", "4000"),
    ("PILL_HUB_CRASH_RESUME_MS", "50"),
    ("PILL_HUB_RECOVERY_STAGGER_MS", "0"),
];

const SIGKILLED: &str = "Claude exited unexpectedly (killed by signal 9)";
const OUT_OF_MEMORY: &str = "Codex exited unexpectedly (exit code 137): out of memory";

fn crashed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

fn cut() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Run interrupted by engine restart".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None }
}

fn entry(thread: &ThreadId, seq: u64, block: u64, body: EntryBody) -> pill_proto::wire::EntryFrame {
    pill_proto::wire::EntryFrame { thread: thread.clone(), seq, at: now_ms(), block, open: false, entry: Some(body), detail: None, turn: None, ask: None, retract: false }
}

fn action(state: ActionState) -> EntryBody {
    serde_json::from_value(json!({ "kind": "action", "label": "cat build.log", "state": state })).unwrap()
}

/// The node shows a turn from `seq` in which its harness thinks, runs a
/// call that its crash closes as failed (no progress), or, `done`, runs a
/// read that completes (progress), then crashes. The next free piece.
async fn crashes_after(node: &mut StandIn, thread: &ThreadId, seq: u64, done: bool) -> u64 {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(entry(thread, seq + 1, seq + 1, EntryBody::Thinking { text: "Read the log again".into() }))).await;
    node.send(&NodeFrame::Entry(entry(thread, seq + 2, seq + 2, action(ActionState::Running)))).await;
    let closed = if done { ActionState::Done } else { ActionState::Failed };
    node.send(&NodeFrame::Entry(entry(thread, seq + 3, seq + 2, action(closed)))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 4, crashed(SIGKILLED)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 4)).await;
    seq + 5
}

fn notices(client: &mut Client) -> String {
    client.get("rows", json!({ "kind": "notice" })).to_string()
}

fn env_with(more: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut env: Vec<(&str, &str)> = ENV.iter().filter(|(name, _)| !more.iter().any(|(set, _)| set == name)).copied().collect();
    env.extend_from_slice(more);
    env
}

/// A stand-in node of this build: it reads system messages
/// (`system_message`) and durable steers, and names its live turns when
/// `live` is given.
async fn node_of(hub: &HubProcess, node: &str, key: &str, live: Option<&[ThreadId]>) -> StandIn {
    match StandIn::hello_full(&hub.address(), node, key, live, false, &["durable_steer", "system_message"]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

async fn turn_for(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    node.until("a turn", |frame| match frame {
        HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
        _ => None,
    })
    .await
}

/// The turn the hub hands to pick `thread` up again: told the recovery
/// prompt, as the hub's own. Any other turn frame (one sent again as the
/// node came back) is passed over.
async fn pickup_for(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    let turn = node
        .until("the pickup", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread && turn.message.text.contains(PICKUP) => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(matches!(turn.message.from, MessageFrom::System { .. }), "the hub's own system message, never a member's: {:?}", turn.message.from);
    turn
}

/// The node shows a turn from `seq`: begun, with words of its harness's
/// own when `writes`, then ended with `end`. The next free piece.
async fn shown(node: &mut StandIn, thread: &ThreadId, seq: u64, writes: bool, end: TurnMark) -> u64 {
    let mut at = seq;
    node.send(&NodeFrame::Entry(mark_piece(thread, at, started()))).await;
    at += 1;
    if writes {
        node.send(&NodeFrame::Entry(text_piece(thread, at, at, false, "Working on it"))).await;
        at += 1;
    }
    node.send(&NodeFrame::Entry(mark_piece(thread, at, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, at)).await;
    at + 1
}

/// The node shows a turn begun at `seq` with words of its own, still open.
async fn running_on(node: &mut StandIn, thread: &ThreadId, seq: u64) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, seq + 1, false, "Working on it"))).await;
    node.until("the pieces, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

/// The turn the record runs now, once it is another than `after`.
fn running_turn(client: &mut Client, thread: &str, after: Option<&Value>) -> Value {
    let row = wait("the turn, running", WITHIN, || {
        let (row, _) = client.thread(thread);
        (row["state"] == "running" && row["turn"].is_string() && after != Some(&row["turn"])).then_some(row)
    });
    row["turn"].clone()
}

fn not_running(client: &mut Client, thread: &str) -> Value {
    wait("the turn's end", WITHIN, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

/// A new thread on `a-harness`, sent `text`, its turn handed to `node` and
/// taken: its id, its record id and its turn.
async fn started_thread(client: &mut Client, node: &mut StandIn, fields: Value, text: &str) -> (String, ThreadId, Value) {
    let mut create = json!({ "title": text, "harness": "a-harness" });
    if let (Some(create), Some(more)) = (create.as_object_mut(), fields.as_object()) {
        create.extend(more.clone());
    }
    let thread = client.created("thread.create", create);
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": text }));
    let first = turn_for(node, &tid).await;
    node.applied(&first.id).await;
    let turn = running_turn(client, &thread, None);
    (thread, tid, turn)
}

/// Nobody was asked anything, and nobody was told the turn was
/// interrupted or to send their message again.
fn asked_and_told_nothing(client: &mut Client, thread: &str) {
    let asks = client.asks_of(thread);
    assert!(asks.is_empty(), "no Inbox ask to resume: {asks:?}");
    let notices = client.get("rows", json!({ "kind": "notice" }));
    let rows: Vec<Value> = notices.as_array().cloned().unwrap_or_default();
    let noisy: Vec<&Value> = rows
        .iter()
        .filter(|row| row["row"]["thread"] == thread)
        .filter(|row| {
            let text = row["row"]["text"].as_str().unwrap_or_default();
            text.contains("interrupted") || text.contains("Send your message again") || text.contains("stopped picking up") || text.contains("could not start")
        })
        .collect();
    assert!(noisy.is_empty(), "no pause notice: {noisy:?}");
}

/// No turn of `thread` is handed to `node` for `quiet`.
async fn no_turn_for(node: &mut StandIn, thread: &ThreadId, quiet: Duration) {
    let until = Instant::now() + quiet;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if &turn.thread == thread => panic!("a stopped turn was picked up again: {:?}", turn.message.text),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// C4: a harness killed mid-turn (`SIGKILL`) is picked up again on a new
/// turn, told the recovery prompt as the hub's own system message, with no
/// ask and no notice, and runs to its end; an out-of-memory kill is too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_killed_mid_turn_is_picked_up_silently_on_a_new_turn() {
    let scratch = Scratch::new("recovery-c4");
    let hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;

    let mut seq = shown(&mut node, &tid, 1, true, crashed(SIGKILLED)).await;
    let pickup = pickup_for(&mut node, &tid).await;
    assert_eq!(pickup.message.text, PICKUP, "the recovery prompt, word for word");
    node.applied(&pickup.id).await;
    let second = running_turn(&mut client, &thread, Some(&first));
    assert_ne!(second, first, "its run epoch moved on: a new turn");

    // An out-of-memory kill is picked up the same way.
    seq = shown(&mut node, &tid, seq, true, crashed(OUT_OF_MEMORY)).await;
    let again = pickup_for(&mut node, &tid).await;
    node.applied(&again.id).await;
    let third = running_turn(&mut client, &thread, Some(&second));

    shown(&mut node, &tid, seq, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &third), "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// The crash-loop guard: a turn that gets somewhere between crashes is
/// picked up again past the cap; crashes in a row with no progress are
/// picked up up to the cap, and the next fails with one short note.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn progress_resets_the_crash_count_and_crashes_with_none_stop_at_the_cap() {
    let scratch = Scratch::new("recovery-loop");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_MAX_CRASH_RESUMES", "2")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({}), "Build it").await;

    // Four crashes, each after words of its own: past the cap of two.
    let mut seq = 1;
    for _ in 0..4 {
        seq = shown(&mut node, &tid, seq, true, crashed(SIGKILLED)).await;
        let pickup = pickup_for(&mut node, &tid).await;
        node.applied(&pickup.id).await;
    }
    // Then crashes with nothing of its own: counted from the last crash
    // after progress (one), the next is the second and picked up again,
    // the one after it is past the cap.
    seq = shown(&mut node, &tid, seq, false, crashed(SIGKILLED)).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    shown(&mut node, &tid, seq, false, crashed(SIGKILLED)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "spent: it fails with why: {row}");
    let notices = client.get("rows", json!({ "kind": "notice" }));
    let said: Vec<&str> = notices.as_array().unwrap().iter().filter(|row| row["row"]["thread"] == thread.as_str()).filter_map(|row| row["row"]["text"].as_str()).collect();
    assert_eq!(said, ["\"Build it\" stopped picking up by itself after 2 crashes in a row with no progress. Send it a message to try again."], "one short note, which never says why: {notices}");
    assert!(client.asks_of(&thread).is_empty(), "no Inbox ask");
    node.close().await;
}

/// C6: the node comes back without its turns (it restarted): each is
/// picked up again, in Ranked Outcomes order (the thread under the
/// first-ranked outcome first, though it was started last), spread apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_without_its_turns_picks_them_up_in_ranked_order_spread_apart() {
    let scratch = Scratch::new("recovery-ranked");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "1500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let project = client.created("project.create", json!({ "name": "Ship" }));
    let first_ranked = client.created("outcome.create", json!({ "project": project, "title": "Ship the release" }));
    let second_ranked = client.created("outcome.create", json!({ "project": project, "title": "Tidy the docs" }));
    client.done("outcome.reorder", json!({ "project": project, "order": [first_ranked, second_ranked] }));
    // Started first, under the outcome ranked second.
    let (later, later_id, later_turn) = started_thread(&mut client, &mut node, json!({ "project": project, "outcomes": [second_ranked] }), "Tidy the docs").await;
    running_on(&mut node, &later_id, 1).await;
    let (sooner, sooner_id, sooner_turn) = started_thread(&mut client, &mut node, json!({ "project": project, "outcomes": [first_ranked] }), "Ship the release").await;
    running_on(&mut node, &sooner_id, 1).await;
    node.close().await;

    let back = Instant::now();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let mut picked = Vec::new();
    while picked.len() < 2 {
        let turn = node
            .until("a pickup", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.message.text.contains(PICKUP) && !picked.iter().any(|(id, _): &(ThreadId, Instant)| *id == turn.thread) => Some(turn.clone()),
                _ => None,
            })
            .await;
        picked.push((turn.thread.clone(), Instant::now()));
        node.applied(&turn.id).await;
    }
    assert_eq!(picked[0].0, sooner_id, "the thread under the first-ranked outcome first");
    assert_eq!(picked[1].0, later_id);
    // The second is handed a stagger after the node came back (its place
    // is set as the node is settled), the first at once.
    let second_after = picked[1].1.duration_since(back);
    assert!(second_after >= Duration::from_millis(1_400), "spread apart: the second {second_after:?} after the node was back");
    assert!(picked[0].1 < picked[1].1);
    running_turn(&mut client, &sooner, Some(&sooner_turn));
    running_turn(&mut client, &later, Some(&later_turn));
    asked_and_told_nothing(&mut client, &sooner);
    asked_and_told_nothing(&mut client, &later);
    node.close().await;
}

/// A node back without its turns has each one stopped on it at once
/// (`interrupt:{thread}:away:{started}`), as it is settled: never left
/// running there, unowned, until its pickup is handed (the second here a
/// long stagger after). A turn left so would have its MCP calls refused
/// as ended while it went on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_without_its_turns_has_each_stopped_there_at_once() {
    let scratch = Scratch::new("recovery-interrupt-at-once");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "120000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (_, first, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first, 1).await;
    let (_, second, _) = started_thread(&mut client, &mut node, json!({}), "Sort the files").await;
    running_on(&mut node, &second, 1).await;
    node.close().await;

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let wanted = [format!("interrupt:{first}:away:1"), format!("interrupt:{second}:away:1")];
    let mut stopped: Vec<ThreadId> = Vec::new();
    // Well short of the second's pickup: stopped as it is settled.
    let deadline = Instant::now() + WITHIN;
    while stopped.len() < 2 {
        let left = deadline.saturating_duration_since(Instant::now());
        let frame = node.next(left).await.unwrap_or_else(|why| panic!("waiting for each turn to be stopped on its node ({stopped:?} so far): {why}"));
        match &frame {
            HubFrame::CreateThread(create) => node.applied(&create.id).await,
            HubFrame::Settings(settings) => node.applied(&settings.id).await,
            HubFrame::Tools(tools) => node.applied(&tools.id).await,
            HubFrame::Interrupt(order) if wanted.contains(&order.id) => {
                if !stopped.contains(&order.thread) {
                    stopped.push(order.thread.clone());
                }
            }
            HubFrame::StartTurn(turn) => {
                assert!(stopped.contains(&turn.thread), "{} picked up before it was stopped on its node", turn.thread);
                node.applied(&turn.id).await;
            }
            _ => {}
        }
    }
    assert!(stopped.contains(&first) && stopped.contains(&second), "{stopped:?}");
    node.close().await;
}

/// C6: the hub and its node restart in the middle of a turn: the node,
/// back without it, has it picked up again, and it runs to its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_hub_and_node_restart_mid_turn_picks_the_turn_up() {
    let scratch = Scratch::new("recovery-restart");
    let mut hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    let second = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 3, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &second), "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// C6: a host away past `node_away_ms` (a reboot): its turn is ended to
/// free its room, nobody is told it was interrupted, and once the node is
/// back the turn is picked up again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_host_away_past_its_time_picks_its_turn_up_once_back() {
    let scratch = Scratch::new("recovery-away");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    node.close().await;
    let ended_away = not_running(&mut client, &thread);
    assert_eq!(ended_away["last_turn"]["turn"], first, "{ended_away}");
    asked_and_told_nothing(&mut client, &thread);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    let second = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 3, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &second), "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// C6: the hub restarts after it cut a turn its node came back without and
/// before it handed the carry-on (here, spread behind another thread's):
/// the carry-on lost with the restart, the turn is picked up again rather
/// than ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_restart_between_a_cut_and_its_carry_on_picks_the_turn_up() {
    let scratch = Scratch::new("recovery-mid-cut");
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "60000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (_, first_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let (thread, tid, cut_turn) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    running_on(&mut node, &tid, 1).await;
    node.close().await;

    // Back without either: the first is picked up at once, the second is
    // cut and waits its place a minute behind.
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &first_id).await;
    node.applied(&pickup.id).await;
    let waiting = running_turn(&mut client, &thread, Some(&cut_turn));
    tokio::time::sleep(Duration::from_millis(500)).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();

    let mut node = node_of(&hub, &node_id, &key, None).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    let (row, _) = client.thread(&thread);
    assert_eq!((&row["state"], &row["turn"]), (&json!("running"), &waiting), "the cut turn's own, never ended: {row}");
    shown(&mut node, &tid, 3, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// A turn a member stopped is never picked up again: not when its harness
/// crashes after the stop, and not when the hub and node restart after the
/// stop was taken (its order done, so only the stop kept on disk says so).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_stopped_is_never_picked_up_after_a_crash_or_a_restart() {
    let scratch = Scratch::new("recovery-stopped");
    let mut hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;

    // Stopped, then its harness crashes before it says it stopped.
    let (crashing, crashing_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &crashing_id, 1).await;
    client.done("thread.interrupt", json!({ "thread": crashing }));
    let order = node
        .until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == crashing_id => Some(order.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&order).await;
    node.send(&NodeFrame::Entry(mark_piece(&crashing_id, 3, crashed(SIGKILLED)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &crashing_id, 3)).await;
    let row = not_running(&mut client, &crashing);
    assert_ne!(row["last_turn"]["how"], "completed", "{row}");
    no_turn_for(&mut node, &crashing_id, Duration::from_secs(2)).await;

    // Stopped, the stop taken by its node, then the hub and node restart
    // before the node ever says the turn ended.
    let (restarted, restarted_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    running_on(&mut node, &restarted_id, 1).await;
    client.done("thread.interrupt", json!({ "thread": restarted }));
    let order = node
        .until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == restarted_id => Some(order.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&order).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &restarted_id, Duration::from_secs(3)).await;
    let row = not_running(&mut client, &restarted);
    assert_eq!(row["last_turn"]["how"], "interrupted", "it ends stopped, never picked up: {row}");
    node.close().await;
}

/// P1-1: a hub that stops with its node (a drain: SIGTERM, an update)
/// takes the node's cut of a running turn in and stops before it can hand
/// the carry-on. Once back, the carry-on, kept on disk, is handed: the
/// recovery prompt, and never a "send your message again" notice, though
/// the hub's own watches are short and on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_taken_in_as_the_hub_stops_is_picked_up_once_it_is_back() {
    let scratch = Scratch::new("recovery-drain-cut");
    let mut hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    // The node stops under the hub: it says the turn was cut, and goes.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut()))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    assert_eq!(pickup.message.text, PICKUP, "the recovery prompt, word for word");
    node.applied(&pickup.id).await;
    let second = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &second), "{row}");
    assert!(!notices(&mut client).contains("stale-running:"), "no stale-running notice");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// P1-2 (a): a member stops a thread while it waits its place behind
/// another one a node that came back picks up: it is never picked up, and
/// nothing of the hub's is left in its queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_during_the_stagger_is_never_undone() {
    let scratch = Scratch::new("recovery-stop-stagger");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "3000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (_, first_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let (second, second_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    running_on(&mut node, &second_id, 1).await;
    node.close().await;

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &first_id).await;
    node.applied(&pickup.id).await;
    client.done("thread.interrupt", json!({ "thread": second }));
    no_turn_for(&mut node, &second_id, Duration::from_secs(5)).await;
    let row = not_running(&mut client, &second);
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing of the hub's left queued: {row}");
    node.close().await;
}

/// P1-2 (a), a thread that ran a turn to its end before: the stagger's
/// cut leaves no end of its own, so the last end its node shows is that
/// earlier turn's, told already under its own id. The stop ends the
/// waiting turn at once, as stopped while it waited (never refused as an
/// id reused, the turn left running with its wait gone for the ghost watch
/// to end later), and it is never picked up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_during_the_stagger_after_a_turn_ran_to_its_end_is_never_undone() {
    let scratch = Scratch::new("recovery-stop-stagger-ended");
    // The ghost watch, past the stop's own wait here: a turn the stop
    // failed to end is not ended by it before the end is read below.
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "3000"), ("PILL_HUB_GHOST_TURN_MS", "60000"), ("PILL_HUB_NO_NODE_MS", "60000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (_, first_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    // The second runs a turn to its end first (its node's end, at piece 3,
    // told), then a second one it is running when its node goes.
    let (second, second_id, done) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    let next = shown(&mut node, &second_id, 1, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &second);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &done), "{row}");
    client.done("thread.send", json!({ "thread": second, "text": "Now count the links" }));
    let again = turn_for(&mut node, &second_id).await;
    node.applied(&again.id).await;
    running_turn(&mut client, &second, Some(&done));
    running_on(&mut node, &second_id, next).await;
    node.close().await;

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &first_id).await;
    node.applied(&pickup.id).await;
    client.done("thread.interrupt", json!({ "thread": second }));
    let row = wait("the stopped turn's end", Duration::from_secs(10), || {
        let (row, _) = client.thread(&second);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert_ne!(row["last_turn"]["turn"], done, "the waiting turn's end, never the one before: {row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("stopped while it waited")), "ended by the stop: {row}");
    no_turn_for(&mut node, &second_id, Duration::from_secs(5)).await;
    let (row, _) = client.thread(&second);
    assert_ne!(row["state"], "running", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing of the hub's left queued: {row}");
    node.close().await;
}

/// P1-2 (b): a member stops a thread whose turn, ended while its node was
/// away, was queued again once it was back and waits for room: the hub's
/// prompt leaves its queue, and it never runs when room comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_pickup_waits_for_room_is_never_undone() {
    let scratch = Scratch::new("recovery-stop-room");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50")]));
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (first, first_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let second_id = thread_id(&second);
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));
    // Away past its time: the first turn ends (kept to pick up), its room
    // goes to the second, which waits for the node.
    node.close().await;
    not_running(&mut client, &first);
    wait("the second, admitted", WITHIN, || (client.thread(&second).0["state"] == "running").then_some(()));

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let turn = turn_for(&mut node, &second_id).await;
    node.applied(&turn.id).await;
    wait("the first, queued for room", WITHIN, || (client.thread(&first).0["state"] == "queued").then_some(()));
    client.done("thread.interrupt", json!({ "thread": first }));
    wait("the first, no longer queued", WITHIN, || (client.thread(&first).0["state"] != "queued").then_some(()));
    shown(&mut node, &second_id, 1, true, ended(TurnOutcome::Completed)).await;
    no_turn_for(&mut node, &first_id, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&first);
    assert_ne!(row["state"], "running", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "the hub's prompt left the queue: {row}");
    node.close().await;
}

/// P1-3 (a): a crash after the agent only thinks and runs the call it
/// crashes in (closed as failed) is no progress: picked up three times in
/// a row, then it fails with one note.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crash_after_thinking_and_the_call_it_crashed_in_stops_at_the_cap() {
    let scratch = Scratch::new("recovery-no-progress");
    let hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({}), "Read the log").await;
    let mut seq = 1;
    for _ in 0..3 {
        seq = crashes_after(&mut node, &tid, seq, false).await;
        let pickup = pickup_for(&mut node, &tid).await;
        node.applied(&pickup.id).await;
    }
    crashes_after(&mut node, &tid, seq, false).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(notices(&mut client).contains("after 3 crashes in a row with no progress"), "one short note");
    node.close().await;
}

/// P1-3 (b): a crash after a read that completes each time gets
/// somewhere each time, yet the chain's hard cap stops it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crash_after_a_completed_read_each_time_stops_at_the_chains_cap() {
    let scratch = Scratch::new("recovery-chain-cap");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_MAX_TOTAL_CRASH_RESUMES", "4")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({}), "Read the log").await;
    let mut seq = 1;
    for _ in 0..4 {
        seq = crashes_after(&mut node, &tid, seq, true).await;
        let pickup = pickup_for(&mut node, &tid).await;
        node.applied(&pickup.id).await;
    }
    crashes_after(&mut node, &tid, seq, true).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(notices(&mut client).contains("after it was picked up 4 times"), "one short note");
    node.close().await;
}

/// P2-1: a crash out of memory waits its backoff, and its node goes away
/// past its time meanwhile: the pickup waits in its queue, nobody is told
/// the turn was interrupted, and it runs once the node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_waiting_its_backoff_survives_its_node_going_away() {
    let scratch = Scratch::new("recovery-backoff-away");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "5000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    not_running(&mut client, &thread);
    asked_and_told_nothing(&mut client, &thread);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    let again = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &again), "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// P2-2: a turn kept to pick up once its node is back is never picked up
/// after its thread was archived (and brought back), nor after it waited
/// past its time, which is said once and gives its turn up for good
/// (failed); the archived one's stays as it ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_pickup_is_let_go_on_archive_and_past_its_time() {
    let scratch = Scratch::new("recovery-kept-expiry");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_PENDING_RECOVERY_TTL_MS", "2500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (archived, archived_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &archived_id, 1).await;
    let (expired, expired_id, expired_turn) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    running_on(&mut node, &expired_id, 1).await;
    node.close().await;
    not_running(&mut client, &archived);
    not_running(&mut client, &expired);
    client.done("thread.archive", json!({ "thread": archived }));
    client.done("thread.unarchive", json!({ "thread": archived }));
    wait("the expiry, said", WITHIN, || notices(&mut client).contains("was not picked up again").then_some(()));
    let row = client.thread(&expired).0;
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("failed"), &expired_turn), "given up: {row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("its machine stayed away too long")), "{row}");
    let row = client.thread(&archived).0;
    assert_eq!(row["last_turn"]["how"], "interrupted", "let go on archive, never given up: {row}");

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let until = Instant::now() + Duration::from_secs(3);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if turn.thread == archived_id || turn.thread == expired_id => panic!("a let-go pickup ran: {:?}", turn.message.text),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert_ne!(client.thread(&archived).0["state"], "running");
    assert_ne!(client.thread(&expired).0["state"], "running");
    node.close().await;
}

/// #52850 Minor 3: a routine's turn and a helper's, each cut as their node
/// went away and kept to pick up (never parked in a queue), say nothing
/// while they wait. Past their time to live each is given up as failed: the
/// routine's run fails and counts once, and the helper's parent is let go of
/// it and told it failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_pickup_past_its_time_fails_its_routines_run_and_tells_its_parent() {
    let scratch = Scratch::new("recovery-kept-expiry-told");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_PENDING_RECOVERY_TTL_MS", "6000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let nightly = client.created("thread.create", json!({ "title": "Nightly", "harness": "a-harness" }));
    let nightly_id = thread_id(&nightly);
    let routine = client.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "Night sweep", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look over the night.", "to": { "kind": "thread", "thread": nightly } } }),
    );
    client.done("routine.run_now", json!({ "routine": routine }));
    let turn = turn_for(&mut node, &nightly_id).await;
    node.applied(&turn.id).await;
    running_on(&mut node, &nightly_id, 1).await;
    let parent = client.created("thread.create", json!({ "title": "The coordinator", "harness": "a-harness" }));
    let (helper, helper_id, _) = started_thread(&mut client, &mut node, json!({ "parent": { "thread": parent, "as": "helper" } }), "Look it up").await;
    running_on(&mut node, &helper_id, 1).await;
    client.done("thread.wait_helpers", json!({ "thread": parent, "mode": "each", "helpers": [helper] }));
    let failures = |client: &mut Client| {
        let rows = client.get("rows", json!({ "kind": "routine" }));
        rows.as_array().and_then(|rows| rows.iter().find(|r| r["row"]["id"] == routine.as_str()).map(|r| r["row"]["failures"].as_u64().unwrap_or(0))).expect("the routine")
    };

    // Away: both ended for now and kept, nobody told anything.
    node.close().await;
    for thread in [&nightly, &helper] {
        let row = not_running(&mut client, thread);
        assert_eq!(row["last_turn"]["how"], "interrupted", "kept to pick up: {row}");
        assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing parked in its queue: {row}");
    }
    assert_eq!(failures(&mut client), 0, "says nothing yet");
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "still joined");

    // Past their time, the node never back.
    for thread in [&nightly, &helper] {
        let row = wait("given up", WITHIN, || {
            let (row, _) = client.thread(thread);
            (row["last_turn"]["how"] == "failed").then_some(row)
        });
        assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("its machine stayed away too long")), "{row}");
    }
    let runs = client.get("rows", json!({ "kind": "run" }));
    let runs: Vec<&Value> = runs.as_array().expect("runs").iter().map(|r| &r["row"]).filter(|run| run["routine"] == routine.as_str()).collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["result"], "failed", "{runs:?}");
    assert!(runs[0]["error"].as_str().is_some_and(|why| why.contains("its machine stayed away too long")), "{runs:?}");
    let row = wait("its parent, told it failed", WITHIN, || {
        let (row, _) = client.thread(&parent);
        let told = row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains(helper.as_str()) && text.contains("failed"))));
        told.then_some(row)
    });
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "let go of it: {row}");

    // Swept again since: one note each, the run counted once.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(notices(&mut client).matches("was not picked up again").count(), 2, "{}", notices(&mut client));
    assert_eq!(failures(&mut client), 1, "counted once");
}

/// A one-room place (`at_once: 1`) whose second thread, sent while the
/// first runs, waits for room.
async fn one_room(name: &str, more: &[(&'static str, &'static str)]) -> (Scratch, HubProcess, Client, String, String) {
    let scratch = Scratch::new(name);
    let mut env = env_with(more);
    env.push(("PILL_HUB_GATHER_MS", "50"));
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    (scratch, hub, client, node_id, key)
}

/// P2-A: a pickup parked in its queue while its node is away stays there,
/// refused, however long the node is gone (past `PILL_HUB_NO_NODE_MS`):
/// no turn is started for it with no node, nobody is told it could not
/// start, and it runs once the node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_pickup_waits_out_a_long_absence_with_no_notice() {
    let scratch = Scratch::new("recovery-parked-long");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "5000"), ("PILL_HUB_NO_NODE_MS", "1500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    not_running(&mut client, &thread);
    // Gone well past the wait for a node.
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "no turn started for it with no node: {row}");
    asked_and_told_nothing(&mut client, &thread);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    let again = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["turn"], again, "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// P2-B: a pickup waiting for room when the hub restarts is handed, word
/// for word, once the room comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_waiting_for_room_survives_a_hub_restart() {
    let (_scratch, mut hub, mut client, node_id, key) = one_room("recovery-room-restart", &[("PILL_HUB_NODE_AWAY_MS", "800")]).await;
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (first, first_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let second_id = thread_id(&second);
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));
    node.close().await;
    not_running(&mut client, &first);
    wait("the second, admitted", WITHIN, || (client.thread(&second).0["state"] == "running").then_some(()));
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let turn = turn_for(&mut node, &second_id).await;
    node.applied(&turn.id).await;
    running_on(&mut node, &second_id, 1).await;
    wait("the first, queued for room", WITHIN, || (client.thread(&first).0["state"] == "queued").then_some(()));

    // The hub restarts while the first waits for room; the second still runs.
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let mut node = node_of(&hub, &node_id, &key, Some(std::slice::from_ref(&second_id))).await;
    shown(&mut node, &second_id, 3, true, ended(TurnOutcome::Completed)).await;
    let pickup = pickup_for(&mut node, &first_id).await;
    assert_eq!(pickup.message.text, PICKUP, "the recovery prompt, word for word");
    node.applied(&pickup.id).await;
    shown(&mut node, &first_id, 3, true, ended(TurnOutcome::Completed)).await;
    assert_eq!(not_running(&mut client, &first)["last_turn"]["how"], "completed");
    asked_and_told_nothing(&mut client, &first);
    node.close().await;
}

/// P2-C: a member's message sent while a pickup waits for room, then a
/// stop: the hub's own words are never sent, and the member's are never
/// lost: still queued, or run as their own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_drops_the_hubs_words_and_keeps_a_members_message() {
    let (_scratch, hub, mut client, node_id, key) = one_room("recovery-stop-steer", &[("PILL_HUB_NODE_AWAY_MS", "800")]).await;
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (first, first_id, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let second_id = thread_id(&second);
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));
    node.close().await;
    not_running(&mut client, &first);
    wait("the second, admitted", WITHIN, || (client.thread(&second).0["state"] == "running").then_some(()));

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let turn = turn_for(&mut node, &second_id).await;
    node.applied(&turn.id).await;
    wait("the first, queued for room", WITHIN, || (client.thread(&first).0["state"] == "queued").then_some(()));
    client.done("thread.send", json!({ "thread": first, "text": "And count the links too" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("thread.interrupt", json!({ "thread": first }));
    wait("the first, no longer queued", WITHIN, || (client.thread(&first).0["state"] != "queued").then_some(()));
    shown(&mut node, &second_id, 1, true, ended(TurnOutcome::Completed)).await;
    let mut ran = None;
    let until = Instant::now() + Duration::from_secs(3);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if turn.thread == first_id => {
                assert!(!turn.message.text.contains("Continue where you left off"), "the hub's words are never sent after a stop: {:?}", turn.message.text);
                ran = Some(turn.message.text.clone());
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let (row, _) = client.thread(&first);
    let queued = row["queued"].to_string();
    assert!(!queued.contains("Continue where you left off"), "the hub's words left the queue: {row}");
    assert!(ran.is_some_and(|text| text.contains("And count the links too")) || queued.contains("And count the links too"), "the member's words are kept: {row}");
    node.close().await;
}

/// R1: a pickup parked while its node is away, let out again with its node
/// still gone (the routing changing, a member's new message, a hub
/// restart), parks again with no "could not start" notice, and runs once
/// its node is back. Each release is seen to let it out: a turn starts for
/// it and ends for want of a node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_pickup_let_out_with_no_node_parks_again_with_no_notice() {
    let scratch = Scratch::new("recovery-parked-released");
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "5000"), ("PILL_HUB_NO_NODE_MS", "1500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let pinned = json!({ "target": format!("node:{node_id}") });
    let (thread, tid, first) = started_thread(&mut client, &mut node, pinned, "Count the files").await;
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    let mut last = not_running(&mut client, &thread)["last_turn"]["turn"].clone();

    // The routing changes: every refusal is let go.
    client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    last = parked_again(&mut client, &thread, &last);
    asked_and_told_nothing(&mut client, &thread);
    // A member's new message lets it go too.
    client.done("thread.send", json!({ "thread": thread, "text": "And count the links too" }));
    last = parked_again(&mut client, &thread, &last);
    asked_and_told_nothing(&mut client, &thread);
    // And a hub restart.
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    parked_again(&mut client, &thread, &last);
    asked_and_told_nothing(&mut client, &thread);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    assert!(pickup.message.text.starts_with(PICKUP), "the recovery prompt: {:?}", pickup.message.text);
    node.applied(&pickup.id).await;
    running_turn(&mut client, &thread, Some(&first));
    asked_and_told_nothing(&mut client, &thread);
    let (row, _) = client.thread(&thread);
    assert!(row.to_string().contains("And count the links too"), "the member's message is never lost: {row}");
    node.close().await;
}

/// #48008 (Review 1 P2-1): a machine's parked pickup, with no sandbox
/// wake armed for it, is never held as one parked for its sandbox: the
/// routing changing lets it out again once parked, and a machine it is
/// moved onto, away when it moved, picks it up once that machine comes up,
/// though it never ran there before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_parked_pickup_is_let_out_by_the_routing_and_by_the_node_it_moved_to() {
    let scratch = Scratch::new("recovery-parked-node-moved");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "1000"), ("PILL_HUB_NO_NODE_MS", "1500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (desk_id, desk_key) = hub.pair("the desktop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let pinned = json!({ "target": format!("node:{node_id}") });
    let (thread, tid, _) = started_thread(&mut client, &mut node, pinned, "Count the files").await;
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    not_running(&mut client, &thread);
    // Parked: its crash's wait and a start for want of its node over.
    wait("its carry-on parked in its queue", WITHIN, || client.thread(&thread).0["queued"].to_string().contains(PICKUP).then_some(()));
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    let mut last = client.thread(&thread).0["last_turn"]["turn"].clone();

    // The routing changes: let out again, parked again.
    client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    last = parked_again(&mut client, &thread, &last);

    // Moved onto the desktop, away: let out, parked again for want of it.
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{desk_id}") }));
    parked_again(&mut client, &thread, &last);

    // The desktop comes up: its NodeUp lets it out, and it is picked up there.
    let mut desk = node_of(&hub, &desk_id, &desk_key, Some(&[])).await;
    let pickup = pickup_for(&mut desk, &tid).await;
    desk.applied(&pickup.id).await;
    running_turn(&mut client, &thread, None);
    desk.close().await;
}

/// A turn let out for `thread`'s parked pickup (another than `before`) that
/// ended for want of a node, its pickup parked again: interrupted, ended
/// for now (#44807), never failed. Its id.
fn let_out_with_no_node(client: &mut Client, thread: &str, before: &Value) -> Value {
    let row = wait("a turn let out with no node, ended for want of one", WITHIN, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running" && row["last_turn"]["turn"] != *before && row["last_turn"]["how"] != "completed" && !row["last_turn"]["how"].is_null()).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "parked again to be picked up, never failed: {row}");
    row["last_turn"]["turn"].clone()
}

/// [`let_out_with_no_node`], its carry-on waiting in its queue still.
fn parked_again(client: &mut Client, thread: &str, before: &Value) -> Value {
    let turn = let_out_with_no_node(client, thread, before);
    let (row, _) = client.thread(thread);
    assert!(row["queued"].to_string().contains(PICKUP), "its carry-on waits in its queue still: {row}");
    turn
}

/// R1 (P2-B): a crashed turn whose cut waits in the queue for a resource
/// another thread holds, its carry-on folded into its queue, let in while
/// its node is away: it parks with no notice and is picked up once its
/// node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_wait_carry_on_let_in_while_its_node_is_away_parks_with_no_notice() {
    let scratch = Scratch::new("recovery-room-away");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_NO_NODE_MS", "1500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (first, first_id, holder, holder_id, printer) = waiting_on_a_printer(&mut client, &mut node).await;

    // The node goes away, and the printer is given back meanwhile: the first
    // is let in with no node, past the wait for one.
    node.close().await;
    not_running(&mut client, &holder);
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    asked_and_told_nothing(&mut client, &first);
    asked_and_told_nothing(&mut client, &holder);

    // Both are picked up, in either order: each taken before either is
    // shown to end, so no frame is read past while waiting for an end.
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let mut picked: Vec<StartTurn> = Vec::new();
    while picked.len() < 2 {
        let turn = node
            .until("a pickup", |frame| match frame {
                HubFrame::StartTurn(turn) if (turn.thread == first_id || turn.thread == holder_id) && turn.message.text.contains(PICKUP) && !picked.iter().any(|seen| seen.thread == turn.thread) => Some(turn.clone()),
                _ => None,
            })
            .await;
        assert!(matches!(turn.message.from, MessageFrom::System { .. }), "{:?}", turn.message.from);
        node.applied(&turn.id).await;
        picked.push(turn);
    }
    for turn in &picked {
        let at = if turn.thread == first_id { 4 } else { 3 };
        shown(&mut node, &turn.thread, at, true, ended(TurnOutcome::Completed)).await;
    }
    assert_eq!(not_running(&mut client, &first)["last_turn"]["how"], "completed");
    asked_and_told_nothing(&mut client, &first);
    node.close().await;
}

/// A thread holding "The printer" and running, and another running that
/// waits in the queue for it, whose harness then crashes: its cut's new
/// turn waits for the printer, the carry-on folded into its queue. The
/// waiting thread, its id, the holder, its id, and the printer.
async fn waiting_on_a_printer(client: &mut Client, node: &mut StandIn) -> (String, ThreadId, String, ThreadId, String) {
    let (holder, holder_id, _) = started_thread(client, node, json!({}), "Print the report").await;
    running_on(node, &holder_id, 1).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let (first, first_id, _) = started_thread(client, node, json!({}), "Count the files").await;
    running_on(node, &first_id, 1).await;
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": first } }));
    assert_eq!(took["output"]["kind"], "queued", "it waits behind the holder: {took}");

    node.send(&NodeFrame::Entry(mark_piece(&first_id, 3, crashed(SIGKILLED)))).await;
    node.until("the crash, acknowledged", |frame| acked(frame, &first_id, 3)).await;
    let waiting = wait("the carry-on, folded into its queue", WITHIN, || {
        let (row, _) = client.thread(&first);
        (row["state"] != "running" && row["queued"].to_string().contains(PICKUP)).then_some(row)
    });
    assert_ne!(waiting["last_turn"]["how"], "failed", "cut to be picked up, never failed: {waiting}");
    (first, first_id, holder, holder_id, printer)
}

/// R2: a pickup parked for a machine that never comes back is let go past
/// its time to live, with one note, though the hub restarted meanwhile;
/// nothing of the hub's runs when the machine is back after all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_pickup_is_let_go_past_its_time_across_a_hub_restart() {
    let scratch = Scratch::new("recovery-parked-expiry");
    let ttl = Duration::from_millis(10_000);
    let env = env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "5000"), ("PILL_HUB_NO_NODE_MS", "1500"), ("PILL_HUB_PENDING_RECOVERY_TTL_MS", "10000")]);
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let pinned = json!({ "target": format!("node:{node_id}") });
    let (thread, tid, _) = started_thread(&mut client, &mut node, pinned, "Count the files").await;
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    let closed = Instant::now();
    not_running(&mut client, &thread);
    // Restarted late in its time: the restart lets it out, and it parks
    // again, at least 10 s after its node went (the restart, then the wait
    // for a node): at or past its time to live.
    tokio::time::sleep(Duration::from_millis(8_500)).await;
    let parked = not_running(&mut client, &thread)["last_turn"]["turn"].clone();
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let cut = let_out_with_no_node(&mut client, &thread, &parked);
    let reparked = Instant::now();

    wait("the expiry, said", WITHIN, || notices(&mut client).contains("was not picked up again").then_some(()));
    // Its time runs from the first park: let go at the first sweep (each
    // second) after the park again, however slow the hub's start was. Run
    // from the park again, it would take its whole time to live from there.
    // Over 4 s of headroom either way.
    let took = reparked.elapsed();
    assert!(took < ttl / 2, "let go {took:?} after it parked again ({:?} after its node went): its time to live ran from the first park", reparked - closed);
    asked_and_told_nothing(&mut client, &thread);
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "{row}");
    assert!(!row["queued"].to_string().contains("Continue where you left off"), "the hub's words left the queue: {row}");
    // The turn it was cut in, ended for now as it parked, is given up for
    // good: failed, so a routine whose carry-on it was fails its run and a
    // worker's failure is told (#44807 Review 2 Minor 2).
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("failed"), &cut), "given up: {row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("its machine stayed away too long")), "{row}");
    node.close().await;
}

/// Two threads running on `the laptop`; the second's member steers it while
/// the node is away (kept, never sent); the node comes back without either:
/// the first is picked up at once, the second cut, its carry-on holding the
/// member's words, held to wait its place (a minute's stagger). The node,
/// the second thread and its id, and the first thread.
async fn steered_and_cut(hub: &HubProcess, client: &mut Client, node_id: &str, key: &str) -> (StandIn, String, ThreadId, String) {
    let mut node = node_of(hub, node_id, key, None).await;
    let (first, first_id, _) = started_thread(client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let (thread, tid, cut_turn) = started_thread(client, &mut node, json!({}), "Count the folders").await;
    running_on(&mut node, &tid, 1).await;
    node.close().await;
    client.done("thread.steer", json!({ "thread": thread, "text": "And count the links too" }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut node = node_of(hub, node_id, key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &first_id).await;
    node.applied(&pickup.id).await;
    running_turn(client, &thread, Some(&cut_turn));
    tokio::time::sleep(Duration::from_millis(300)).await;
    (node, thread, tid, first)
}

/// M1, M2: a member's late steer folded into a cut turn's carry-on, then a
/// stop: the hub's words go, the member's stay queued as theirs, and wait
/// for them however the refusal is let go (their node coming back, a hub
/// restart); their next message runs them, as theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_a_stop_kept_wait_for_them_across_releases_and_a_restart() {
    let scratch = Scratch::new("recovery-stop-kept");
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "60000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (node, thread, tid, _) = steered_and_cut(&hub, &mut client, &node_id, &key).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    not_running(&mut client, &thread);
    let (row, _) = client.thread(&thread);
    let queued = row["queued"].as_array().cloned().unwrap_or_default();
    assert!(!row["queued"].to_string().contains("Continue where you left off"), "the hub's words left the queue: {row}");
    let kept = queued.iter().find(|message| message["text"].as_str().is_some_and(|text| text.contains("And count the links too"))).unwrap_or_else(|| panic!("the member's words are kept: {row}"));
    assert_eq!(kept["by"]["kind"], "member", "kept as the member's, never the hub's: {kept}");

    // Its node comes back, letting its refusal go (the node's own
    // reconcile looks at it): nothing runs them.
    node.close().await;
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    assert_ne!(client.thread(&thread).0["state"], "running", "no turn started for them");
    // Nor a hub restart.
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    assert!(client.thread(&thread).0["queued"].to_string().contains("And count the links too"), "still waiting");

    // Their next message: someone acted, and their words run, as theirs.
    client.done("thread.send", json!({ "thread": thread, "text": "Now ship it" }));
    let turn = node
        .until("their words", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == tid => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(turn.message.text.contains("And count the links too") && !turn.message.text.contains(PICKUP), "{:?}", turn.message.text);
    assert!(!matches!(turn.message.from, MessageFrom::System { .. }), "the member's words, never the hub's: {:?}", turn.message.from);
    node.close().await;
}

/// M4: a crashed turn (C4) whose cut's new turn waits in the queue behind
/// another running thread (for the printer it holds), its carry-on folded
/// into its queue (`cut_as`'s `Output::Queued`), is picked up once it has
/// the printer, though the hub restarted meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crashed_turn_waiting_for_room_behind_another_is_picked_up_after_a_hub_restart() {
    let scratch = Scratch::new("recovery-c4-room");
    let mut hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (first, first_id, holder, holder_id, printer) = waiting_on_a_printer(&mut client, &mut node).await;

    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let mut node = node_of(&hub, &node_id, &key, Some(std::slice::from_ref(&holder_id))).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(client.thread(&first).0["queued"].to_string().contains(PICKUP), "its carry-on outlived the restart");
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let pickup = pickup_for(&mut node, &first_id).await;
    assert!(pickup.message.text.starts_with(PICKUP), "the recovery prompt, word for word: {:?}", pickup.message.text);
    node.applied(&pickup.id).await;
    shown(&mut node, &first_id, 4, true, ended(TurnOutcome::Completed)).await;
    assert_eq!(not_running(&mut client, &first)["last_turn"]["how"], "completed");
    asked_and_told_nothing(&mut client, &first);
    node.close().await;
}

/// M1 (P2-2): a member's late steer folded into a cut turn's carry-on held
/// on disk; the hub restarts before the carry-on is handed (its node away
/// still), and the member stops the turn: their words are kept, as theirs,
/// though what the hub noted in memory of them went with the restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_folded_in_before_a_restart_stay_theirs_when_stopped() {
    let scratch = Scratch::new("recovery-restart-then-stop");
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "60000"), ("PILL_HUB_NODE_AWAY_MS", "30000"), ("PILL_HUB_NO_NODE_MS", "30000"), ("PILL_HUB_GHOST_TURN_MS", "30000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (node, thread, _, _) = steered_and_cut(&hub, &mut client, &node_id, &key).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("the member's words, kept", WITHIN, || {
        let (row, _) = client.thread(&thread);
        row["queued"].to_string().contains("And count the links too").then_some(row)
    });
    assert!(!row["queued"].to_string().contains("Continue where you left off"), "the hub's words are never kept: {row}");
    let queued = row["queued"].as_array().cloned().unwrap_or_default();
    let kept = queued.iter().find(|message| message["text"].as_str().is_some_and(|text| text.contains("And count the links too"))).unwrap();
    assert_eq!(kept["by"]["kind"], "member", "kept as the member's after a restart, never the hub's: {kept}");
}

/// #25070: a member's late steer folded into a cut turn's carry-on held to
/// wait its place, then a stop, then the routing changing (an account
/// release lets every refusal go and looks at every thread, the first one's
/// turn running on its node among them): the hub lives on (it aborted,
/// its worker's stack overflowed), the first thread runs on, never handed
/// its turn again, and the member's words a stop kept still wait for them,
/// as theirs, release after release.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routing_change_after_a_stop_kept_steer_leaves_the_hub_standing() {
    let scratch = Scratch::new("recovery-stop-kept-routing");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "60000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, thread, tid, first) = steered_and_cut(&hub, &mut client, &node_id, &key).await;
    let first_id = thread_id(&first);
    // The first one's pickup begins on its node.
    running_on(&mut node, &first_id, 3).await;
    let first_turn = running_turn(&mut client, &first, None);
    client.done("thread.interrupt", json!({ "thread": thread }));
    not_running(&mut client, &thread);

    for (harness, mode) in [("codex", "account"), ("claude-code", "account")] {
        client.done("harness.set_auth", json!({ "harness": harness, "mode": mode }));
        let until = Instant::now() + Duration::from_secs(3);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match node.next(left).await {
                Ok(HubFrame::StartTurn(turn)) if turn.thread == tid => panic!("the kept words ran by themselves: {:?}", turn.message.text),
                Ok(HubFrame::StartTurn(turn)) if turn.thread == first_id => panic!("the running turn was handed again: {:?}", turn.message.text),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        // The hub still answers, and nothing of either thread moved.
        let (row, _) = client.thread(&first);
        assert_eq!((&row["state"], &row["turn"]), (&json!("running"), &first_turn), "the first thread runs on, on the same turn: {row}");
        let (row, _) = client.thread(&thread);
        assert_ne!(row["state"], "running", "no turn started for the kept words: {row}");
        assert!(!row["queued"].to_string().contains("Continue where you left off"), "the hub's words left the queue: {row}");
        let queued = row["queued"].as_array().cloned().unwrap_or_default();
        let kept = queued.iter().find(|message| message["text"].as_str().is_some_and(|text| text.contains("And count the links too"))).unwrap_or_else(|| panic!("the member's words are kept: {row}"));
        assert_eq!(kept["by"]["kind"], "member", "kept as the member's: {kept}");
    }
    asked_and_told_nothing(&mut client, &first);

    // Their next message: someone acted, and their words run, as theirs.
    client.done("thread.send", json!({ "thread": thread, "text": "Now ship it" }));
    let turn = turn_for(&mut node, &tid).await;
    assert!(turn.message.text.contains("And count the links too") && !turn.message.text.contains(PICKUP), "{:?}", turn.message.text);
    node.close().await;
}

// ------------------------------- Token Efficiency HC-R2 claim fencing

/// Files an item owed by `thread` and claimed by it; its id.
fn claimed_by(client: &mut Client, thread: &str) -> String {
    let filed = client.done("item.file", json!({ "thread": thread, "title": "Build the release", "claim": { "thread": thread, "lease": 3_600_000 } }));
    filed["output"]["item"].as_str().expect("the item's id").to_owned()
}

fn closed(client: &mut Client, item: &str) {
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
}

/// A claimed worker's turn ended while its host was away past its time
/// (kept to take up, with the claim it held); its item closes before the
/// host is back. Once back, it is not picked up, nor told anything; a
/// worker whose item is still claimed, beside it, is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_turn_whose_item_closed_while_its_node_was_away_is_not_picked_up() {
    let scratch = Scratch::new("recovery-hcr2-away-fenced");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    // A worker handed its work by a peer, in a turn of the peer's own: no
    // person's words wait on it (a member's own message that its turn
    // took would, and it would be picked up whatever became of its item).
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    let fenced = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let fenced_item = claimed_by(&mut client, &fenced);
    let fenced_id = thread_id(&fenced);
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the release over" }));
    let turn = turn_for(&mut node, &peer_id).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": fenced, "text": "Build the release" }), at: now_ms() })).await;
    let turn = turn_for(&mut node, &fenced_id).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &fenced, None);
    running_on(&mut node, &fenced_id, 1).await;
    let kept = client.created("thread.create", json!({ "title": "Ship the docs", "harness": "a-harness" }));
    claimed_by(&mut client, &kept);
    let kept_id = thread_id(&kept);
    client.done("thread.send", json!({ "thread": kept, "text": "Ship the docs" }));
    let turn = turn_for(&mut node, &kept_id).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &kept, None);
    running_on(&mut node, &kept_id, 1).await;
    node.close().await;
    not_running(&mut client, &fenced);
    not_running(&mut client, &kept);
    closed(&mut client, &fenced_item);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &kept_id).await;
    node.applied(&pickup.id).await;
    no_turn_for(&mut node, &fenced_id, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&fenced);
    assert_ne!(row["state"], "running", "never picked up: {row}");
    assert!(!row["queued"].to_string().contains(PICKUP), "nothing queued to pick it up: {row}");
    asked_and_told_nothing(&mut client, &fenced);
    node.close().await;
}

/// A claimed worker's crash waits its backoff as its node goes away past
/// its time: the pickup parks in its queue, with the claim it held. Its
/// item closes before the node is back: once back, the parked pickup
/// leaves its queue and never runs, and nobody is told anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_parked_pickup_whose_item_closed_leaves_its_queue_once_its_node_is_back() {
    let scratch = Scratch::new("recovery-hcr2-parked-fenced");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "5000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let item = claimed_by(&mut client, &thread);
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &thread, None);
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    let row = not_running(&mut client, &thread);
    assert!(row["queued"].to_string().contains(PICKUP), "parked in its queue: {row}");
    closed(&mut client, &item);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "never picked up: {row}");
    assert!(!row["queued"].to_string().contains(PICKUP), "its pickup left its queue: {row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// A claimed worker's carry-on held on disk as the hub stops (its node's
/// cut taken in, then the hub gone), its item closed once the hub is back
/// and before its node is: never held again nor handed. Its turn ends,
/// interrupted, saying why, and no pickup reaches its node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_held_carry_on_whose_item_closed_across_a_restart_is_never_handed() {
    let scratch = Scratch::new("recovery-hcr2-held-fenced");
    let mut hub = HubProcess::start(&scratch.dir, &ENV);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let item = claimed_by(&mut client, &thread);
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &thread, None);
    running_on(&mut node, &tid, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut()))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    closed(&mut client, &item);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "says why: {row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// P2-2: a member's own message started a claimed worker's turn, ended
/// while its host was away past its time. The hub restarts while the host
/// is still away (what it noted in memory of the member's message gone),
/// and the worker's item closes: once the host is back, the member's turn
/// is still picked up, never fenced: the person kept on disk with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_members_turn_ended_away_is_picked_up_across_a_restart_though_its_item_closed() {
    let scratch = Scratch::new("recovery-hcr2-member-restart");
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let thread = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let item = claimed_by(&mut client, &thread);
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &thread, None);
    running_on(&mut node, &tid, 1).await;
    node.close().await;
    not_running(&mut client, &thread);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    closed(&mut client, &item);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    node.applied(&pickup.id).await;
    running_turn(&mut client, &thread, None);
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// `on_no_node` fenced (P2-3): a claimed worker's crash waits its backoff as
/// its node goes away: the pickup parks in its queue with the claim it
/// held. Its item closes; then a routing change lets the parked pickup out
/// with no node there. When the wait for a node is over, its pickup is
/// fenced, not parked again: its turn ends once, saying why, with no
/// "could not start" notice, and nothing runs once its node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_parked_pickup_let_out_with_no_node_after_its_item_closed_is_fenced() {
    let scratch = Scratch::new("recovery-hcr2-no-node-fenced");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_CRASH_RESUME_MS", "5000"), ("PILL_HUB_NO_NODE_MS", "1500")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let pinned = json!({ "title": "Count the files", "harness": "a-harness", "target": format!("node:{node_id}") });
    let thread = client.created("thread.create", pinned);
    let item = claimed_by(&mut client, &thread);
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &thread, None);
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    let parked = not_running(&mut client, &thread);
    assert!(parked["queued"].to_string().contains(PICKUP), "parked in its queue: {parked}");
    closed(&mut client, &item);

    // The routing changes: every refusal is let go, the pickup let out with
    // no node there, and fenced as its wait for one ends.
    client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    let row = wait("the pickup let out, fenced", WITHIN, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running" && row["last_turn"]["turn"] != parked["last_turn"]["turn"]).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "fenced, not failed for want of a node: {row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "says why: {row}");
    assert!(!row["queued"].to_string().contains(PICKUP), "its pickup left its queue: {row}");
    asked_and_told_nothing(&mut client, &thread);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    assert_ne!(client.thread(&thread).0["state"], "running");
    node.close().await;
}

/// The threads holding `resource` now.
fn holders_of(client: &mut Client, resource: &str) -> Vec<String> {
    let rows = client.get("rows", json!({ "kind": "resource" }));
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == resource))
        .and_then(|row| row["row"]["holders"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|holder| holder["by"]["thread"].as_str().map(str::to_owned))
        .collect()
}

/// A claimed worker handed its work by a peer, in a turn of the peer's own
/// (no person's words wait on it), whose turn runs and holds "The release
/// lock"; then its node goes away past its time, its turn ended there and
/// kept to take up, with the claim it held and still holding the lock.
/// The worker, its id, its item and the lock.
async fn a_peers_worker_holding_a_lock_cut_away(client: &mut Client, mut node: StandIn) -> (String, ThreadId, String, String) {
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    let worker = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let item = claimed_by(client, &worker);
    let worker_id = thread_id(&worker);
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the release over" }));
    let turn = turn_for(&mut node, &peer_id).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Build the release" }), at: now_ms() })).await;
    let turn = turn_for(&mut node, &worker_id).await;
    node.applied(&turn.id).await;
    running_turn(client, &worker, None);
    running_on(&mut node, &worker_id, 1).await;
    let lock = client.created("resource.add", json!({ "name": "The release lock", "at_once": 1 }));
    let took = client.done("resource.take", json!({ "resource": lock, "by": { "kind": "thread", "thread": worker } }));
    assert_ne!(took["output"]["kind"], "queued", "the worker holds the lock: {took}");
    node.close().await;
    not_running(client, &worker);
    assert!(holders_of(client, &lock).contains(&worker), "kept while its pickup waits");
    (worker, worker_id, item, lock)
}

/// #25188 (R2b-2's sibling): a claimed worker's turn ended while its host
/// was away past its time, holding a lock; its item closes before the host
/// is back. Once back, it is not picked up, and the lock is given back: a
/// fenced worker never keeps another waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_fenced_pickup_of_a_turn_ended_away_gives_back_what_it_held() {
    let scratch = Scratch::new("recovery-hcr2-away-fenced-lock");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let node = node_of(&hub, &node_id, &key, None).await;
    let (worker, worker_id, item, lock) = a_peers_worker_holding_a_lock_cut_away(&mut client, node).await;
    closed(&mut client, &item);

    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_turn_for(&mut node, &worker_id, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&worker);
    assert_ne!(row["state"], "running", "never picked up: {row}");
    wait("the lock, given back", WITHIN, || (!holders_of(&mut client, &lock).contains(&worker)).then_some(()));
    asked_and_told_nothing(&mut client, &worker);
    node.close().await;
}

/// #25188: the same worker's host never comes back. Past its time to live
/// its pickup is let go with no note (its claim settled), and the lock is
/// given back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_fenced_pickup_let_go_past_its_time_gives_back_what_it_held() {
    let scratch = Scratch::new("recovery-hcr2-expiry-fenced-lock");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_PENDING_RECOVERY_TTL_MS", "4000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let node = node_of(&hub, &node_id, &key, None).await;
    let (worker, _worker_id, item, lock) = a_peers_worker_holding_a_lock_cut_away(&mut client, node).await;
    closed(&mut client, &item);

    wait("the lock, given back", WITHIN, || (!holders_of(&mut client, &lock).contains(&worker)).then_some(()));
    // Its own note only: the peer cut away beside it (a member's words in
    // its turn) is let go past its time with one, as ever.
    assert!(!notices(&mut client).contains(r#"Build the release\" was not picked up again"#), "let go with no note: {}", notices(&mut client));
    assert_ne!(client.thread(&worker).0["state"], "running");
}

/// R2-P2-1 (b): a claimed worker's crash waits its backoff on one machine
/// while a peer works on another. The worker's machine goes away, and in
/// the moments before it is let go, the peer steers the worker: the steer
/// is kept for it. Its pickup parks; its item closes; its machine comes
/// back and the pickup is fenced. The hub's words leave its queue, the
/// peer's steer stays, as the peer's, held: nothing runs after the welcome.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_peers_steer_kept_for_a_fenced_parked_pickup_is_held_after_the_welcome() {
    let scratch = Scratch::new("recovery-hcr2-parked-steer");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "1500"), ("PILL_HUB_CRASH_RESUME_MS", "8000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, laptop_key) = hub.pair("the laptop");
    let (desktop, desktop_key) = hub.pair("the desktop");
    let mut node = node_of(&hub, &laptop, &laptop_key, None).await;
    let mut other = node_of(&hub, &desktop, &desktop_key, None).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness", "target": format!("node:{desktop}") }));
    let peer_id = thread_id(&peer);
    client.done("thread.send", json!({ "thread": peer, "text": "Watch the release" }));
    let turn = turn_for(&mut other, &peer_id).await;
    other.applied(&turn.id).await;
    other.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    other.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;

    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness", "target": format!("node:{laptop}") }));
    let item = claimed_by(&mut client, &thread);
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    running_turn(&mut client, &thread, None);
    shown(&mut node, &tid, 1, true, crashed(OUT_OF_MEMORY)).await;
    node.close().await;
    // In the moments before the laptop is let go: kept for the worker.
    other.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_steer".into(), arguments: json!({ "thread": thread, "text": "Skip the docs" }), at: now_ms() })).await;
    let parked = not_running(&mut client, &thread);
    assert!(parked["queued"].to_string().contains(PICKUP), "parked in its queue: {parked}");
    closed(&mut client, &item);

    let mut node = node_of(&hub, &laptop, &laptop_key, Some(&[])).await;
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "never run by itself: {row}");
    assert!(!row["queued"].to_string().contains(PICKUP), "the hub's words left its queue: {row}");
    let held = row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs")) && m["by"]["kind"] == "thread"));
    assert!(held, "the peer's steer stays, as the peer's: {row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
    other.close().await;
}

/// Review 2 A: a member's words a stop kept, another message of theirs
/// moved ahead of them (refused at the next look, the routing changing),
/// then the kept words cancelled: the hold goes and so does the refusal, so
/// the message moved ahead runs now, never left to an unrelated release.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_kept_words_after_moving_another_ahead_runs_the_queue() {
    let scratch = Scratch::new("recovery-stop-kept-cancel");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_RECOVERY_STAGGER_MS", "60000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, thread, tid, _) = steered_and_cut(&hub, &mut client, &node_id, &key).await;
    // A message of theirs waits behind the cut turn, then they stop it.
    client.done("thread.send", json!({ "thread": thread, "text": "Also check the logs" }));
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("the kept words, ahead of their message", WITHIN, || {
        let (row, _) = client.thread(&thread);
        let queued = row["queued"].as_array().cloned().unwrap_or_default();
        let texts: Vec<&str> = queued.iter().filter_map(|message| message["text"].as_str()).collect();
        (row["state"] != "running" && texts.len() == 2 && texts[0].contains("And count the links too") && texts[1].contains("Also check the logs")).then_some(row)
    });
    let kept_id = row["queued"][0]["id"].as_str().unwrap().to_owned();
    let theirs = row["queued"][1]["id"].as_str().unwrap().to_owned();

    // Their message moved ahead, then the routing changes: the refusal is
    // let go and, the hold looked at again, now stands on their message.
    client.done("thread.queued_move", json!({ "thread": thread, "message": theirs, "to": 0 }));
    client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    no_turn_for(&mut node, &tid, Duration::from_secs(2)).await;
    assert_ne!(client.thread(&thread).0["state"], "running", "still held");

    // The kept words cancelled: someone acted, and their message runs.
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": kept_id }));
    let turn = node
        .until("their message", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == tid => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(turn.message.text.contains("Also check the logs") && !turn.message.text.contains("And count the links too"), "{:?}", turn.message.text);
    node.close().await;
}

/// A thread holding "The printer" on `the laptop` and another waiting for
/// it, steered by its member while the node is away (kept, never sent);
/// the node comes back without the waiting one's turn: cut, its carry-on,
/// the member's words folded in, waits in its queue for the printer (a
/// `folded` marker on disk naming it). The node, the waiting thread and its
/// id, the holder and the printer.
async fn steered_while_waiting_on_a_printer(hub: &HubProcess, client: &mut Client, node_id: &str, key: &str) -> (StandIn, String, ThreadId, String, String) {
    let mut node = node_of(hub, node_id, key, None).await;
    let (holder, holder_id, _) = started_thread(client, &mut node, json!({}), "Print the report").await;
    running_on(&mut node, &holder_id, 1).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let (first, first_id, _) = started_thread(client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &first_id, 1).await;
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": first } }));
    assert_eq!(took["output"]["kind"], "queued", "it waits behind the holder: {took}");
    node.close().await;
    client.done("thread.steer", json!({ "thread": first, "text": "And count the links too" }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let node = node_of(hub, node_id, key, Some(std::slice::from_ref(&holder_id))).await;
    let waiting = wait("the carry-on with their words, folded into its queue", WITHIN, || {
        let (row, _) = client.thread(&first);
        let queued = row["queued"].to_string();
        (row["state"] != "running" && queued.contains(PICKUP) && queued.contains("And count the links too")).then_some(row)
    });
    assert_ne!(waiting["last_turn"]["how"], "failed", "cut to be picked up, never failed: {waiting}");
    (node, first, first_id, holder, printer)
}

/// The member's words `text` wait in `thread`'s queue as theirs, the hub's
/// words gone: the row.
fn kept_as_theirs(client: &mut Client, thread: &str, text: &str) -> Value {
    let row = wait("the member's words, kept", WITHIN, || {
        let (row, _) = client.thread(thread);
        let queued = row["queued"].to_string();
        (queued.contains(text) && !queued.contains("Continue where you left off")).then_some(row)
    });
    let queued = row["queued"].as_array().cloned().unwrap_or_default();
    let kept = queued.iter().find(|message| message["text"].as_str().is_some_and(|said| said.contains(text))).unwrap();
    assert_eq!(kept["by"]["kind"], "member", "kept as the member's, never the hub's: {kept}");
    assert!(!kept["text"].as_str().unwrap_or_default().contains(PICKUP), "{kept}");
    row
}

/// Review 2 C: a member's late steer folded into a cut turn's carry-on that
/// waits in its queue for the printer (its `folded` marker on disk); the hub
/// restarts, losing what it noted in memory; the printer is given back
/// while both rooms of its place are taken, so its turn waits for room;
/// then the member stops it: their words are kept, as theirs, the hub's
/// gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_folded_into_a_room_wait_stay_theirs_when_stopped_after_a_restart() {
    let scratch = Scratch::new("recovery-room-restart-stop");
    let mut env = env_with(&[("PILL_HUB_NODE_AWAY_MS", "30000"), ("PILL_HUB_NO_NODE_MS", "30000"), ("PILL_HUB_GHOST_TURN_MS", "30000")]);
    env.push(("PILL_HUB_GATHER_MS", "50"));
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 2, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, first, _, holder, printer) = steered_while_waiting_on_a_printer(&hub, &mut client, &node_id, &key).await;
    let holder_id = thread_id(&holder);
    // The room the cut turn gave up goes to another thread meanwhile.
    let (_, third_id, _) = started_thread(&mut client, &mut node, json!({}), "Tidy the notes").await;
    running_on(&mut node, &third_id, 1).await;

    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let node = node_of(&hub, &node_id, &key, Some(&[holder_id, third_id])).await;
    assert!(client.thread(&first).0["queued"].to_string().contains(PICKUP), "its carry-on outlived the restart");
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    wait("the first, queued for room", WITHIN, || (client.thread(&first).0["state"] == "queued").then_some(()));
    client.done("thread.interrupt", json!({ "thread": first }));
    kept_as_theirs(&mut client, &first, "And count the links too");
    node.close().await;
}

/// A cut turn's carry-on that takes in a steer sent with the hub's local key
/// alone goes back to that key as the steer did (`QueuedMessage::local_key`),
/// so it is no owner's word once it runs; with no device paired, it is his.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turns_carry_on_with_a_steer_by_the_local_key_keeps_its_mark() {
    for paired in [true, false] {
        let scratch = Scratch::new(&format!("recovery-carry-on-local-key-{paired}"));
        let mut env = env_with(&[("PILL_HUB_NODE_AWAY_MS", "30000"), ("PILL_HUB_NO_NODE_MS", "30000"), ("PILL_HUB_GHOST_TURN_MS", "30000")]);
        env.push(("PILL_HUB_GATHER_MS", "50"));
        let hub = HubProcess::start(&scratch.dir, &env);
        let mut client = hub.client();
        client.harness("a-harness");
        client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 2, "when_full": { "then": "queue" } }));
        let (node_id, key) = hub.pair("the laptop");
        if paired {
            assert_eq!(hub.cli(&["device", "A phone"])["ok"], true);
        }
        let (node, first, _, _, _) = steered_while_waiting_on_a_printer(&hub, &mut client, &node_id, &key).await;
        let queued = client.thread(&first).0["queued"].clone();
        let carry_on = queued.as_array().unwrap().iter().find(|message| message["text"].as_str().is_some_and(|text| text.contains("And count the links too"))).expect("the carry-on");
        assert_eq!(carry_on["by"]["kind"], "hub", "{carry_on}");
        assert_eq!(carry_on["local_key"] == true, paired, "{carry_on}");
        node.close().await;
    }
}

/// Review 1 P2-1: C with no hub restart, so what the hub noted of the words
/// folded into its carry-on lives on: stopped, the member's words are kept
/// and, run by their next message, told as theirs alone, never as a
/// message folded together with the hub's note.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_folded_into_a_room_wait_are_told_as_theirs_once_stopped() {
    let scratch = Scratch::new("recovery-room-stop-tag");
    let mut env = env_with(&[("PILL_HUB_NODE_AWAY_MS", "30000"), ("PILL_HUB_NO_NODE_MS", "30000"), ("PILL_HUB_GHOST_TURN_MS", "30000")]);
    env.push(("PILL_HUB_GATHER_MS", "50"));
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 2, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, first, first_id, holder, printer) = steered_while_waiting_on_a_printer(&hub, &mut client, &node_id, &key).await;
    let (_, third_id, _) = started_thread(&mut client, &mut node, json!({}), "Tidy the notes").await;
    running_on(&mut node, &third_id, 1).await;
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    wait("the first, queued for room", WITHIN, || (client.thread(&first).0["state"] == "queued").then_some(()));
    client.done("thread.interrupt", json!({ "thread": first }));
    kept_as_theirs(&mut client, &first, "And count the links too");

    // A room comes free, and their next message runs their words.
    shown(&mut node, &third_id, 3, true, ended(TurnOutcome::Completed)).await;
    client.done("thread.send", json!({ "thread": first, "text": "Now ship it" }));
    let turn = node
        .until("their words", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == first_id => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(turn.message.text.contains("And count the links too") && !turn.message.text.contains(PICKUP), "{:?}", turn.message.text);
    let context = turn.message.context.clone().unwrap_or_default();
    // `[From <name> (member)]`, or `[From member]` with no name known.
    assert!(context.contains("[From ") && context.contains("member)]") || context.contains("[From member]"), "told as the member's own words: {context:?}");
    assert!(!context.contains("folded together") && !context.contains("resumed"), "never as folded with the hub's note: {context:?}");
    node.close().await;
}

/// Review 2 B: a member's words folded into a carry-on waiting for room,
/// then the thread archived: nothing is queued on an archived thread, and
/// their words are never lost. Brought back, the hub's words go, theirs
/// wait as theirs, held (nothing runs them by itself), until their next
/// message runs them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_kept_on_archive_are_queued_once_it_is_brought_back() {
    let scratch = Scratch::new("recovery-archive-kept");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "30000"), ("PILL_HUB_NO_NODE_MS", "30000"), ("PILL_HUB_GHOST_TURN_MS", "30000")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (node, first, first_id, holder, printer) = steered_while_waiting_on_a_printer(&hub, &mut client, &node_id, &key).await;
    client.done("thread.archive", json!({ "thread": first }));
    let row = wait("archived", WITHIN, || {
        let (row, _) = client.thread(&first);
        (row["state"] == "archived").then_some(row)
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (row_now, _) = client.thread(&first);
    assert!(row_now["queued"].to_string().contains("And count the links too"), "their words are never lost on archive: {row} then {row_now}");

    client.done("thread.unarchive", json!({ "thread": first }));
    kept_as_theirs(&mut client, &first, "And count the links too");
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    // Its node comes back (the archive let the printer's wait go, so giving
    // it back asks for no turn): the node's reconcile looks at the thread
    // again, and the hold holds.
    node.close().await;
    let mut node = node_of(&hub, &node_id, &key, Some(std::slice::from_ref(&thread_id(&holder)))).await;
    no_turn_for(&mut node, &first_id, Duration::from_secs(2)).await;
    assert_ne!(client.thread(&first).0["state"], "running", "nothing runs them by itself");

    // Their next message: someone acted, and their words run, as theirs.
    client.done("thread.send", json!({ "thread": first, "text": "Now ship it" }));
    let turn = node
        .until("their words", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == first_id => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(turn.message.text.contains("And count the links too") && !turn.message.text.contains(PICKUP), "{:?}", turn.message.text);
    assert!(!matches!(turn.message.from, MessageFrom::System { .. }), "the member's words, never the hub's: {:?}", turn.message.from);
    node.close().await;
}

// ------------------------------------------- Track C: C6 fast reconnect

/// The hub's watches as they are by default: a turn its node shows nothing
/// of is looked at after two minutes, and a node is away after two
/// minutes. A pickup that waited for either would take that long.
fn production_watches(more: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut env = vec![("PILL_HUB_GHOST_TURN_MS", "120000"), ("PILL_HUB_NODE_AWAY_MS", "120000")];
    env.extend_from_slice(more);
    env_with(&env)
}

/// No turn of `thread` is handed to `node` for `quiet`: `why` says what
/// must not be picked up.
async fn no_pickup_for(node: &mut StandIn, thread: &ThreadId, quiet: Duration, why: &str) {
    let until = Instant::now() + quiet;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if &turn.thread == thread => panic!("{why}: {:?}", turn.message.text),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// A turn running on `node`, cut under it (`cut`), and its carry-on handed
/// to the node, never begun: the node goes down with it (a hard kill, the
/// carry-on kept as handed on disk), and the hub with it. The thread, its
/// record id and the turn that was cut.
async fn carry_on_handed_then_down(hub: &mut HubProcess, client: &mut Client, node_id: &str, key: &str, cut: TurnMark) -> (String, ThreadId, Value) {
    let mut node = node_of(hub, node_id, key, None).await;
    let (thread, tid, first) = started_thread(client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    // Handed to the node, which goes down before it begins it.
    let handed = pickup_for(&mut node, &tid).await;
    assert_eq!(handed.message.text, PICKUP);
    node.close().await;
    hub.stop();
    hub.start_again();
    (thread, tid, first)
}

/// Track C C6: hub and node restart right after the hub cut a turn and
/// handed its carry-on to a node that went down before it began it. The
/// node comes back saying nothing is live: the carry-on is handed again at
/// once, never after the two minutes a turn its node shows nothing of is
/// watched for, and runs to its end, with no notice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_handed_before_a_restart_is_handed_again_as_soon_as_its_node_is_back() {
    let scratch = Scratch::new("recovery-c6-fast");
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (thread, tid, first) = carry_on_handed_then_down(&mut hub, &mut client, &node_id, &key, cut()).await;
    let mut client = hub.client();

    let began = Instant::now();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    let took = began.elapsed();
    assert!(took < Duration::from_secs(15), "handed again only after {took:?}");
    eprintln!("the carry-on was handed again {took:?} after its node dialled back");
    node.applied(&pickup.id).await;
    let second = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &second), "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// Track C C6, what is never handed again at once: a node that says the
/// thread is live (it runs it: nothing is sent twice), and a node that
/// says nothing of what is live (an older node: its watch waits as it did).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_is_not_handed_again_at_once_to_a_node_that_runs_it_or_says_nothing_of_what_is_live() {
    let scratch = Scratch::new("recovery-c6-live");
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (_, tid, _) = carry_on_handed_then_down(&mut hub, &mut client, &node_id, &key, cut()).await;

    let mut node = node_of(&hub, &node_id, &key, Some(std::slice::from_ref(&tid))).await;
    no_pickup_for(&mut node, &tid, Duration::from_secs(3), "a carry-on its node says it runs was handed again").await;
    node.close().await;

    let mut node = node_of(&hub, &node_id, &key, None).await;
    no_pickup_for(&mut node, &tid, Duration::from_secs(3), "a node that says nothing of what is live was handed the carry-on again at once").await;
    node.close().await;
}

/// Track C C6 within the guards: a node that comes back without the turn
/// again and again with no progress (a boot loop) stops having it handed
/// again, with one note; a turn a member stopped is never handed again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_handed_before_a_restart_keeps_the_boot_loop_cap_and_a_stop() {
    let scratch = Scratch::new("recovery-c6-guards");
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[("PILL_HUB_MAX_CRASH_RESUMES", "1")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    // Cut once (its one pickup), handed, and back without it again with no
    // progress since: spent.
    let (thread, tid, _) = carry_on_handed_then_down(&mut hub, &mut client, &node_id, &key, cut()).await;
    let mut client = hub.client();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_pickup_for(&mut node, &tid, Duration::from_secs(3), "a boot loop past its cap was handed again").await;
    let said = wait("the boot loop's note", WITHIN, || Some(notices(&mut client)).filter(|said| said.contains("stopped picking up by itself")));
    assert!(said.contains(&thread) || said.contains("Count the files"), "{said}");
    node.close().await;
    hub.stop();

    // Stopped by a member after its carry-on was handed, then down.
    let scratch = Scratch::new("recovery-c6-stopped");
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    running_on(&mut node, &tid, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut()))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    pickup_for(&mut node, &tid).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let order = node
        .until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == tid => Some(order.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&order).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    no_pickup_for(&mut node, &tid, Duration::from_secs(3), "a stopped turn was handed again").await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["last_turn"]["how"], "completed", "{row}");
    node.close().await;
}

// ------------------------------------------- Track C Step 4: P1-1, P2-1

/// The end a node writes for a turn it cut as the hub stopped it.
fn stopped_by_the_hub() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("the hub stopped the node: the hub is stopping".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None }
}

/// Track C P1-1: a stop's cut that a node replays to a hub started since
/// (it was cut as an earlier hub stopped it) holds nothing back: this hub
/// never stopped the node. The turn's carry-on is handed at once, and a
/// message to another thread on the node starts there as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stops_cut_replayed_to_a_later_hub_never_holds_its_node_back() {
    let scratch = Scratch::new("recovery-c6-replayed-stop");
    // One pickup with no progress at most: a cut counted twice would spend
    // it, and say so.
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[("PILL_HUB_MAX_CRASH_RESUMES", "1")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();

    // Back, still running it; then its cut as the earlier hub stopped it.
    let mut node = node_of(&hub, &node_id, &key, Some(std::slice::from_ref(&tid))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, stopped_by_the_hub()))).await;
    node.until("the replayed cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let began = Instant::now();
    let pickup = pickup_for(&mut node, &tid).await;
    assert!(began.elapsed() < Duration::from_secs(5), "the carry-on was held back {:?}", began.elapsed());
    node.applied(&pickup.id).await;
    // The picked-up turn runs to its end: the cut, whichever way it was read
    // first (the node's welcome or its end told), ends nothing of it.
    let second = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &second), "{row}");
    let said = notices(&mut client);
    assert!(!said.contains("stopped picking up by itself"), "the cut was counted twice: {said}");
    asked_and_told_nothing(&mut client, &thread);

    // Another thread's message reaches the node as ever.
    let (other, other_tid, _) = started_thread(&mut client, &mut node, json!({}), "Count the folders").await;
    assert_ne!(other_tid, tid);
    let (row, _) = client.thread(&other);
    assert_eq!(row["state"], "running", "{row}");
    let log = hub.log_tail();
    assert!(!log.contains("is closing under the hub's stop"), "a replayed stop held its node back: {log}");
    node.close().await;
}

/// Track C P1-1: as this hub stops its own machine's node, nothing is
/// handed to it: the cut it sends back keeps its carry-on on disk, never
/// handed to a node closing under it, and the hub that comes back hands it
/// at once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_stopping_its_own_node_hands_nothing_to_it_and_the_turn_is_picked_up_once_back() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("recovery-c6-own-stop");
    // This machine's node: a process that only waits. The stand-in below
    // speaks for it, under its id and key.
    let sleeper = scratch.dir.join("sleeper.sh");
    std::fs::write(&sleeper, "#!/bin/sh\nexec sleep 600\n").expect("the sleeper");
    std::fs::set_permissions(&sleeper, std::fs::Permissions::from_mode(0o755)).expect("the sleeper, runnable");
    let sleeper: &'static str = Box::leak(sleeper.to_str().expect("a path").to_owned().into_boxed_str());
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[("PILL_HUB_LOCAL_NODE", sleeper)]));
    let mut client = hub.client();
    client.harness("a-harness");
    let folder = hub.data.join("local-node");
    let (node_id, key) = wait("this machine's node, paired", WITHIN, || {
        let id = std::fs::read_to_string(folder.join("id")).ok()?;
        let key = std::fs::read_to_string(folder.join("key")).ok()?;
        Some((id.trim().to_owned(), key.trim().to_owned()))
    });
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, first) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;

    // The hub stops: its node hears it, cuts the turn, and is handed
    // nothing more before its connection ends.
    let cut_tid = tid.clone();
    let stand_in = tokio::spawn(async move {
        node.until("the hub's stop", |frame| matches!(frame, HubFrame::StopNode(_)).then_some(())).await;
        node.send(&NodeFrame::Entry(mark_piece(&cut_tid, 3, stopped_by_the_hub()))).await;
        node.until("the cut, acknowledged", |frame| acked(frame, &cut_tid, 3)).await;
        no_pickup_for(&mut node, &cut_tid, Duration::from_millis(1_500), "a carry-on was handed to a node closing under the hub's own stop").await;
        node.close().await;
    });
    hub.stop();
    stand_in.await.expect("the stand-in node");
    let log = hub.log_tail();
    assert!(log.contains("is closing under the hub's stop"), "the withheld hand-over is said: {log}");
    hub.start_again();
    let mut client = hub.client();

    let began = Instant::now();
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    let pickup = pickup_for(&mut node, &tid).await;
    assert!(began.elapsed() < Duration::from_secs(15), "picked up only after {:?}", began.elapsed());
    node.applied(&pickup.id).await;
    let second = running_turn(&mut client, &thread, Some(&first));
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &second), "{row}");
    asked_and_told_nothing(&mut client, &thread);
    node.close().await;
}

/// Track C P2-1: a carry-on handed before a hub-only restart that its node
/// ran to its end while the hub was away. Back, the node says nothing is
/// live, then sends what it wrote (its start, its end): the turn ends as
/// completed, with no crash counted (one more would pass the cap of one
/// and say so), no carry-on handed again, and no notice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_ran_while_the_hub_was_away_counts_no_crash() {
    let scratch = Scratch::new("recovery-c6-ran-away");
    let mut hub = HubProcess::start(&scratch.dir, &production_watches(&[("PILL_HUB_MAX_CRASH_RESUMES", "1")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut()))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let handed = pickup_for(&mut node, &tid).await;
    node.applied(&handed.id).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();

    // Back with nothing live: what it ran meanwhile comes after its welcome.
    let mut node = node_of(&hub, &node_id, &key, Some(&[])).await;
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    // Past the short grace a carry-on back without its node is watched for.
    no_pickup_for(&mut node, &tid, Duration::from_secs(7), "a carry-on its node ran while the hub was away was handed again").await;
    let said = notices(&mut client);
    assert!(!said.contains("stopped picking up by itself"), "a crash was counted: {said}");
    asked_and_told_nothing(&mut client, &thread);
    let log = hub.log_tail();
    assert!(!log.contains("is handed again after a restart"), "{log}");
    assert!(!log.contains("never began a turn for it"), "{log}");
    node.close().await;
}

/// Step 3 Minor #2: a cut turn's carry-on whose start a stop of the hub's
/// own cut short while its files were copied (no member or agent asked for
/// it) failed at nothing: no notice says it could not start, it is never
/// refused, and the carry-on is handed again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_the_hubs_own_stop_cut_short_is_handed_again_with_no_notice() {
    let scratch = Scratch::new("recovery-carry-on-stopped-here");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({}), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut()))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let handed = pickup_for(&mut node, &tid).await;
    // Its start, cut short by a stop nobody asked for.
    node.send(&NodeFrame::Applied(pill_proto::wire::Applied {
        id: handed.id.clone(),
        ok: false,
        error: Some(pill_proto::wire::STOPPED_BEFORE_BEGAN.into()),
        stopped: true,
        rotated: false,
    }))
    .await;
    let again = tokio::time::timeout(WITHIN, pickup_for(&mut node, &tid)).await.expect("the carry-on, handed again");
    assert_eq!(again.message.id, handed.message.id, "the same carry-on");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 4, true, ended(TurnOutcome::Completed)).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    let notices = client.get("rows", json!({ "kind": "notice" }));
    let refused = notices.as_array().unwrap().iter().filter(|n| n["row"]["text"].as_str().is_some_and(|t| t.contains("could not start"))).count();
    assert_eq!(refused, 0, "no notice says it could not start: {notices}");
    node.close().await;
}

/// What a member queues behind a running turn that is then cut.
const QUEUED_BEHIND: &str = "And count the links too";

/// What a wake of the thread's says as it is queued: a line of the hub's.
const WAKE: &str = "Your wake";

/// A turn running on the laptop, with `behind` queued after it if given, cut
/// as the laptop stays away, and kept to take up once it is back: the
/// thread, its record id and the turn that was cut.
async fn cut_with_behind(hub: &HubProcess, client: &mut Client, node_id: &str, key: &str, behind: Option<&str>) -> (String, ThreadId, Value) {
    let mut node = node_of(hub, node_id, key, None).await;
    let pinned = json!({ "target": format!("node:{node_id}") });
    let (thread, tid, first) = started_thread(client, &mut node, pinned, "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    if let Some(behind) = behind {
        client.done("thread.send", json!({ "thread": thread, "text": behind }));
    }
    node.close().await;
    // Said once the cut turn is kept on disk to be taken up.
    wait("the cut turn, kept to take up", WITHIN, || hub.log_text().contains("it is picked up again once its node is back").then_some(()));
    (thread, tid, first)
}

/// A line of the hub's own (a wake) is queued, another machine connects,
/// the routing changes, and the stale sweep looks a few times: what waits
/// behind the cut turn `first` waits still, `head` first.
async fn waits_through_another_machine(hub: &HubProcess, client: &mut Client, desk: (&str, &str), thread: &str, tid: &ThreadId, first: &Value, head: &str) {
    client.done("wake.set", json!({ "target": { "kind": "thread", "thread": thread }, "due_at": now_ms() + 200 }));
    wait("the hub's line, queued", WITHIN, || client.thread(thread).0["queued"].to_string().contains("wake:").then_some(()));
    let mut desk = node_of(hub, desk.0, desk.1, Some(&[])).await;
    client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    no_pickup_for(&mut desk, tid, Duration::from_millis(3_000), "a thread pinned to the laptop ran elsewhere").await;
    let (row, _) = client.thread(thread);
    assert!(row["state"] != "running" && row["state"] != "queued", "a turn ran ahead of the carry-on: {row}");
    assert_eq!(&row["last_turn"]["turn"], first, "no turn since the cut one: {row}");
    assert!(row["queued"][0]["text"].as_str().is_some_and(|text| text.contains(head)), "still first in its queue: {row}");
    desk.close().await;
}

/// The laptop back: the cut turn is picked up first, and only then what
/// waited behind it, `head` first and the hub's line with it or after.
async fn picked_up_then(hub: &HubProcess, client: &mut Client, node_id: &str, key: &str, thread: &str, tid: &ThreadId, head: &str) {
    let mut node = node_of(hub, node_id, key, Some(&[])).await;
    let pickup = turn_for(&mut node, tid).await;
    assert_eq!(pickup.message.text, PICKUP, "its carry-on goes first");
    node.applied(&pickup.id).await;
    let next = shown(&mut node, tid, 3, true, ended(TurnOutcome::Completed)).await;
    let turn = turn_for(&mut node, tid).await;
    assert!(turn.message.text.contains(head), "then what waited: {}", turn.message.text);
    node.applied(&turn.id).await;
    let next = shown(&mut node, tid, next, true, ended(TurnOutcome::Completed)).await;
    if !turn.message.text.contains(WAKE) {
        let turn = turn_for(&mut node, tid).await;
        assert!(turn.message.text.contains(WAKE), "then the hub's line: {}", turn.message.text);
        node.applied(&turn.id).await;
        shown(&mut node, tid, next, true, ended(TurnOutcome::Completed)).await;
    }
    not_running(client, thread);
    asked_and_told_nothing(client, thread);
    node.close().await;
}

/// itm_01MAGYV6SD4JS6JMZHR72BA256: a message queued while a turn runs on a
/// machine that then stays away never runs ahead of that turn's carry-on:
/// not as another machine connects, the routing changes or a line of the
/// hub's is queued. Its own machine back, the cut turn is picked up first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_queued_mid_turn_never_runs_ahead_of_the_turn_its_machine_cut() {
    let scratch = Scratch::new("recovery-cut-queued");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (desk_id, desk_key) = hub.pair("the desktop");
    let (thread, tid, first) = cut_with_behind(&hub, &mut client, &node_id, &key, Some(QUEUED_BEHIND)).await;
    waits_through_another_machine(&hub, &mut client, (&desk_id, &desk_key), &thread, &tid, &first, QUEUED_BEHIND).await;
    picked_up_then(&hub, &mut client, &node_id, &key, &thread, &tid, QUEUED_BEHIND).await;
}

/// The same across a hub restart: its look at every thread never sends off
/// what waits behind the cut turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_restart_never_runs_what_waits_ahead_of_a_turn_cut_on_a_machine() {
    let scratch = Scratch::new("recovery-cut-queued-restart");
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (desk_id, desk_key) = hub.pair("the desktop");
    let (thread, tid, first) = cut_with_behind(&hub, &mut client, &node_id, &key, Some(QUEUED_BEHIND)).await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    waits_through_another_machine(&hub, &mut client, (&desk_id, &desk_key), &thread, &tid, &first, QUEUED_BEHIND).await;
    picked_up_then(&hub, &mut client, &node_id, &key, &thread, &tid, QUEUED_BEHIND).await;
}

/// The same with nothing queued as the turn was cut: a line of the hub's
/// that comes while its machine is away waits for the carry-on too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_line_queued_after_the_cut_never_runs_ahead_of_the_turn_its_machine_cut() {
    let scratch = Scratch::new("recovery-cut-empty-hub-line");
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (desk_id, desk_key) = hub.pair("the desktop");
    let (thread, tid, first) = cut_with_behind(&hub, &mut client, &node_id, &key, None).await;
    waits_through_another_machine(&hub, &mut client, (&desk_id, &desk_key), &thread, &tid, &first, WAKE).await;
    picked_up_then(&hub, &mut client, &node_id, &key, &thread, &tid, WAKE).await;
}

/// The hub, the laptop and the desktop paired with it, for a thread moved
/// off the machine that cut its turn.
fn two_machines(name: &str) -> (Scratch, HubProcess, Client, (String, String), (String, String)) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &env_with(&[("PILL_HUB_NODE_AWAY_MS", "800")]));
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, desk) = (hub.pair("the laptop"), hub.pair("the desktop"));
    (scratch, hub, client, laptop, desk)
}

/// A line of the hub's own (a wake) queued in `thread`.
fn hub_line_in(client: &mut Client, thread: &str) {
    client.done("wake.set", json!({ "target": { "kind": "thread", "thread": thread }, "due_at": now_ms() + 200 }));
}

/// #57861 (case A): a hub's line held behind a turn its machine cut, the
/// thread then moved to a machine that is there: nothing takes the cut turn
/// up there, so the line runs there at once, never held for the machine it
/// left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_line_held_behind_a_cut_turn_runs_on_the_machine_its_thread_moves_to() {
    let (_scratch, hub, mut client, laptop, desk) = two_machines("recovery-cut-moved-machine");
    let (thread, tid, _) = cut_with_behind(&hub, &mut client, &laptop.0, &laptop.1, None).await;
    let mut there = node_of(&hub, &desk.0, &desk.1, Some(&[])).await;
    hub_line_in(&mut client, &thread);
    wait("the hub's line, queued", WITHIN, || client.thread(&thread).0["queued"].to_string().contains("wake:").then_some(()));
    no_pickup_for(&mut there, &tid, Duration::from_millis(1_500), "held for the laptop until it is moved").await;
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{}", desk.0) }));
    let turn = turn_for(&mut there, &tid).await;
    assert!(turn.message.text.contains(WAKE), "the line, run where it moved: {}", turn.message.text);
    there.close().await;
}

/// #57861 (case B): a thread moved while its turn runs, a message queued,
/// then the machine it leaves goes away: the message runs where it moved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_queued_in_a_thread_moved_mid_turn_runs_there_as_its_old_machine_goes() {
    let (_scratch, hub, mut client, laptop, desk) = two_machines("recovery-moved-then-cut");
    let mut there = node_of(&hub, &desk.0, &desk.1, Some(&[])).await;
    let mut node = node_of(&hub, &laptop.0, &laptop.1, None).await;
    let (thread, tid, _) = started_thread(&mut client, &mut node, json!({ "target": format!("node:{}", laptop.0) }), "Count the files").await;
    running_on(&mut node, &tid, 1).await;
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{}", desk.0) }));
    client.done("thread.send", json!({ "thread": thread, "text": QUEUED_BEHIND }));
    node.close().await;
    let turn = turn_for(&mut there, &tid).await;
    assert!(turn.message.text.contains(QUEUED_BEHIND), "their message, run where it moved: {}", turn.message.text);
    there.close().await;
}

/// A thread moved off the machine that cut its turn, and back once that
/// machine was back and passed it over: nothing looks at the cut turn
/// again, so a line of the hub's runs rather than wait for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moved_away_and_back_is_not_held_for_a_machine_already_back() {
    let (_scratch, hub, mut client, laptop, desk) = two_machines("recovery-cut-moved-back");
    let (thread, tid, _) = cut_with_behind(&hub, &mut client, &laptop.0, &laptop.1, None).await;
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{}", desk.0) }));
    let mut node = node_of(&hub, &laptop.0, &laptop.1, Some(&[])).await;
    no_pickup_for(&mut node, &tid, Duration::from_millis(1_500), "a thread moved to the desktop was picked up here").await;
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{}", laptop.0) }));
    hub_line_in(&mut client, &thread);
    let turn = turn_for(&mut node, &tid).await;
    assert!(turn.message.text.contains(WAKE), "the line runs: {}", turn.message.text);
    node.close().await;
}

/// Step 3 Minor #3: a member's stop of a turn whose files are still
/// copying is taken by its node (its order done), and the hub restarts
/// before the start's own answer comes: stopped before it began. Only the
/// stop kept on disk with the thread says a member asked for it
/// (`ThreadView::user_stopped_turn`), and that is enough: the start
/// settles as the member's stop (its message leaves the queue and never
/// runs, no notice says it could not start), never as one the hub's own
/// stop cut short, whose message would run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_stop_taken_before_a_hub_restart_settles_the_stopped_start_after_it() {
    let scratch = Scratch::new("recovery-stopped-start-across-restart");
    // The hub's own watches left out of the way: only the start's answer
    // settles the turn here.
    let quiet = [("PILL_HUB_NODE_AWAY_MS", "60000"), ("PILL_HUB_NO_NODE_MS", "60000"), ("PILL_HUB_GHOST_TURN_MS", "60000")];
    let mut hub = HubProcess::start(&scratch.dir, &env_with(&quiet));
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    // Handed, never answered: its files still copy.
    let start = turn_for(&mut node, &tid).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = node
        .until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == tid => Some(order.id.clone()),
            _ => None,
        })
        .await;
    // The stop taken (its order done), then the hub restarts before the
    // node says how the start ended. Away before the hub's look at the
    // stopped turn could end it.
    node.applied(&stop).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();

    // The same process back on a new line, still copying: it answers the
    // start as stopped before it began, the stop's order being done.
    let mut node = node_of(&hub, &node_id, &key, None).await;
    let until = Instant::now() + Duration::from_secs(3);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if turn.id == start.id => break,
            Ok(HubFrame::StartTurn(turn)) if turn.thread == tid => panic!("a turn was sent where none may go: {} ({})", turn.message.text, turn.id),
            Ok(HubFrame::Interrupt(order)) if order.id == stop => panic!("the stop was kept as an order across the restart: only the stop on disk may say so"),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    node.send(&NodeFrame::Applied(pill_proto::wire::Applied {
        id: start.id.clone(),
        ok: false,
        error: Some(pill_proto::wire::STOPPED_BEFORE_BEGAN.into()),
        stopped: true,
        rotated: false,
    }))
    .await;
    let row = wait("the stopped turn's end", WITHIN, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running" && row["last_turn"].is_object()).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "ended as the member stopped it: {row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "the stopped message left the queue: {row}");
    // Never run again, as a start the hub's own stop cut short would be.
    no_turn_for(&mut node, &tid, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "{row}");
    let notices = client.get("rows", json!({ "kind": "notice" }));
    let refused = notices.as_array().unwrap().iter().filter(|n| n["row"]["text"].as_str().is_some_and(|t| t.contains("could not start"))).count();
    assert_eq!(refused, 0, "no notice says it could not start: {notices}");
    node.close().await;
}
