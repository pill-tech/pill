//! Work left on a machine its thread has moved off starts nothing in that
//! thread's name (`itm_01MAZCWXQ0K0NWDS01WQR8RE3F`): the record would take
//! the run for one started where the thread is now. The old machine is given
//! leave neither for a new helper nor for a task of one it still holds, nor
//! for one that waited in the queue as the thread moved; the machine the
//! thread moved to is. A thread between machines is run by none, a restarted
//! hub included, and one the hub knows no machine of is asked for as ever.
//! No piece of its transcript a machine sends makes such a thread its own.
//! Nor is the old machine told yes for a run in one it holds the token of,
//! which needs no leave (`itm_01MAZMEX3WDN3EEVVMPP63CD32`).
//!
//! Run with `cargo test -p pill-hub --test nodes helper_asker_moved::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::transcripts::{Host, Meta};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{AskerCheck, HelperFrame, HubFrame, NodeFrame, TurnOutcome};
use pill_proto::{IdGen, MemberId, NodeId, Thread, ThreadId};
use serde_json::{json, Value};

const MAC_KEY: &str = "the-key-the-mac-was-given-here";
const STUDIO_KEY: &str = "the-key-the-studio-was-given-here";
const NOT_HERE: &str = "the thread that asked does not run on this machine now";
const LIVES_ELSEWHERE: &str = "that thread lives on another machine";
const WITHIN: Duration = Duration::from_secs(20);

struct World {
    _scratch: Scratch,
    clock: Arc<ManualClock>,
    owner: MemberId,
    hub: Hub,
    member: Client,
    project: String,
    mac: (NodeId, StandIn),
    studio: (NodeId, StandIn),
    ids: IdGen,
}

/// What a machine was told of a run it asked for.
#[derive(Debug, PartialEq)]
enum Told {
    Leave,
    Refused(String),
    Waits,
}

fn no_leave() -> Told {
    Told::Refused(NOT_HERE.to_owned())
}

async fn line(hub: &Hub, node: &NodeId, key: &str) -> StandIn {
    let (line, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node.as_str(), key).await;
    said_connected(hub, node).await;
    line
}

fn member_of(hub: &Hub, owner: &MemberId) -> Client {
    Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }))
}

/// `node` asks, in `parent`'s name, for a run in `helper`.
async fn asks(node: &mut StandIn, parent: &ThreadId, helper: &ThreadId, at: i64) -> Told {
    let asked = HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Looks it up".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None };
    node.send(&NodeFrame::Helper(asked)).await;
    told(node, helper).await
}

/// `node`, holding the token of `helper`, asks whether `parent` still runs on
/// it: why not, if so.
/// Its `at` is no run's: what the hub wrote under one of those the record
/// would take for that run's own again, and drop.
async fn checks(node: &mut StandIn, parent: &ThreadId, helper: &ThreadId, id: &str) -> Result<(), String> {
    node.send(&NodeFrame::AskerCheck(AskerCheck { id: id.to_owned(), thread: helper.clone(), parent: parent.clone(), at: 90, in_vm: Some(false) })).await;
    node.until("whether it may ask", |frame| match frame {
        HubFrame::AskerChecked(said) if said.id == id => Some(if said.ok { Ok(()) } else { Err(said.reason.clone()) }),
        _ => None,
    })
    .await
}

async fn told(node: &mut StandIn, helper: &ThreadId) -> Told {
    node.until("what it is told of the run", |frame| match frame {
        HubFrame::HelperGranted(given) if &given.helper == helper => Some(Told::Leave),
        HubFrame::HelperRefused(no) if &no.helper == helper => Some(Told::Refused(no.reason.clone())),
        HubFrame::HelperQueued(waits) if &waits.helper == helper => Some(Told::Waits),
        _ => None,
    })
    .await
}

