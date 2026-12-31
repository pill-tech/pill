//! A thread whose making failed on its node in one turn is made afresh in
//! the next (`itm_01MA7VN8B3D77JSTJ155XPVVQR`), with a stand-in node that
//! keeps the frames it has done as a real node's inbox does: a frame id it
//! has done is never done again, only answered as it was.
//!
//! Its first turn's `CreateThread` failed (a repository `git init`ed with
//! no commit yet: `fatal: invalid reference: HEAD`). Made under an id named
//! for its message alone, every later turn of the same queued message was
//! handed that id again, answered with the old failure, and failed with it
//! for good, however long ago the repository got its commit. Named for its
//! turn, the next turn's making is a frame the node has never seen: it is
//! made, and its turn runs.
//!
//! Run with `cargo test -p pill-hub --test resumes create_thread_retry::`.

use std::collections::HashMap;
use std::time::Duration;

use crate::common::*;
use pill_proto::wire::{Applied, CreateThread, HubFrame, NodeFrame, StartTurn, TurnOutcome};
use serde_json::json;

const WITHIN: Duration = Duration::from_secs(20);

/// A node's inbox: what each frame id it has done was answered with.
#[derive(Default)]
struct Inbox(HashMap<String, (bool, Option<String>)>);

impl Inbox {
    /// Answers `id` as it was answered before, if it was; else as `fresh`
    /// says, kept for next time. True when it was done before.
    async fn answer(&mut self, node: &mut StandIn, id: &str, fresh: (bool, Option<String>)) -> bool {
        let seen = self.0.contains_key(id);
        let (ok, error) = self.0.entry(id.to_owned()).or_insert(fresh).clone();
        node.send(&NodeFrame::Applied(Applied { id: id.to_owned(), ok, error, stopped: false, rotated: false })).await;
        seen
    }
}

/// The thread's making and its turn, as the hub hands them for one turn.
async fn made_then_turn(node: &mut StandIn) -> (CreateThread, StartTurn) {
    let mut made = None;
    let turn = tokio::time::timeout(
        WITHIN,
        node.until("a turn", |frame| match frame {
            HubFrame::CreateThread(create) => {
                made = Some(create.clone());
                // Answered by hand below, never by the stand-in.
                Some(None)
            }
            HubFrame::StartTurn(turn) => Some(Some(turn.clone())),
            _ => None,
        }),
    );
    let first = turn.await.expect("a frame in time");
    let turn = match first {
        Some(turn) => turn,
        None => tokio::time::timeout(
            WITHIN,
            node.until("its turn", |frame| match frame {
                HubFrame::StartTurn(turn) => Some(turn.clone()),
                _ => None,
            }),
        )
        .await
        .expect("its turn in time"),
    };
    (made.expect("the thread is made before its turn"), turn)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_its_node_could_not_make_is_made_afresh_in_its_next_turn() {
    let scratch = Scratch::new("create-thread-retry");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Plan the project", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let mut inbox = Inbox::default();
    let unborn = "a worktree for /work/plan: fatal: invalid reference: HEAD".to_owned();

    // Turn 1: the repository has no commit yet, so the node cannot make
    // the thread, and then has no thread to run the turn in.
    client.done("thread.send", json!({ "thread": thread, "text": "Restock the plan" }));
    let (create1, turn1) = made_then_turn(&mut node).await;
    assert_eq!(create1.thread, tid);
    assert!(!inbox.answer(&mut node, &create1.id, (false, Some(unborn.clone()))).await);
    assert!(!inbox.answer(&mut node, &turn1.id, (false, Some(format!("this node has no thread {tid}")))).await);
    let failed = wait("the first turn, failed", WITHIN, || {
        let (row, _) = client.thread(&thread);
        (row["last_turn"]["how"] == "failed" && row["state"] != "running").then_some(row)
    });
    let reason = failed["last_turn"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("the thread could not be created") && reason.contains("invalid reference: HEAD"), "{failed}");

    // The repository gets its commit; the queued message is tried again
    // (a member's next message lifts the refusal): a new turn, for the same
    // message at the head of the queue.
    client.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    let (create2, turn2) = made_then_turn(&mut node).await;
    assert_eq!(turn2.message.id, turn1.message.id, "the same queued message, tried again");
    assert_ne!(turn2.id, turn1.id, "in a turn of its own");
    assert_ne!(create2.id, create1.id, "its making is named for its turn too, so its node makes it afresh");
    assert!(create2.id.starts_with(&format!("create:{tid}:")), "{}", create2.id);
    assert!(!inbox.answer(&mut node, &create2.id, (true, None)).await, "a frame its node never did");
    assert!(!inbox.answer(&mut node, &turn2.id, (true, None)).await);

    // And the turn runs to its end, never failed with the first turn's
    // reason. (The message behind it may start its own turn at once: only
    // the end of this one is looked at.)
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    let done = wait("the second turn, completed", WITHIN, || {
        let (row, _) = client.thread(&thread);
        (row["last_turn"]["how"] == "completed").then_some(row)
    });
    assert!(!done["last_turn"]["reason"].as_str().unwrap_or_default().contains("could not be created"), "{done}");
}
