//! An answered ask wakes the thread that asked, end to end (owner report on
//! the board, #48): a thread outside any project, asleep, with an ask that
//! does not block it, a required choice and an optional one. The member
//! answers the required part: the hub starts a turn of that thread, told
//! the answer by its option's label. The optional part answered later
//! starts another, told only that part.
//!
//! Run with `cargo test -p pill-hub --test asks ask_wakes::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{Applied, HubFrame, NodeFrame, StartTurn, Steer, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(30);

async fn turn_of(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn of the thread that asked", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

fn choice(id: &str, question: &str, labels: [&str; 2], required: bool) -> serde_json::Value {
    json!({
        "id": id,
        "kind": "choice",
        "question": question,
        "required": required,
        "options": [
            { "id": "a", "label": labels[0], "consequence": "The first." },
            { "id": "b", "label": labels[1], "consequence": "The second." }
        ]
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_wakes_an_asleep_thread_and_a_late_optional_answer_wakes_it_again() {
    let scratch = Scratch::new("ask-wakes");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;

    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let raised = client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": "Which projects, and what next?",
            "blocking": false,
            "parts": [
                choice("projects", "Which projects this week?", ["Cobalt", "Harbor"], true),
                choice("next_actions", "What comes next?", ["Ship the beta", "Write the notes"], false)
            ]
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();
    assert_eq!(client.ask_row(&ask)["project"], serde_json::Value::Null, "outside any project");

    // The required part: the ask is answered, and the asleep thread wakes.
    client.done("ask.answer", json!({ "ask": ask, "part": "projects", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    let woke = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&woke.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "told by its label: {said}");
    assert!(!said.contains("Ship the beta") && !said.contains("Write the notes"), "the open optional part is not told: {said}");
    node.applied(&woke.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&thread, 1, SOON);

    // The optional part, answered after: told on its own, in a new turn.
    client.done("ask.answer", json!({ "ask": ask, "part": "next_actions", "value": { "kind": "chosen", "options": ["b"] }, "through": "the app" }));
    let late = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&late.message).unwrap();
    assert!(said.contains("answered more of your ask") && said.contains("Write the notes"), "{said}");
    assert!(!said.contains("Cobalt"), "the part told before is not told again: {said}");
}

/// B67: an answer reaches a thread whose turn runs at once, steered into
/// that turn as the hub's own and durable (`ephemeral: Some(false)`). When
/// the node can no longer take it (its turn was gone), it is not lost: it
/// goes into the thread's next turn, and the member is not told of a late
/// message they never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_is_steered_into_a_running_turn_and_a_refused_one_starts_the_next() {
    let scratch = Scratch::new("ask-steers");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;

    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let raised = client.done(
        "ask.raise",
        json!({ "thread": thread, "title": "Which projects?", "blocking": false, "parts": [choice("projects", "Which projects this week?", ["Cobalt", "Harbor"], true)] }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();

    // The member starts a turn; it runs.
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;

    // The answer: steered into the running turn, not queued behind it.
    client.done("ask.answer", json!({ "ask": ask, "part": "projects", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    let steer: Steer = tokio::time::timeout(
        QUICK,
        node.until("the answer, steered", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id => Some(steer.clone()),
            HubFrame::StartTurn(turn) if turn.thread == id => panic!("a turn was started instead: {}", turn.message.text),
            _ => None,
        }),
    )
    .await
    .expect("a steer in time");
    assert_eq!(steer.ephemeral, Some(false), "an answer outlives its turn");
    assert_eq!(steer.message.from, MessageFrom::Thread { thread: id.clone() }, "from the hub");
    assert!(steer.message.text.contains("answered your ask") && steer.message.text.contains("Cobalt"), "{}", steer.message.text);
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running");
    assert_eq!(row["queued"], json!([]), "nothing waits for the turn: {row}");

    // The node could not take it: its turn was gone. The turn ends.
    node.send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn has ended".into()), stopped: false, rotated: false })).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    // The answer starts the next turn.
    let next = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
    node.applied(&next.id).await;
    let notices = client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(!notices.contains("did not reach it"), "the member is not told of the hub's own: {notices}");
}

/// Runs a turn's start on the stand-in and waits for the hub to have it.
async fn begun(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
}

/// No steer for `thread` reaches the node for a while.
async fn no_steer(node: &mut StandIn, thread: &ThreadId, within: Duration) {
    let seen = tokio::time::timeout(
        within,
        node.until("no steer", |frame| match frame {
            HubFrame::Steer(steer) if &steer.thread == thread => Some(steer.message.text.clone()),
            _ => None,
        }),
    )
    .await;
    assert!(seen.is_err(), "a steer reached the node: {seen:?}");
}

fn queued_texts(client: &mut Client, thread: &str) -> Vec<(String, String)> {
    let (row, _) = client.thread(thread);
    row["queued"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap_or_default().to_owned(), m["text"].as_str().unwrap_or_default().to_owned()))
        .collect()
}

fn raise_choice(client: &mut Client, thread: &str, title: &str, blocking: bool) -> String {
    let raised = client.done(
        "ask.raise",
        json!({ "thread": thread, "title": title, "blocking": blocking, "parts": [choice("projects", "Which projects this week?", ["Cobalt", "Harbor"], true)] }),
    );
    raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned()
}

fn answer_a(client: &mut Client, ask: &str) {
    client.done("ask.answer", json!({ "ask": ask, "part": "projects", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
}

/// B67: while a turn is held after a limit, nothing runs on its node: an
/// answer is not steered there (it would start a turn against the limit),
/// and goes with the message the turn is run again with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_during_a_limit_hold_goes_with_the_turn_run_again() {
    let scratch = Scratch::new("ask-held");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "3000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    let limited = pill_proto::wire::TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, limited))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &id, 2)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "held");

    answer_a(&mut client, &ask);
    no_steer(&mut node, &id, Duration::from_millis(1_500)).await;
    let again = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&again.message).unwrap();
    assert!(said.contains("Plan the week"), "the turn is run again with its own message: {said}");
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "with the answer: {said}");
}

/// B67: a node from before `durable_steer` drops the hub's own steers at a
/// stop, so it is never sent a durable one: the answer waits in the
/// thread's queue and its next turn takes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_from_before_durable_steers_is_never_sent_one() {
    let scratch = Scratch::new("ask-old-node");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let mut node = match StandIn::hello_full(&hub.address(), &node_id, &node_key, None, false, &[]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;

    answer_a(&mut client, &ask);
    no_steer(&mut node, &id, Duration::from_millis(1_500)).await;
    let waiting = queued_texts(&mut client, &thread);
    assert!(waiting.iter().any(|(id, text)| id.starts_with("folded-") && text.contains("answered your ask")), "{waiting:?}");
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    let next = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
}

/// B67: what did not reach its turn is kept in the record, never only in
/// the hub's memory: an answer handed back while its thread then waits on
/// an ask of its own outlives a restart of the hub, and runs once the
/// thread may run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handed_back_answer_outlives_a_restart_while_its_thread_is_blocked() {
    let scratch = Scratch::new("ask-folded");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;

    // The answer to the first ask is steered; the node hands it back.
    answer_a(&mut client, &ask);
    let steer: Steer = tokio::time::timeout(
        QUICK,
        node.until("the answer, steered", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id => Some(steer.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a steer in time");
    node.send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn has ended".into()), stopped: false, rotated: false })).await;
    let waiting = wait("the answer, queued", QUICK, || {
        let waiting = queued_texts(&mut client, &thread);
        waiting.iter().any(|(id, text)| id.starts_with("folded-") && text.contains("answered your ask")).then_some(waiting)
    });
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    // The turn raises an ask that blocks the thread, and ends: nothing runs.
    let blocking = raise_choice(&mut client, &thread, "May I send it?", true);
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &id, 2)).await;
    client.at_rest(&thread, 1, SOON);

    // The hub restarts: the answer is still queued.
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    assert!(queued_texts(&mut client, &thread).iter().any(|(id, text)| id.starts_with("folded-") && text.contains("Cobalt")));
    // The block clears: the next turn takes the answer.
    answer_a(&mut client, &blocking);
    let next = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
}

/// B67: a member's steer that did not reach its turn waits in the queue as
/// the member's own, so its turn waits for a person.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_steer_handed_back_waits_as_the_members_own() {
    let scratch = Scratch::new("member-folded");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    client.done("thread.steer", json!({ "thread": thread, "text": "Use March" }));
    let steer: Steer = node
        .until("the member's steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert_eq!(steer.ephemeral, Some(false));
    node.send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn has ended".into()), stopped: false, rotated: false })).await;
    let row = wait("the steer, queued", QUICK, || {
        let (row, _) = client.thread(&thread);
        row["queued"].as_array().unwrap().iter().any(|m| m["text"] == "Use March").then_some(row)
    });
    let folded = row["queued"].as_array().unwrap().iter().find(|m| m["text"] == "Use March").unwrap().clone();
    assert_eq!(folded["by"]["kind"], "member", "{folded}");
    let notices = client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(notices.contains("did not reach it"), "the member is told: {notices}");
}

/// The next frame for `thread` that is a steer, a stop or a turn.
async fn next_for(node: &mut StandIn, thread: &ThreadId, what: &str) -> HubFrame {
    tokio::time::timeout(
        QUICK,
        node.until(what, |frame| match frame {
            HubFrame::Steer(steer) if &steer.thread == thread => Some(frame.clone()),
            HubFrame::Interrupt(stop) if &stop.thread == thread => Some(frame.clone()),
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(frame.clone()),
            _ => None,
        }),
    )
    .await
    .unwrap_or_else(|_| panic!("{what} in time"))
}

/// B67 (Review 2, P1-A): a turn held after a limit and then stopped never
/// runs again; the answer kept for it is queued for the thread's next turn
/// (never left kept, unsent, where it would hold back every steer and stop
/// after it), and the next turn's steers and stops reach the node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_kept_through_a_stopped_hold_is_queued_and_later_orders_go_out() {
    let scratch = Scratch::new("ask-held-stop");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "600000"), ("PILL_HUB_RETRY_LEAST_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    let limited = pill_proto::wire::TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, limited))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &id, 2)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "held");
    answer_a(&mut client, &ask);
    no_steer(&mut node, &id, Duration::from_millis(1_000)).await;

    // The member stops the held turn: the answer waits in the queue and
    // its turn takes it.
    client.done("thread.interrupt", json!({ "thread": thread }));
    let next = turn_of(&mut node, &id).await;
    assert!(next.message.id.starts_with("folded-"), "queued as folded: {}", next.message.id);
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
    begun(&mut node, &id, &next, 3).await;

    // Nothing kept holds back what is sent into the new turn.
    client.done("thread.steer", json!({ "thread": thread, "text": "Use March" }));
    match next_for(&mut node, &id, "the member's steer").await {
        HubFrame::Steer(steer) => assert_eq!(steer.message.text, "Use March"),
        other => panic!("not the steer: {other:?}"),
    }
    client.done("thread.interrupt", json!({ "thread": thread }));
    assert!(matches!(next_for(&mut node, &id, "the stop").await, HubFrame::Interrupt(_)));
}

/// B67 follow-up (P2-1): a member's message sent while a turn is held after
/// a limit waits behind the answer kept for that turn once the turn is
/// stopped: the next turn takes the answer, the one after it the member's
/// message, as when a turn ends or is run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_kept_through_a_stopped_hold_goes_ahead_of_a_message_sent_during_the_hold() {
    let scratch = Scratch::new("ask-held-stop-order");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "600000"), ("PILL_HUB_RETRY_LEAST_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    let limited = pill_proto::wire::TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, limited))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &id, 2)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "held");
    answer_a(&mut client, &ask);
    no_steer(&mut node, &id, Duration::from_millis(1_000)).await;
    // The member writes again while the turn waits out its limit.
    client.done("thread.send", json!({ "thread": thread, "text": "Use March" }));
    wait("the member's message, queued", QUICK, || queued_texts(&mut client, &thread).iter().any(|(_, text)| text == "Use March").then_some(()));

    // The member stops the held turn: the answer goes first.
    client.done("thread.interrupt", json!({ "thread": thread }));
    let next = turn_of(&mut node, &id).await;
    assert!(next.message.id.starts_with("folded-"), "the answer first, not the member's next message: {} {:?}", next.message.id, next.message.text);
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
    begun(&mut node, &id, &next, 3).await;
    // Once the node took the answer, only the member's message waits.
    let waiting = wait("only the member's message, waiting", QUICK, || {
        let waiting = queued_texts(&mut client, &thread);
        (!waiting.iter().any(|(id, _)| id.starts_with("folded-"))).then_some(waiting)
    });
    assert_eq!(waiting.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>(), ["Use March"], "{waiting:?}");
    node.send(&NodeFrame::Entry(mark_piece(&id, 4, ended(TurnOutcome::Completed)))).await;
    let after = turn_of(&mut node, &id).await;
    assert_eq!(after.message.text, "Use March");
}

/// B67 follow-up (P2-2, Step 4 P2-A): a stop of a first turn still waiting
/// for its node ends it in the hub: nothing runs to be stopped and nothing
/// would send a kept stop. Its message leaves the queue for good; the
/// member's next message, queued behind it, stays and runs next once the
/// node is there, and that turn's steers and stops go out, none held back
/// behind the stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_of_a_first_turn_never_handed_ends_it_and_later_orders_go_out() {
    let scratch = Scratch::new("stop-never-handed");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    wait("the turn, running in the record", QUICK, || (client.thread(&thread).0["state"] == "running").then_some(()));
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the month" }));
    wait("both messages, queued", QUICK, || (queued_texts(&mut client, &thread).len() == 2).then_some(()));

    // Only the stopped turn's own message leaves the queue.
    client.done("thread.interrupt", json!({ "thread": thread }));
    let waiting = wait("the stopped turn's message, gone", QUICK, || {
        let waiting = queued_texts(&mut client, &thread);
        (!waiting.iter().any(|(_, text)| text == "Plan the week")).then_some(waiting)
    });
    assert_eq!(waiting.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>(), ["Plan the month"], "the next message stays: {waiting:?}");

    // The node comes: the stopped message never runs, the next one does.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let turn = turn_of(&mut node, &id).await;
    assert_eq!(turn.message.text, "Plan the month");
    begun(&mut node, &id, &turn, 1).await;
    client.done("thread.steer", json!({ "thread": thread, "text": "Use March" }));
    match next_for(&mut node, &id, "the member's steer").await {
        HubFrame::Steer(steer) => assert_eq!(steer.message.text, "Use March"),
        other => panic!("not the steer: {other:?}"),
    }
    client.done("thread.interrupt", json!({ "thread": thread }));
    assert!(matches!(next_for(&mut node, &id, "the stop").await, HubFrame::Interrupt(_)));
}

/// A thread that ran on its machine once, sent "Plan the month" while that
/// machine is away: its turn runs in the record and waits for the machine.
struct WaitsForItsMachine {
    hub: HubProcess,
    client: Client,
    node_id: String,
    node_key: String,
    thread: String,
    id: ThreadId,
    turn: String,
    _scratch: Scratch,
}

async fn waits_for_its_away_machine(name: &str) -> WaitsForItsMachine {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NODE_AWAY_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&thread, 1, QUICK);
    node.close().await;
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));

    client.done("thread.send", json!({ "thread": thread, "text": "Plan the month" }));
    let turn = wait("the turn, running in the record", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] == "running").then(|| row["turn"].as_str().unwrap_or_default().to_owned())
    });
    WaitsForItsMachine { hub, client, node_id, node_key, thread, id, turn, _scratch: scratch }
}