impl World {
    async fn start(name: &str) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(1_900_000_000_000));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let mut member = member_of(&hub, &owner);
        member.harness("a-harness");
        let mut ids = IdGen::new();
        let (mac, studio): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        for (id, name, key) in [(&mac, "Mac", MAC_KEY), (&studio, "Studio", STUDIO_KEY)] {
            member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(key) }));
        }
        let project = member.created("project.create", json!({ "name": "Site" }));
        let on_mac = line(&hub, &mac, MAC_KEY).await;
        let on_studio = line(&hub, &studio, STUDIO_KEY).await;
        World { _scratch: scratch, clock, owner, hub, member, project, mac: (mac, on_mac), studio: (studio, on_studio), ids }
    }

    fn thread(&mut self, title: &str, more: Value) -> ThreadId {
        let mut args = json!({ "title": title, "project": self.project, "harness": "a-harness" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        thread_id(&self.member.created("thread.create", args))
    }

    fn new_id(&mut self) -> ThreadId {
        self.ids.id(now_ms())
    }

    async fn row(&self, thread: &ThreadId) -> Option<Thread> {
        self.hub.settle().await;
        let id = thread.clone();
        self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap()
    }

    /// How the record has each of `threads`, but for how far its transcript is:
    /// the hub brings a running turn's row up to that on a timer of its own.
    async fn stand(&self, threads: &[&ThreadId]) -> Vec<Thread> {
        let mut rows = Vec::new();
        for thread in threads {
            let row = self.row(thread).await.unwrap();
            rows.push(Thread { last_seq: 0, last_line: String::new(), last_at: None, context: None, rev: row.created_rev, ..row });
        }
        rows
    }

    /// `with` laid over the record's `row` of `table`, behind the hub's back.
    async fn patch(&self, table: &str, id: &str, with: &Value) {
        self.hub.settle().await;
        let raw = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(raw.execute(&format!("UPDATE {table} SET body = json_patch(body, ?1) WHERE id = ?2"), [with.to_string().as_str(), id]).unwrap(), 1, "{table} {id}");
    }

    /// The Mac sends pieces of `thread`, and none is taken as its own.
    async fn pieces_not_the_macs(&mut self, thread: &ThreadId, seqs: &[u64]) {
        for seq in seqs {
            let before = self.hub.transcripts.tally().foreign;
            self.mac.1.send(&NodeFrame::Entry(text_piece(thread, *seq, 90 + seq, false, "Left over."))).await;
            let transcripts = &self.hub.transcripts;
            wait("the piece, turned away", WITHIN, || (transcripts.tally().foreign > before).then_some(()));
            assert_eq!(self.lives_on(thread), None, "piece {seq} makes it nobody's");
        }
    }

    fn lives_on(&self, thread: &ThreadId) -> Option<NodeId> {
        self.hub.transcripts.view(thread).and_then(|view| view.node)
    }

    /// A turn of `thread` begun on the Mac, or on the studio.
    async fn begins(&mut self, thread: &ThreadId, on_studio: bool) {
        let (id, node) = if on_studio { &mut self.studio } else { &mut self.mac };
        self.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{id}") }));
        self.member.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
        let turn = node.until("its turn", |frame| if let HubFrame::StartTurn(turn) = frame { (&turn.thread == thread).then(|| turn.id.clone()) } else { None }).await;
        node.applied(&turn).await;
        let seq = self.hub.transcripts.view(thread).map_or(0, |view| view.last_seq) + 1;
        node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        node.until("its start, acknowledged", |frame| acked(frame, thread, seq)).await;
        assert_eq!(self.hub.transcripts.view(thread).and_then(|view| view.node).as_ref(), Some(&*id), "the premise: it runs there");
    }

    /// The turn open in `thread` on the Mac ends.
    async fn ends_on_mac(&mut self, thread: &ThreadId) {
        let seq = self.hub.transcripts.view(thread).unwrap().last_seq + 1;
        self.mac.1.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        self.mac.1.until("its end, acknowledged", |frame| acked(frame, thread, seq)).await;
        let member = &mut self.member;
        wait("it, at rest", WITHIN, || (member.thread(thread.as_str()).0["state"] != "running").then_some(()));
    }

    /// `helper`, a helper of `parent`'s, run on the Mac once and at rest.
    async fn helped_on_mac(&mut self, parent: &ThreadId) -> ThreadId {
        let helper = self.thread("Looks it up", json!({ "parent": { "thread": parent, "as": "helper" } }));
        assert_eq!(asks(&mut self.mac.1, parent, &helper, 1).await, Told::Leave, "from where its parent runs");
        self.mac.1.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
        self.mac.1.until("its start, acknowledged", |frame| acked(frame, &helper, 1)).await;
        self.ends_on_mac(&helper).await;
        assert_eq!(self.lives_on(&helper), Some(self.mac.0.clone()), "the premise: held on the Mac");
        helper
    }

    /// The hub stopped and started again on what it kept, both machines back.
    async fn restart(self) -> World {
        let World { _scratch, clock, owner, hub, member, project, mac, studio, ids } = self;
        let config = Config::clone(&hub.config);
        drop(member);
        mac.1.close().await;
        studio.1.close().await;
        hub.stop().await;
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let member = member_of(&hub, &owner);
        let on_mac = line(&hub, &mac.0, MAC_KEY).await;
        let on_studio = line(&hub, &studio.0, STUDIO_KEY).await;
        World { _scratch, clock, owner, hub, member, project, mac: (mac.0, on_mac), studio: (studio.0, on_studio), ids }
    }
}

/// The Mac's leftover work asks once the thread runs on the studio: refused
/// for a new helper and for one the Mac still holds, nothing written of
/// either. The studio is given leave for a helper of the same thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_its_thread_left_starts_no_helper_and_gives_none_a_task() {
    let mut w = World::start("asker-moved").await;
    let parent = w.thread("Leads", json!({}));
    w.begins(&parent, false).await;
    let helper = w.helped_on_mac(&parent).await;
    // At rest on the Mac it is the Mac's still, its next turn's target or not.
    w.ends_on_mac(&parent).await;
    w.member.done("thread.set_target", json!({ "thread": parent, "target": format!("node:{}", w.studio.0) }));
    let early = w.thread("Asked for at rest", json!({ "parent": { "thread": parent, "as": "helper" } }));
    assert_eq!(asks(&mut w.mac.1, &parent, &early, 2).await, Told::Leave, "it has not moved yet");

    w.begins(&parent, true).await;
    let before = w.row(&helper).await.unwrap();
    let new = w.new_id();
    assert_eq!(asks(&mut w.mac.1, &parent, &new, 3).await, no_leave(), "a new helper");
    assert_eq!(w.row(&new).await, None, "no row is made of it");
    assert_eq!(asks(&mut w.mac.1, &parent, &helper, 4).await, no_leave(), "a task of one the Mac holds");
    let after = w.row(&helper).await.unwrap();
    assert_eq!((after.rev, after.state), (before.rev, before.state), "nothing is written of it: {after:?}");
    assert_eq!(w.lives_on(&new), None);

    // Where the thread runs now, one is started as ever.
    let there = w.thread("Asked for from the studio", json!({ "parent": { "thread": parent, "as": "helper" } }));
    assert_eq!(asks(&mut w.studio.1, &parent, &there, 5).await, Told::Leave);
    assert_eq!(w.lives_on(&there), Some(w.studio.0.clone()));

    // And a hub started again holds each to the same.
    let mut w = w.restart().await;
    assert_eq!(w.lives_on(&parent), Some(w.studio.0.clone()), "the premise: kept");
    assert_eq!(asks(&mut w.mac.1, &parent, &helper, 6).await, no_leave(), "after a restart");
    let again = w.thread("Asked for after a restart", json!({ "parent": { "thread": parent, "as": "helper" } }));
    assert_eq!(asks(&mut w.studio.1, &parent, &again, 7).await, Told::Leave);
    w.hub.stop().await;
}

/// The Mac holds the token of a helper at work, or just at rest, and asks for a
/// run in it with no leave of its own: told yes while the thread that asks runs
/// there, and no once it runs on the studio, a restarted hub included. Nothing
/// is written of the helper, queued or stopped, whatever is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_its_thread_left_is_told_no_for_a_helper_it_holds_the_token_of() {
    let mut w = World::start("asker-moved-warm").await;
    let parent = w.thread("Leads", json!({}));
    w.begins(&parent, false).await;
    let resting = w.helped_on_mac(&parent).await;
    let running = w.thread("At work", json!({ "parent": { "thread": parent, "as": "helper" } }));
    assert_eq!(asks(&mut w.mac.1, &parent, &running, 1).await, Told::Leave);
    w.mac.1.send(&NodeFrame::Entry(mark_piece(&running, 1, started()))).await;
    w.mac.1.until("its start, acknowledged", |frame| acked(frame, &running, 1)).await;
    // One the thread that asks does not help, asked by any at the Mac.
    let beside = w.thread("Beside it", json!({}));
    w.begins(&beside, false).await;

    let all = [&resting, &running, &beside];
    let before = w.stand(&all).await;
    for helper in all {
        assert_eq!(checks(&mut w.mac.1, &parent, helper, &format!("stays:{helper}")).await, Ok(()));
    }
    assert_eq!(w.stand(&all).await, before, "nothing is written of a yes");
    // One the record has not is no thread a token could be held of.
    let unknown = w.new_id();
    assert_eq!(checks(&mut w.mac.1, &parent, &unknown, "unknown").await, Err("that thread is not one the hub knows".to_owned()));
    assert_eq!((w.row(&unknown).await, w.lives_on(&unknown)), (None, None), "nothing is made of it");
    // The studio runs neither.
    assert_eq!(checks(&mut w.studio.1, &parent, &running, "elsewhere").await, Err(NOT_HERE.to_owned()));

    w.ends_on_mac(&parent).await;
    w.begins(&parent, true).await;
    let before = w.stand(&all).await;
    for helper in all {
        assert_eq!(checks(&mut w.mac.1, &parent, helper, &format!("moved:{helper}")).await, Err(NOT_HERE.to_owned()));
    }
    // Asked for by a thread the Mac does run, each may go on as before.
    assert_eq!(checks(&mut w.mac.1, &beside, &running, "beside").await, Ok(()));
    // Where the thread runs now, what the Mac holds is not the studio's.
    assert_eq!(checks(&mut w.studio.1, &parent, &running, "from the studio").await, Err(LIVES_ELSEWHERE.to_owned()));
    assert_eq!(w.stand(&all).await, before, "nor of a no");

    let mut w = w.restart().await;
    assert_eq!(checks(&mut w.mac.1, &parent, &running, "restarted").await, Err(NOT_HERE.to_owned()));
    // Between machines, none runs it.
    w.hub.transcripts.set(&parent, Meta::NoNode);
    assert_eq!(checks(&mut w.mac.1, &parent, &running, "nowhere").await, Err(NOT_HERE.to_owned()));
    assert_eq!(checks(&mut w.studio.1, &parent, &running, "nowhere").await, Err(NOT_HERE.to_owned()));

    // Nor is a yes said for one whose row cannot be read.
    assert_eq!(checks(&mut w.mac.1, &beside, &resting, "read").await, Ok(()), "the premise");
    w.patch("r_thread", resting.as_str(), &json!({ "title": 7 })).await;
    let unread = checks(&mut w.mac.1, &beside, &resting, "unread").await.expect_err("it could not be read");
    // Said as the thread is looked for, before leave is weighed, which reads it too.
    assert!(unread.starts_with("the thread asked for could not be read: "), "{unread}");
    w.hub.stop().await;
}