/// The same for a thread its machine holds already, away as the turn was to
/// be handed: nothing of the turn is there to be stopped, so it ends at
/// once, and the machine coming back runs the next message, never it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_of_a_turn_waiting_for_its_away_machine_ends_it_and_it_never_runs() {
    let WaitsForItsMachine { hub, mut client, node_id, node_key, thread, id, turn, _scratch } = waits_for_its_away_machine("stop-machine-away").await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("the turn's end, its machine still away", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!((row["last_turn"]["turn"].as_str(), row["last_turn"]["how"].as_str()), (Some(turn.as_str()), Some("interrupted")), "{row}");
    assert!(queued_texts(&mut client, &thread).is_empty(), "its message left the queue: {row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Plan the year" }));
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &node_key, &[]).await;
    assert_eq!(turn_of(&mut node, &id).await.message.text, "Plan the year");
}

/// The same with the stop kept on disk as the hub went down, not dealt with:
/// the hub that starts again, its machine back at once, ends the turn by it.
/// The machine is never handed the turn, and runs the next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_kept_across_a_restart_ends_a_turn_its_machine_was_never_handed() {
    let WaitsForItsMachine { mut hub, client, node_id, node_key, thread, id, turn, _scratch } = waits_for_its_away_machine("stop-machine-restart").await;
    drop(client);
    hub.stop();
    let orders = rusqlite::Connection::open(hub.data.join("transcripts.db")).unwrap();
    orders
        .execute(
            "INSERT INTO pending_node_order (frame_id, thread, turn, kind, order_id) VALUES (?1, ?2, ?3, 'interrupt', 'stop-kept')",
            rusqlite::params![format!("interrupt:{thread}:stop-kept"), thread, turn],
        )
        .unwrap();
    drop(orders);
    hub.start_again();

    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &node_key, &[]).await;
    let mut client = hub.client();
    let row = wait("the turn's end by the kept stop", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!((row["last_turn"]["turn"].as_str(), row["last_turn"]["how"].as_str()), (Some(turn.as_str()), Some("interrupted")), "{row}");
    assert!(queued_texts(&mut client, &thread).is_empty(), "its message left the queue: {row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Plan the year" }));
    assert_eq!(turn_of(&mut node, &id).await.message.text, "Plan the year", "the stopped turn is never handed out");
}