/// A task waits in the queue as the thread that asked moves: let in after,
/// the machine that asked is refused, and the helper's turn ends failed.
/// Asked by a thread that stays, it is given leave.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_that_waited_as_its_asker_moved_is_given_no_leave() {
    for moves in [false, true] {
        let mut w = World::start(&format!("asker-moved-queued-{moves}")).await;
        let parent = w.thread("Leads", json!({}));
        w.begins(&parent, false).await;
        let helper = w.helped_on_mac(&parent).await;
        w.member.done("project.pause", json!({ "project": w.project, "reason": "On hold" }));
        assert_eq!(asks(&mut w.mac.1, &parent, &helper, 2).await, Told::Waits);
        if moves {
            // Noted on the studio, as its next turn placed there notes it.
            w.hub.transcripts.set(&parent, Meta::Node(w.studio.0.clone()));
        }
        w.member.done("project.resume", json!({ "project": w.project }));
        let said = told(&mut w.mac.1, &helper).await;
        if moves {
            assert_eq!(said, no_leave());
            let member = &mut w.member;
            let row = wait("the helper, its turn over", WITHIN, || Some(member.thread(helper.as_str()).0).filter(|row| row["state"] != "running" && row["last_turn"]["how"] == "failed"));
            assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        } else {
            assert_eq!(said, Told::Leave, "its asker never moved");
        }
        w.hub.stop().await;
    }
}

/// A thread noted on no machine: one that moved off the Mac (into a sandbox
/// gone since) is run by none, a restarted hub included. One that never ran
/// is asked for as ever, by any machine, or by the one its row names alone;
/// nor by a machine where its row says it lives in a sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_between_machines_is_run_by_none_and_one_never_placed_by_any() {
    let mut w = World::start("asker-nowhere").await;
    let parent = w.thread("Leads", json!({}));
    w.begins(&parent, false).await;
    let helper = w.helped_on_mac(&parent).await;
    w.ends_on_mac(&parent).await;
    let rested = serde_json::to_value(w.row(&parent).await.unwrap()).unwrap();
    w.hub.transcripts.set(&parent, Meta::NoNode);
    let view = w.hub.transcripts.view(&parent).unwrap();
    assert_eq!((view.runner(), view.last_host), (None, Some(Host::Node(w.mac.0.clone()))), "the premise: it last ran on the Mac, and lives nowhere");
    let new = w.new_id();
    assert_eq!(asks(&mut w.mac.1, &parent, &new, 2).await, no_leave(), "a new helper");
    assert_eq!(asks(&mut w.mac.1, &parent, &helper, 3).await, no_leave(), "a task");
    // Nor does the Mac take it up again by a piece of it: one sent again, or
    // the next.
    let next = w.hub.transcripts.view(&parent).unwrap().last_seq + 1;
    w.pieces_not_the_macs(&parent, &[1, next]).await;
    assert_eq!(asks(&mut w.mac.1, &parent, &new, 4).await, no_leave(), "a new helper, its pieces sent first");
    assert_eq!(asks(&mut w.mac.1, &parent, &helper, 5).await, no_leave(), "a task, its pieces sent first");
    w.hub.transcripts.flush().await;
    let mut w = w.restart().await;
    assert_eq!(asks(&mut w.mac.1, &parent, &helper, 6).await, no_leave(), "after a restart");
    w.pieces_not_the_macs(&parent, &[1, next]).await;
    assert_eq!(asks(&mut w.mac.1, &parent, &helper, 7).await, no_leave(), "after a restart, its pieces sent first");

    // Never placed: its row names the Mac, the studio, a sandbox, nothing.
    // Each is at rest from a turn just over, as only such a thread, or one
    // running, may hand over: where it runs is all that is left to refuse.
    let provider: String = "sbx_01JD0000000000000000000001".into();
    let cases = [(json!({ "node": w.mac.0 }), true), (json!({ "node": w.studio.0 }), false), (json!({ "node": null, "sandbox_provider": provider }), false), (json!({}), true)];
    for (n, (mut names, leave)) in cases.into_iter().enumerate() {
        for kept in ["state", "last_turn"] {
            names[kept] = rested[kept].clone();
        }
        let unplaced = w.thread(&format!("Never placed {n}"), json!({}));
        let helps = w.thread(&format!("Helps {n}"), json!({ "parent": { "thread": unplaced, "as": "helper" } }));
        w.patch("r_thread", unplaced.as_str(), &names).await;
        let said = asks(&mut w.mac.1, &unplaced, &helps, 5).await;
        assert_eq!(said, if leave { Told::Leave } else { no_leave() }, "its row says {names}");
        // The piece that begins it makes the Mac its machine only where the
        // Mac may ask for it.
        if leave {
            w.mac.1.send(&NodeFrame::Entry(text_piece(&unplaced, 1, 1, false, "Begun."))).await;
            w.mac.1.until("its first piece, acknowledged", |frame| acked(frame, &unplaced, 1)).await;
            assert_eq!(w.lives_on(&unplaced), Some(w.mac.0.clone()));
        } else {
            let shown = w.member.thread(unplaced.as_str()).0["node"].clone();
            assert_eq!(shown, names["node"], "the premise: shown where its row says");
            w.pieces_not_the_macs(&unplaced, &[1, 2]).await;
            assert!(w.hub.transcripts.view(&unplaced).is_none(), "nothing is kept of it");
            assert_eq!(w.member.thread(unplaced.as_str()).0["node"], shown, "shown there still");
            assert_eq!(asks(&mut w.mac.1, &unplaced, &helps, 6).await, no_leave(), "its first piece sent before: {names}");
        }
    }

    // A row that cannot be read gives no leave.
    let unread = w.thread("Unread", json!({}));
    let helps = w.thread("Helps the unread", json!({ "parent": { "thread": unread, "as": "helper" } }));
    w.hub.settle().await;
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = '{}' WHERE id = ?1", [unread.as_str()]).unwrap(), 1);
    drop(raw);
    let said = asks(&mut w.mac.1, &unread, &helps, 6).await;
    assert!(matches!(&said, Told::Refused(why) if why.starts_with("where the thread that asked runs could not be read: ")), "{said:?}");
    w.pieces_not_the_macs(&unread, &[1]).await;
    w.hub.stop().await;
}