/// Its away machine turned off instead: the turn that waits for it ends,
/// but nobody stopped its message, which stays queued and runs once a
/// machine may take it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_turned_off_while_a_turn_waits_for_it_keeps_the_turns_message() {
    let WaitsForItsMachine { hub, mut client, node_id, node_key, thread, id, turn, _scratch } = waits_for_its_away_machine("off-machine-away").await;
    client.done("node.turn_off", json!({ "node": node_id }));
    let row = wait("the turn's end, its machine turned off", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["last_turn"]["turn"].as_str() == Some(turn.as_str())).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    let waiting = queued_texts(&mut client, &thread);
    assert_eq!(waiting.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>(), ["Plan the month"], "deleted with its machine: {row}");

    client.done("node.resume", json!({ "node": node_id }));
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &node_key, &[]).await;
    assert_eq!(turn_of(&mut node, &id).await.message.text, "Plan the month");
}

/// B67 (Review 2, P1-B): a held answer whose turn was cut comes back from
/// the node only after the turn's carry-on was handed out: it is queued for
/// the next turn, never added to a carry-on already gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_handed_back_after_the_carry_on_went_reaches_the_next_turn() {
    let scratch = Scratch::new("ask-cut-carry");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NODE_AWAY_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    answer_a(&mut client, &ask);
    let held = match next_for(&mut node, &id, "the answer, steered").await {
        HubFrame::Steer(steer) => steer,
        other => panic!("not a steer: {other:?}"),
    };
    // The node goes down holding it, and comes back without the turn.
    node.close().await;
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &node_key, &[]).await;
    let (mut carry_on, mut again) = (None, None);
    while carry_on.is_none() || again.is_none() {
        match next_for(&mut node, &id, "the carry-on and the steer again").await {
            HubFrame::StartTurn(turn) => carry_on = Some(turn),
            HubFrame::Steer(steer) if steer.id == held.id => again = Some(steer),
            _ => {}
        }
    }
    let carry_on = carry_on.unwrap();
    assert!(!serde_json::to_string(&carry_on.message).unwrap().contains("Cobalt"), "a steer sent out is never folded into the carry-on");
    // The node hands it back after the carry-on went out.
    node.send(&NodeFrame::Applied(Applied { id: held.id.clone(), ok: false, error: Some("the turn it was sent into was cut".into()), stopped: false, rotated: false })).await;
    let waiting = wait("the answer, queued", QUICK, || {
        let waiting = queued_texts(&mut client, &thread);
        waiting.iter().any(|(id, text)| id.starts_with("folded-") && text.contains("Cobalt")).then_some(waiting)
    });
    assert_eq!(waiting.iter().filter(|(_, text)| text.contains("Cobalt")).count(), 1, "{waiting:?}");
    begun(&mut node, &id, &carry_on, 2).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 3, ended(TurnOutcome::Completed)))).await;
    let next = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
}