/// The Mac asks in the name of a thread the record has not, for one that is
/// no helper of its: refused, though the record alone would weigh that task
/// without a look at who asked, and though the Mac sent a piece of it first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_the_record_has_not_asks_for_nothing() {
    let mut w = World::start("asker-unknown").await;
    let resting = w.thread("Rests on the Mac", json!({}));
    w.begins(&resting, false).await;
    w.ends_on_mac(&resting).await;
    let unplaced = w.thread("Never placed", json!({}));
    let unknown = w.new_id();
    assert_eq!(w.row(&unknown).await, None, "the premise");
    for (at, begun) in [(1, false), (3, true)] {
        if begun {
            w.mac.1.send(&NodeFrame::Entry(text_piece(&unknown, 1, 1, false, "Begun."))).await;
            w.mac.1.until("its first piece, acknowledged", |frame| acked(frame, &unknown, 1)).await;
        }
        for (n, thread) in (0..).zip([&resting, &unplaced]) {
            let before = w.row(thread).await.unwrap();
            assert_eq!(asks(&mut w.mac.1, &unknown, thread, at + n).await, no_leave(), "begun: {begun}");
            assert_eq!(w.row(thread).await.unwrap().rev, before.rev, "nothing is written of it");
        }
    }
    assert_eq!(w.lives_on(&unplaced), None);
    w.hub.stop().await;
}