/// B67 (Review 2, P2-A): an answer for a first turn still waiting for its
/// node is queued behind that turn's own message, never ahead of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_while_the_first_turn_waits_for_its_node_goes_behind_its_message() {
    let scratch = Scratch::new("ask-no-node");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    wait("the turn, running in the record", QUICK, || (client.thread(&thread).0["state"] == "running").then_some(()));
    answer_a(&mut client, &ask);
    let waiting = wait("the answer, queued", QUICK, || {
        let waiting = queued_texts(&mut client, &thread);
        waiting.iter().any(|(id, _)| id.starts_with("folded-")).then_some(waiting)
    });
    assert_eq!(waiting.len(), 2, "{waiting:?}");
    assert_eq!(waiting[0].1, "Plan the week", "the turn's own message first: {waiting:?}");
    assert!(waiting[1].0.starts_with("folded-") && waiting[1].1.contains("Cobalt"), "{waiting:?}");

    // The node comes: the turn takes its own message, then the next the answer.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let first = turn_of(&mut node, &id).await;
    assert_eq!(first.message.text, "Plan the week");
    begun(&mut node, &id, &first, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    let next = turn_of(&mut node, &id).await;
    let said = serde_json::to_string(&next.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Cobalt"), "{said}");
}

/// B67 (Review 2, P2-B): the hub restarts while a held answer waits for its
/// node's word, and the turn ends meanwhile. When the node is back the hub
/// sends the steer again under its frame: the node's answer says whether it
/// arrived. Handed back, it is folded into a later turn once; delivered, it
/// is never given again.
async fn a_held_answer_outlives_a_hub_restart(delivered: bool) {
    let scratch = Scratch::new(if delivered { "ask-restart-ok" } else { "ask-restart-missed" });
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NODE_AWAY_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let ask = raise_choice(&mut client, &thread, "Which projects?", false);
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    begun(&mut node, &id, &first, 1).await;
    answer_a(&mut client, &ask);
    let held = match next_for(&mut node, &id, "the answer, steered").await {
        HubFrame::Steer(steer) => steer,
        other => panic!("not a steer: {other:?}"),
    };
    // The hub goes down; the turn ends on the node meanwhile.
    drop(node);
    hub.stop();
    hub.start_again();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &node_key, &[]).await;
    let mut client = hub.client();
    // Every turn from here runs to its end at once; the steer, sent again,
    // is answered as the node did it. They come in either order, and under
    // load seconds apart, so nothing is skipped to wait for an ack, and a
    // quiet moment is the end only once all that is due has come: the steer,
    // the cut turn's carry-on and, handed back, the answer in a turn.
    let due = usize::from(!delivered);
    let (mut seq, mut turns, mut told) = (2, 0, 0);
    let mut answered = false;
    let deadline = std::time::Instant::now() + SOON;
    while std::time::Instant::now() < deadline {
        let frame = match tokio::time::timeout(Duration::from_secs(3), node.until("a frame", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id => Some(frame.clone()),
            HubFrame::StartTurn(turn) if turn.thread == id => Some(frame.clone()),
            _ => None,
        }))
        .await
        {
            Ok(frame) => frame,
            Err(_) if answered && turns > 0 && told >= due => break,
            Err(_) => continue,
        };
        match frame {
            HubFrame::Steer(steer) => {
                assert_eq!(steer.id, held.id, "the same frame, sent again");
                node.send(&NodeFrame::Applied(Applied { id: steer.id, ok: delivered, error: (!delivered).then(|| "the turn it was sent into has ended".into()), stopped: false, rotated: false })).await;
                answered = true;
            }
            HubFrame::StartTurn(turn) => {
                turns += 1;
                if serde_json::to_string(&turn.message).unwrap().contains("Cobalt") {
                    told += 1;
                }
                node.applied(&turn.id).await;
                node.send(&NodeFrame::Entry(mark_piece(&id, seq, started()))).await;
                node.send(&NodeFrame::Entry(mark_piece(&id, seq + 1, ended(TurnOutcome::Completed)))).await;
                seq += 2;
            }
            _ => {}
        }
    }
    assert!(answered, "the steer was sent again");
    assert!(turns > 0, "the cut turn was carried on");
    assert_eq!(told, due, "handed back: told once; delivered: never again");
    // Nor is it left to be told later. Told from the queue, its entry leaves
    // once the hub has noted that the node took its turn, which under load
    // may come after the quiet that ended the wait. Nothing is taken from
    // the node here, so a second copy would stay queued and be seen.
    let left = |client: &mut Client| queued_texts(client, &thread).into_iter().filter(|(_, text)| text.contains("Cobalt")).collect::<Vec<_>>();
    if delivered {
        let waiting = left(&mut client);
        assert!(waiting.is_empty(), "delivered, yet queued: {waiting:?}");
    } else {
        wait("the told answer, out of the queue", SOON, || left(&mut client).is_empty().then_some(()));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_answer_missed_while_the_hub_was_down_is_folded_once() {
    a_held_answer_outlives_a_hub_restart(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_answer_delivered_while_the_hub_was_down_is_not_given_again() {
    a_held_answer_outlives_a_hub_restart(true).await;
}

/// A node that reads system messages (`system_message`) is told an ask's
/// answer as the system's, with its summary, steered in or, once its turn
/// was gone, in the next turn it starts; the member's own message stays
/// his. A node from before is told it as from the thread itself
/// ([`an_answer_is_steered_into_a_running_turn_and_a_refused_one_starts_the_next`]).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_reads_system_messages_is_told_an_answer_as_the_systems() {
    let scratch = Scratch::new("ask-system-message");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let features = ["durable_steer", pill_proto::wire::SYSTEM_MESSAGE_FEATURE];
    let mut node = match StandIn::hello_full(&hub.address(), &node_id, &node_key, None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let thread = client.created("thread.create", json!({ "title": "Weekly plan", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let raised = client.done(
        "ask.raise",
        json!({ "thread": thread, "title": "Which projects?", "blocking": false, "parts": [choice("projects", "Which projects this week?", ["Cobalt", "Harbor"], true)] }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();

    client.done("thread.send", json!({ "thread": thread, "text": "Plan the week" }));
    let first = turn_of(&mut node, &id).await;
    assert!(matches!(first.message.from, MessageFrom::Member { .. }), "the member's own: {:?}", first.message.from);
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;

    client.done("ask.answer", json!({ "ask": ask, "part": "projects", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    let steer: Steer = tokio::time::timeout(
        QUICK,
        node.until("the answer, steered", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id => Some(steer.clone()),
            HubFrame::StartTurn(turn) if turn.thread == id => panic!("a turn was started instead: {}", turn.message.text),
            _ => None,
        }),
    )
    .await
    .expect("a steer in time");
    assert_eq!(steer.ephemeral, Some(false), "an answer outlives its turn");
    assert_eq!(steer.message.from, MessageFrom::System { summary: Some("Ask was answered".into()) });
    assert!(steer.message.from.is_hubs_own(&id));
    let wire = serde_json::to_string(&steer.message).unwrap();
    assert!(wire.contains(r#""from":{"kind":"system","summary":"Ask was answered"}"#), "{wire}");

    // Its turn was gone: the answer starts the next turn, still the
    // system's.
    node.send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn has ended".into()), stopped: false, rotated: false })).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    let next = turn_of(&mut node, &id).await;
    assert!(next.message.text.contains("answered your ask") && next.message.text.contains("Cobalt"), "{}", next.message.text);
    assert!(matches!(next.message.from, MessageFrom::System { summary: Some(_) }), "{:?}", next.message.from);
    node.applied(&next.id).await;
}