/// The Mac an Agent-Managed server of a project the asking thread is not in,
/// still noted as running that thread: it starts no helper in its name, no
/// row made, nor is it given leave for a thread its own project has, and it
/// is let go of. A thread of its own project's asks as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_that_does_not_take_the_askers_work_starts_nothing_in_its_name() {
    let mut w = World::start("asker-server").await;
    let parent = w.thread("Leads", json!({}));
    w.begins(&parent, false).await;
    let theirs = w.member.created("project.create", json!({ "name": "Shop" }));
    let admitted = w.thread("The server's to run", json!({ "project": theirs }));
    let owned_by = |project: &str| json!({ "agent_managed": { "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01M9A5T4XQ0S44Q5BAK8ENDVZC", "label": "Staging", "owner_project": project, "created_at": 1_900_000_000_000_i64 } });
    let mac = w.mac.0.clone();

    w.patch("r_node", mac.as_str(), &owned_by(&w.project)).await;
    let own = w.thread("Asked for in its project", json!({ "parent": { "thread": parent, "as": "helper" } }));
    assert_ne!(asks(&mut w.mac.1, &parent, &own, 1).await, no_leave(), "its own project's thread may ask");

    w.patch("r_node", mac.as_str(), &owned_by(&theirs)).await;
    // As a move out of its project leaves the row: on no machine.
    w.patch("r_thread", parent.as_str(), &json!({ "node": null })).await;
    assert_eq!(w.lives_on(&parent), Some(mac.clone()), "the premise: still noted there");
    let new = w.new_id();
    assert_eq!(asks(&mut w.mac.1, &parent, &new, 2).await, no_leave(), "a new helper");
    assert_eq!(w.row(&new).await, None, "no row is made of it");
    assert_eq!(w.lives_on(&parent), None, "and the server is let go of");

    w.hub.transcripts.set(&parent, Meta::Node(mac.clone()));
    let before = w.row(&admitted).await.unwrap();
    assert_eq!(asks(&mut w.mac.1, &parent, &admitted, 3).await, no_leave(), "a thread the server does take");
    assert_eq!(w.row(&admitted).await.unwrap().rev, before.rev, "nothing is written of it");
    assert_eq!(w.lives_on(&admitted), None);
    w.hub.stop().await;
}

/// A task waits in the queue as the helper itself is moved, to the studio or
/// into a sandbox (its link noted beside the Mac until it is placed there):
/// let in after, the Mac is given no leave for it, and its turn ends failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_that_waited_as_its_helper_moved_is_given_no_leave() {
    for into_sandbox in [false, true] {
        let mut w = World::start(&format!("helper-moved-queued-{into_sandbox}")).await;
        let parent = w.thread("Leads", json!({}));
        w.begins(&parent, false).await;
        let helper = w.helped_on_mac(&parent).await;
        w.member.done("project.pause", json!({ "project": w.project, "reason": "On hold" }));
        assert_eq!(asks(&mut w.mac.1, &parent, &helper, 2).await, Told::Waits);
        let link: NodeId = w.ids.id(9);
        let (moved, held_by) = if into_sandbox { (Meta::Link(Some(link)), w.mac.0.clone()) } else { (Meta::Node(w.studio.0.clone()), w.studio.0.clone()) };
        w.hub.transcripts.set(&helper, moved);
        w.member.done("project.resume", json!({ "project": w.project }));
        assert_eq!(told(&mut w.mac.1, &helper).await, Told::Refused(LIVES_ELSEWHERE.to_owned()), "into a sandbox: {into_sandbox}");
        assert_eq!(w.lives_on(&helper), Some(held_by), "it is not put back on the Mac");
        let member = &mut w.member;
        wait("the helper, its turn over", WITHIN, || (member.thread(helper.as_str()).0["last_turn"]["how"] == "failed").then_some(()));
        w.hub.stop().await;
    }
}
