//! A contact cut down from what a trusted one has leaves the machine it ran
//! on: its turn there is stopped on the node, and its conversation goes on
//! in the node's Isolated VM. One an older record kept on a machine by its
//! place is sent there no more, though no target names it.
//!
//! The hub runs in this process and a stand-in node takes the turns.
//!
//! Run with `cargo test -p pill-hub --test assistant contact_isolation::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::command::*;
use pill_proto::wire::{is_host_end, Applied as NodeApplied, AskerCheck, Carries, HelperFrame, HubFrame, NodeFrame, StartTurn, TurnMark, TurnOutcome, ASKER_CHECK_FEATURE, HELPER_IN_VM_FEATURE, HOST_END_FEATURE};
use pill_proto::*;
use serde_json::json;

const SENDBLUE: &str = "dev.pill.sendblue";
const MAYA: &str = "+15550111";
const KEY: &str = "the-key-of-the-contact-isolation-node";
const NODE: &str = "nod_01JD0000000000000000000094";
const OTHER_NODE: &str = "nod_01JD0000000000000000000095";
const OTHER_KEY: &str = "the-key-of-the-other-contact-isolation-node";
/// What a node of this build says it does, of what a contact's run there asks.
const FEATURES: [&str; 3] = ["harness_ask_bare", "microvm", HOST_END_FEATURE];

fn at(address: &str) -> ChannelAddress {
    ChannelAddress { kind: "phone".into(), address: address.into() }
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    _member: Client,
    me: Actor,
    node: StandIn,
}

impl World {
    async fn apply(&self, id: &str, actor: Actor, command: Command) -> Applied {
        self.hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
    }

    async fn maya_says(&self, id: &str, text: &str) {
        self.apply(id, Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at(MAYA), text, now_ms()))).await;
    }

    async fn row(&self, thread: &ThreadId) -> Thread {
        let id = thread.clone();
        self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().unwrap()
    }

    /// Waits until `thread`'s turn is over, nothing left to run.
    async fn at_rest(&self, thread: &ThreadId) {
        for _ in 0..200 {
            let row = self.row(thread).await;
            if row.state != ThreadState::Running && row.turn.is_none() && row.queued.is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{thread} never came to rest: {:?}", self.row(thread).await);
    }

    /// The node dials again, saying it does `features`.
    async fn reconnects(&mut self, features: &[&str]) {
        self.node = dials(&self.hub, NODE, features).await;
    }

    /// The node hangs up, and the hub knows it is away.
    async fn goes_away(&mut self) {
        self.node.hang_up().await;
        let node = NodeId::parse(NODE).unwrap();
        for _ in 0..200 {
            if !self.hub.nodes.outbox().connected(&node) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the hub holds the node to be up still");
    }

    /// The hub stops and another starts on what it kept, once `between` has
    /// had its database; then the node dials it, saying it does `features`.
    async fn restarts(self, between: impl FnOnce(&Config), features: &[&str]) -> World {
        let World { _scratch, hub, _member, me, node } = self;
        let config = Config::clone(&hub.config);
        drop((_member, node));
        hub.stop().await;
        between(&config);
        let hub = Hub::start(config, Arc::new(SystemClock)).await.unwrap();
        let Actor::Member { member: owner } = &me else { unreachable!() };
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        let node = dials(&hub, NODE, features).await;
        World { _scratch, hub, _member: member, me, node }
    }

    /// Waits until `thread`'s row is as `is` says.
    async fn until_row(&self, thread: &ThreadId, what: &str, is: impl Fn(&Thread) -> bool) -> Thread {
        for _ in 0..400 {
            let row = self.row(thread).await;
            if is(&row) {
                return row;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {what}: {:?}", self.row(thread).await);
    }

    async fn moves(&self, contact: &ContactId, to: RunsAt) {
        let moved = ContactAssistantUpdate { contact: contact.clone(), name: None, runs_at: Some(to), agent: None, add_addresses: Vec::new(), remove_addresses: Vec::new(), sms: None, member_names: Vec::new() };
        self.apply("moved", self.me.clone(), Command::AssistantContactUpdate(moved)).await;
    }

    async fn read_only(&self, contact: &ContactId) {
        self.apply("read-only", self.me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: contact.clone(), access: AccessChoice::preset(Tier::ReadOnly) })).await;
    }

    /// The end of what `thread` left on the machine, and of that alone: its id.
    async fn host_end(&mut self, thread: &ThreadId, what: &str) -> String {
        let end = self.node.until(what, |frame| match frame {
            HubFrame::EndThread(order) if &order.thread == thread => Some(order.id.clone()),
            _ => None,
        });
        let id = tokio::time::timeout(Duration::from_secs(25), end).await.unwrap_or_else(|_| panic!("no {what}"));
        assert!(is_host_end(&id), "{id}");
        id
    }

    /// No end of anything of `thread`'s comes for a while.
    async fn no_end(&mut self, thread: &ThreadId, why: &str) {
        let end = self.node.until("an end", |frame| match frame {
            HubFrame::EndThread(order) if &order.thread == thread => Some(order.id.clone()),
            _ => None,
        });
        let sent = tokio::time::timeout(Duration::from_secs(3), end).await;
        assert!(sent.is_err(), "{why}: {sent:?}");
    }

    /// `thread`'s next start, not answered, and the ids of the ends sent ahead
    /// of it.
    async fn start_behind_ends(&mut self, thread: &ThreadId) -> (Vec<String>, StartTurn) {
        let mut ends = Vec::new();
        let start = self.node.until("a start", |frame| match frame {
            HubFrame::EndThread(order) if &order.thread == thread => {
                ends.push(order.id.clone());
                None
            }
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        });
        let start = tokio::time::timeout(Duration::from_secs(25), start).await.expect("a start");
        (ends, start)
    }

    /// What the node is told of a run in `helper` that `parent`'s harness
    /// asked for: granted (none), why not, or that it waits.
    async fn told_of(&mut self, helper: &ThreadId) -> Result<(), String> {
        let told = self.node.until("what it is told of the run", |frame| match frame {
            HubFrame::HelperGranted(given) if &given.helper == helper => Some(Ok(())),
            HubFrame::HelperRefused(no) if &no.helper == helper => Some(Err(no.reason.clone())),
            HubFrame::HelperQueued(waits) if &waits.helper == helper => Some(Err(WAITS.to_owned())),
            _ => None,
        });
        tokio::time::timeout(Duration::from_secs(25), told).await.expect("told")
    }

    async fn asks(&mut self, parent: &ThreadId, helper: &ThreadId, at: i64) -> Result<(), String> {
        let ask = HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: Some(true) };
        self.node.send(&NodeFrame::Helper(ask)).await;
        self.told_of(helper).await
    }

    /// Why `parent`'s harness may not have `thread` run, asked for as a new
    /// helper and as one whose token its node holds.
    async fn asks_for_both(&mut self, parent: &ThreadId, thread: ThreadId, at: i64) -> [String; 2] {
        let soon = Duration::from_secs(25);
        let ask = HelperFrame { thread: thread.clone(), parent: parent.clone(), title: "Look it up".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None };
        self.node.send(&NodeFrame::Helper(ask)).await;
        let refused = self.node.until("an answer", |frame| match frame {
            HubFrame::HelperGranted(grant) => panic!("granted: {grant:?}"),
            HubFrame::HelperRefused(refusal) => Some(refusal.reason.clone()),
            _ => None,
        });
        let refused = tokio::time::timeout(soon, refused).await.expect("answered");
        let id = format!("check-{at}");
        self.node.send(&NodeFrame::AskerCheck(AskerCheck { id: id.clone(), thread, parent: parent.clone(), at, in_vm: None })).await;
        let checked = self.node.until("the check's answer", |frame| match frame {
            HubFrame::AskerChecked(checked) if checked.id == id => Some(checked.clone()),
            _ => None,
        });
        let checked = tokio::time::timeout(soon, checked).await.expect("answered");
        assert!(!checked.ok);
        [refused, checked.reason]
    }

    /// The next turn of `thread` the node is sent within `wait`, taken.
    async fn turn(&mut self, thread: &ThreadId, wait: Duration) -> Option<StartTurn> {
        let sent = self.node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        });
        let turn = tokio::time::timeout(wait, sent).await.ok()?;
        self.node.applied(&turn.id).await;
        Some(turn)
    }
}

/// What [`World::asks`] gives for a run that waits in the queue.
const WAITS: &str = "it waits";

/// `node` dials `hub`, saying it does `features`.
async fn dials(hub: &Hub, node: &str, features: &[&str]) -> StandIn {
    let harnesses = ["a-harness", "b-harness"].map(|name| pill_proto::wire::HarnessState { name: name.into(), installed: true, version: None });
    let carries = Carries { harnesses: harnesses.into(), ..Carries::default() };
    let greeted = StandIn::hello_carrying(&format!("ws://{}", hub.node_address()), node, if node == OTHER_NODE { OTHER_KEY } else { KEY }, None, false, features, None, carries).await;
    let Greeted::Welcomed(node, _) = greeted else { panic!("not welcomed") };
    node
}

/// The start of the very turn the hub sent, as a node that names it says.
fn started_as(turn: &StartTurn) -> TurnMark {
    TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: Some(turn.turn_id().expect("the hub names it")) }
}

/// Maya, trusted, run on the node's machine directly: `(her, her
/// conversation)`, her first turn taken and under way there.
async fn at_work_on_the_machine(name: &str) -> (World, ContactId, ThreadId) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(SystemClock);
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.harness = Some("a-harness".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node_id = NodeId::parse(NODE).unwrap();
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(KEY) }));
    let node = StandIn::welcomed_asking_with_vm(&format!("ws://{}", hub.node_address()), NODE, KEY, &["a-harness"]).await;
    let mut w = World { _scratch: scratch, hub, _member: member, me: Actor::Member { member: owner }, node };
    w.apply("vm", Actor::Hub, has_a_vm(&node_id)).await;
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    w.apply("plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("+15550100")), ..ChannelAdd::default() };
    w.apply("line", w.me.clone(), Command::ChannelAdd(line)).await;
    w.maya_says("maya-1", "hi it's Maya").await;
    let request = w.hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == MAYA).expect("held").id)).await.unwrap();
    let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Node(node_id)), name: Some("Maya".into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false };
    w.apply("approve", w.me.clone(), Command::AssistantContactApprove(approve)).await;
    let (maya, hers) = w
        .hub
        .record
        .read(|store| {
            let maya = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").expect("Maya").id;
            let hers = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya)).expect("her conversation").id;
            Ok((maya, hers))
        })
        .await
        .unwrap();
    // Approving released what she wrote: her first turn, and no other.
    let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her turn");
    assert!(turn.isolated.is_none(), "the premise: on the machine directly");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 1, started()))).await;
    (w, maya, hers)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_downgraded_contact_is_stopped_on_the_machine_and_goes_on_in_its_vm() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-isolation-downgrade").await;
    w.apply("read-only", w.me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: maya, access: AccessChoice::preset(Tier::ReadOnly) })).await;
    let stop = w.node.until("the stop of her turn", |frame| match frame {
        HubFrame::Interrupt(order) if order.thread == hers => Some(()),
        _ => None,
    });
    tokio::time::timeout(Duration::from_secs(25), stop).await.expect("stopped on the machine");
    // Its harness there is ended too: kept up, it would take her next turn
    // on the machine, or wake there by itself.
    let end = w.node.until("the end of her harness there", |frame| match frame {
        HubFrame::EndThread(order) if order.thread == hers => Some(()),
        _ => None,
    });
    tokio::time::timeout(Duration::from_secs(25), end).await.expect("ended on the machine");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Interrupted)))).await;

    w.maya_says("maya-next", "and now?").await;
    let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her next turn");
    let isolation = turn.isolated.expect("in the node's Isolated VM");
    assert_eq!(isolation.key, hers.to_string());
    let row = w.row(&hers).await;
    assert!(row.turn_isolated && !row.session_isolated, "sent there, and not begun yet");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started()))).await;
    w.until_row(&hers, "known to be launched there", |row| row.turn_isolated && row.session_isolated).await;
    w.node.close().await;
    w.hub.stop().await;
}

/// Moved to the VM of her machine between turns, trusted still, then cut
/// down with nothing running: her harness, warm on the machine, is ended
/// there at once. One that wakes there all the same is stopped, never let
/// in as if it were in the VM the machine shares its place with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_contacts_harness_is_ended_on_the_machine_and_never_wakes_there() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-isolation-idle").await;
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
    w.at_rest(&hers).await;
    let node = NodeId::parse(NODE).unwrap();
    let moved = ContactAssistantUpdate { contact: maya.clone(), name: None, runs_at: Some(RunsAt::Vm(node)), agent: None, add_addresses: Vec::new(), remove_addresses: Vec::new(), sms: None, member_names: Vec::new() };
    w.apply("to-vm", w.me.clone(), Command::AssistantContactUpdate(moved)).await;
    w.apply("read-only", w.me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: maya, access: AccessChoice::preset(Tier::ReadOnly) })).await;
    let ended_there = |frame: &HubFrame| match frame {
        HubFrame::EndThread(order) if order.thread == hers => Some(()),
        _ => None,
    };
    let end = w.node.until("the end of her harness there", ended_there);
    tokio::time::timeout(Duration::from_secs(25), end).await.expect("ended with nothing running");

    // Its background work woke it before that reached it.
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started()))).await;
    let stop = w.node.until("the stop of the turn it began", |frame| match frame {
        HubFrame::Interrupt(order) if order.thread == hers => Some(()),
        _ => None,
    });
    tokio::time::timeout(Duration::from_secs(25), stop).await.expect("stopped, not let in");
    assert_ne!(w.row(&hers).await.state, ThreadState::Running);
    let end = w.node.until("its end again", ended_there);
    tokio::time::timeout(Duration::from_secs(25), end).await.expect("and ended");
    w.node.close().await;
    w.hub.stop().await;
}

/// What a restricted contact's harness starts beside itself is never started
/// from a machine: not from her session on it, nor from her Isolated VM, which
/// takes one run at a time, whatever its node says of itself. Nor where the
/// node holds the other thread's token, and only asks whether she may.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restricted_contacts_harness_starts_no_helper_from_a_machine() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-helper-machine").await;
    let helper = |id: &str| ThreadId::parse(id).unwrap();
    // Fine-tuned with its tools on, its turn on the machine not over.
    let caps = Capabilities { private_from_contacts: true, ..Capabilities::preset(Tier::Trusted).unwrap() };
    w.apply("private", w.me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: maya, access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } })).await;
    let on_host = w.asks_for_both(&hers, helper("thr_01JD00000000000000000000H1"), 1).await;
    assert_eq!(on_host, [pill_record::CONTACT_NOT_ISOLATED; 2]);
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Interrupted)))).await;
    w.at_rest(&hers).await;
    w.reconnects(&["harness_ask_bare", "microvm", HELPER_IN_VM_FEATURE, ASKER_CHECK_FEATURE, HOST_END_FEATURE]).await;
    w.maya_says("maya-next", "go on").await;
    let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her next turn");
    assert!(turn.isolated.is_some(), "the premise: in the VM");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started()))).await;
    let in_vm = w.asks_for_both(&hers, helper("thr_01JD00000000000000000000H2"), 2).await;
    assert_eq!(in_vm, [pill_hub::helper::HELPERS_NOT_ISOLATED; 2]);
    let made = w.hub.record.read(move |store| Ok(store.all::<Thread>()?.into_iter().filter(|t| t.parent.is_some()).count())).await.unwrap();
    assert_eq!(made, 0, "nothing was made for either");
    w.node.close().await;
    w.hub.stop().await;
}

/// The record says she runs at the machine's place and is read only, as one
/// from before it held her off it kept her: nothing more is sent there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contact_kept_on_a_machine_by_its_place_is_sent_no_turn_there() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-isolation-legacy").await;
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
    w.at_rest(&hers).await;
    let place = w.row(&hers).await.place.expect("at the machine's place");
    let moved = ContactAssistantUpdate { contact: maya.clone(), name: None, runs_at: Some(RunsAt::Place(place.clone())), agent: None, add_addresses: Vec::new(), remove_addresses: Vec::new(), sms: None, member_names: Vec::new() };
    w.apply("by-place", w.me.clone(), Command::AssistantContactUpdate(moved)).await;
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    let kept = raw.execute("UPDATE r_contact SET body = json_set(body, '$.access.tier', 'read_only') WHERE id = ?", [maya.as_str()]).unwrap();
    assert_eq!(kept, 1);
    drop(raw);
    let id = maya.clone();
    let read = w.hub.record.read(move |store| store.find::<Contact>(id.as_str())).await.unwrap().unwrap();
    assert!(read.requires_isolated_runtime(), "the premise: the hub reads her as restricted");

    w.maya_says("maya-next", "and now?").await;
    let sent = w.turn(&hers, Duration::from_secs(5)).await;
    assert!(sent.is_none(), "nothing is sent to the machine: {:?}; {:?}", sent.map(|turn| turn.message), w.row(&hers).await);
    let row = w.row(&hers).await;
    assert_eq!(row.runs_at, Some(RunsAt::Place(place)), "the premise: pinned there still");
    assert!(row.state != ThreadState::Running && !row.queued.is_empty(), "her words wait: {:?}", row.state);
    w.node.close().await;
    w.hub.stop().await;
}

/// Set to run in her machine's VM, and restricted, from before the record
/// kept how a harness was launched: her first turn after may find one on the
/// machine or in that VM. What is on the machine is ended ahead of it, by an
/// order that a node that tells them apart takes for that alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_harness_from_before_is_ended_on_the_machine_ahead_of_her_turn() {
    for tells_apart in [true, false] {
        let (mut w, maya, hers) = at_work_on_the_machine(if tells_apart { "contact-upgrade-new-node" } else { "contact-upgrade-old-node" }).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
        w.at_rest(&hers).await;
        let moved = ContactAssistantUpdate { contact: maya.clone(), name: None, runs_at: Some(RunsAt::Vm(NodeId::parse(NODE).unwrap())), agent: None, add_addresses: Vec::new(), remove_addresses: Vec::new(), sms: None, member_names: Vec::new() };
        w.apply("to-vm", w.me.clone(), Command::AssistantContactUpdate(moved)).await;
        let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute("UPDATE r_contact SET body = json_set(body, '$.access.tier', 'read_only') WHERE id = ?", [maya.as_str()]).unwrap(), 1);
        drop(raw);
        assert!(!w.row(&hers).await.session_isolated, "the premise: not known how it was launched");
        let mut features = vec!["harness_ask_bare", "microvm"];
        features.extend(tells_apart.then_some(HOST_END_FEATURE));
        w.reconnects(&features).await;

        w.maya_says("maya-next", "and now?").await;
        let mut end_sent = false;
        let turn = w.node.until("her next turn", |frame| match frame {
            HubFrame::EndThread(order) if order.thread == hers => {
                end_sent = is_host_end(&order.id);
                None
            }
            HubFrame::StartTurn(turn) if turn.thread == hers => Some(turn.clone()),
            _ => None,
        });
        let turn = turn.await;
        w.node.applied(&turn.id).await;
        assert!(turn.isolated.is_some(), "in the VM");
        assert!(end_sent, "tells them apart {tells_apart}: ahead of her turn");
        w.node.close().await;
        w.hub.stop().await;
    }
}

/// Moved to the VM of her machine, trusted still, her next turn never begins
/// there: it fails in the hub before it is sent, or her node refuses it. Her
/// harness on the machine is ended ahead of it all the same, and her session
/// is never taken to be in the VM. So cut down then, it is ended again, and
/// one that wakes there is stopped, never let in as if it were in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_start_that_fails_on_its_way_to_the_vm_leaves_nothing_on_the_machine() {
    for node_refuses in [false, true] {
        let (mut w, maya, hers) = at_work_on_the_machine(if node_refuses { "contact-start-refused" } else { "contact-start-fails" }).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
        w.at_rest(&hers).await;
        w.reconnects(&["harness_ask_bare", "microvm", HOST_END_FEATURE]).await;
        if !node_refuses {
            // Set to go on in another harness, which a node that takes no
            // handoff of the hub's is never sent.
            w._member.harness("b-harness");
            w.hub.settle().await;
            let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.harness', 'b-harness') WHERE id = ?", [hers.as_str()]).unwrap(), 1);
        }
        w.moves(&maya, RunsAt::Vm(NodeId::parse(NODE).unwrap())).await;
        w.maya_says("maya-next", "and now?").await;
        w.host_end(&hers, "end of her harness on the machine, ahead of her turn").await;
        if node_refuses {
            let sent = w.node.until("her turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == hers => Some(turn.clone()),
                _ => None,
            });
            let turn = tokio::time::timeout(Duration::from_secs(25), sent).await.expect("her turn");
            assert!(turn.isolated.is_some(), "the premise: to the VM");
            w.node.send(&NodeFrame::Applied(NodeApplied { id: turn.id, ok: false, error: Some("its folder is gone".into()), stopped: false, rotated: false })).await;
        }
        let failed = |row: &Thread| row.state != ThreadState::Running && row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Failed);
        let row = w.until_row(&hers, "failed", failed).await;
        assert!(!row.session_isolated, "node refuses {node_refuses}: never launched in the VM: {row:?}");

        w.read_only(&maya).await;
        w.host_end(&hers, "end of her harness once she is cut down").await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started()))).await;
        let stop = w.node.until("the stop of the turn it began", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == hers => Some(()),
            HubFrame::StartTurn(turn) if turn.thread == hers => panic!("sent again: {turn:?}"),
            _ => None,
        });
        tokio::time::timeout(Duration::from_secs(25), stop).await.expect("stopped, not let in");
        let row = w.row(&hers).await;
        assert!(row.state != ThreadState::Running && !row.turn_isolated, "node refuses {node_refuses}: {row:?}");
        w.host_end(&hers, "its end again").await;
        w.node.close().await;
        w.hub.stop().await;
    }
}

/// A node that names the turn it was sent in its start is taken at that word
/// alone: what her harness begins by itself meanwhile, maybe the one on the
/// machine, never makes her session one in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_session_is_in_the_vm_only_once_the_turn_sent_there_begins() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-session-taken").await;
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
    w.at_rest(&hers).await;
    w.reconnects(&["harness_ask_bare", "microvm", HOST_END_FEATURE]).await;
    w.moves(&maya, RunsAt::Vm(NodeId::parse(NODE).unwrap())).await;
    w.maya_says("maya-next", "and now?").await;
    let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her next turn");
    assert!(turn.isolated.is_some(), "the premise: to the VM");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started()))).await;
    w.node.until("that start, acknowledged", |frame| acked(frame, &hers, 3)).await;
    w.hub.settle().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.row(&hers).await.session_isolated, "another's start, not that turn's");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 4, started_as(&turn)))).await;
    w.until_row(&hers, "known to be in the VM", |row| row.session_isolated).await;
    w.node.close().await;
    w.hub.stop().await;
}

/// Cut down while her machine is away, and set to run in its VM by that, the
/// hub started again before the machine is back: her harness there is ended all
/// the same once it is back, as the hub kept that it is owed. Left unsaid by a
/// hub from before that was kept, it is ended too, but not on a node that would
/// take that end for her VM's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_harness_is_ended_once_its_machine_is_back_though_the_hub_restarted() {
    for (tells_apart, kept) in [(true, true), (false, true), (true, false), (false, false)] {
        let (mut w, maya, hers) = at_work_on_the_machine(&format!("contact-restart-{tells_apart}-{kept}")).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
        w.at_rest(&hers).await;
        w.goes_away().await;
        w.read_only(&maya).await;
        let row = w.row(&hers).await;
        assert!(row.runs_at == Some(RunsAt::Vm(NodeId::parse(NODE).unwrap())) && !row.session_isolated, "the premise: {row:?}");
        w.hub.settle().await;

        let forgotten = |config: &Config| {
            if !kept {
                let raw = rusqlite::Connection::open(config.transcripts_path()).unwrap();
                assert_eq!(raw.execute("DELETE FROM owed_host_end", []).unwrap(), 1, "the premise: it was owed");
            }
        };
        let features = if tells_apart { &FEATURES[..] } else { &FEATURES[..2] };
        let mut w = w.restarts(forgotten, features).await;
        if tells_apart || kept {
            w.host_end(&hers, "end of her harness on the machine").await;
        } else {
            w.no_end(&hers, "it would end her VM's").await;
        }
        w.node.close().await;
        w.hub.stop().await;
    }
}

/// Her harness warm on a machine that is away, she goes on in another
/// machine's VM, and the hub is started again: the first machine is no
/// longer hers, and is sent the end of what she left there all the same once it
/// is back. It is owed that until it says it carried that end out: gone before
/// it answered, it is sent the same one, and a new one where it could not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_contact_left_on_a_machine_is_ended_there_though_they_run_elsewhere_by_then() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-left-behind").await;
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
    w.at_rest(&hers).await;
    w.goes_away().await;
    let other = NodeId::parse(OTHER_NODE).unwrap();
    w._member.done("node.pair", json!({ "id": other, "name": "the other machine", "public_key": pill_hub::keys::digest(OTHER_KEY) }));
    w.node = dials(&w.hub, OTHER_NODE, &FEATURES).await;
    w.apply("other-vm", Actor::Hub, has_a_vm(&other)).await;
    w.moves(&maya, RunsAt::Vm(other.clone())).await;
    w.read_only(&maya).await;
    w.maya_says("maya-next", "and now?").await;
    let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her next turn");
    assert!(turn.isolated.is_some(), "the premise: to the other's VM");
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started_as(&turn)))).await;
    let row = w.until_row(&hers, "known to be in the other's VM", |row| row.session_isolated).await;
    assert_eq!(row.node, Some(other), "the premise");

    let mut w = w.restarts(|_| {}, &FEATURES).await;
    let owed = w.host_end(&hers, "end of what she left there").await;
    // Gone before it answered.
    w.goes_away().await;
    w.reconnects(&FEATURES).await;
    assert_eq!(w.host_end(&hers, "that end again").await, owed, "the same, which a node carries out once");
    // It could not: the same again would only be answered so again.
    w.node.send(&NodeFrame::Applied(NodeApplied { id: owed.clone(), ok: false, error: Some("its process would not end".into()), stopped: false, rotated: false })).await;
    w.no_end(&hers, "tried again only once it is back").await;
    w.goes_away().await;
    w.reconnects(&FEATURES).await;
    let anew = w.host_end(&hers, "another end").await;
    assert_ne!(anew, owed);
    // An answer to the one before is no answer to this one.
    w.node.applied(&owed).await;
    w.hub.settle().await;
    w.goes_away().await;
    w.reconnects(&FEATURES).await;
    assert_eq!(w.host_end(&hers, "that other end again").await, anew);
    w.node.applied(&anew).await;
    w.no_end(&hers, "once is enough").await;
    w.goes_away().await;
    w.reconnects(&FEATURES).await;
    w.no_end(&hers, "carried out, it is owed no more").await;
    w.node.close().await;
    w.hub.stop().await;
}

/// Her start is sent to the VM, and the node goes away and is back before it
/// answered, the VM being made ready there still: the same start is sent again,
/// and no new end ahead of it, which would stop that start and lose her message.
/// An end the node never answered is sent again as it was, which stops nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_start_sent_again_is_not_stopped_by_another_end() {
    for (restricted, answered) in [(true, true), (true, false), (false, true), (false, false)] {
        let (mut w, maya, hers) = at_work_on_the_machine(&format!("contact-start-again-{restricted}-{answered}")).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
        w.at_rest(&hers).await;
        w.reconnects(&FEATURES).await;
        w.moves(&maya, RunsAt::Vm(NodeId::parse(NODE).unwrap())).await;
        if restricted {
            w.read_only(&maya).await;
        }
        w.maya_says("maya-next", "and now?").await;
        let (ends, first) = w.start_behind_ends(&hers).await;
        assert!(first.isolated.is_some() && ends.last().is_some_and(|id| is_host_end(id)), "the premise: {ends:?}");
        if answered {
            for id in &ends {
                w.node.applied(id).await;
            }
            w.hub.settle().await;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        w.goes_away().await;
        w.reconnects(&FEATURES).await;
        let (again, start) = w.start_behind_ends(&hers).await;
        let case = format!("restricted {restricted}, answered {answered}");
        assert_eq!(start.id, first.id, "{case}: the same start");
        assert!(again.iter().all(|id| !answered && Some(id) == ends.last()), "{case}: {again:?} after {ends:?}");
        w.node.applied(&start.id).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started_as(&start)))).await;
        let row = w.until_row(&hers, "known to be in the VM", |row| row.session_isolated).await;
        assert!(row.state == ThreadState::Running && row.queued.is_empty(), "{case}: her message runs: {row:?}");
        w.node.close().await;
        w.hub.stop().await;
    }
}

/// Restricted, her turn is let in and waits to be placed, her node able to run
/// no VM for now: her harness that wakes on the machine meanwhile is stopped
/// and ended there, never taken for that turn. Her message waits on, and runs in
/// the VM once it can.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_harness_that_wakes_as_her_turn_waits_to_be_placed_never_runs_it() {
    let (mut w, maya, hers) = at_work_on_the_machine("contact-wakes-unplaced").await;
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
    w.at_rest(&hers).await;
    let node = NodeId::parse(NODE).unwrap();
    w.moves(&maya, RunsAt::Vm(node.clone())).await;
    // Back as one that runs no VM.
    w.reconnects(&["harness_ask_bare", HOST_END_FEATURE]).await;
    w.read_only(&maya).await;
    let first = w.host_end(&hers, "end of her harness once she is cut down").await;
    w.maya_says("maya-next", "and now?").await;
    let row = w.until_row(&hers, "let in, and not placed", |row| row.state == ThreadState::Running && row.turn_unsaid).await;
    assert!(!row.turn_in_sandbox && !row.session_isolated, "the premise: {row:?}");

    // Its background work woke it before that end reached it.
    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started()))).await;
    let stop = w.node.until("the stop of what woke", |frame| match frame {
        HubFrame::Interrupt(order) if order.thread == hers => Some(()),
        HubFrame::StartTurn(turn) if turn.thread == hers => panic!("sent: {turn:?}"),
        _ => None,
    });
    tokio::time::timeout(Duration::from_secs(25), stop).await.expect("stopped, not taken for her turn");
    assert_ne!(w.host_end(&hers, "its end again").await, first, "another: the first may be carried out by now");
    let row = w.row(&hers).await;
    assert!(!row.turn_isolated && !row.session_isolated && row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Failed), "{row:?}");
    assert_eq!(row.queued.len(), 1, "her message waits: {row:?}");

    w.node.send(&NodeFrame::Entry(mark_piece(&hers, 4, ended(TurnOutcome::Interrupted)))).await;
    w.node.until("that end, acknowledged", |frame| acked(frame, &hers, 4)).await;
    // Updated: it says it has a VM as it is back, before it is given any turn.
    w.apply("vm-back", Actor::Hub, has_a_vm(&node)).await;
    w.reconnects(&FEATURES).await;
    let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her message, once it can run");
    assert!(turn.isolated.is_some(), "in the VM");
    w.node.close().await;
    w.hub.stop().await;
}

/// A run her harness asked for from the VM, which she may while nothing of
/// hers is held back, waits in the queue as she is restricted: let in then, it is given
/// no leave. Not restricted, it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_that_waited_as_its_contact_was_restricted_is_given_no_leave() {
    for restricted in [false, true] {
        let (mut w, maya, hers) = at_work_on_the_machine(&format!("contact-helper-queued-{restricted}")).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 2, ended(TurnOutcome::Completed)))).await;
        w.at_rest(&hers).await;
        w.reconnects(&["harness_ask_bare", "microvm", HELPER_IN_VM_FEATURE, ASKER_CHECK_FEATURE, HOST_END_FEATURE]).await;
        let tuned = |change: fn(&mut Capabilities)| {
            let mut caps = Capabilities::preset(Tier::Trusted).unwrap();
            change(&mut caps);
            Command::AssistantContactSetTier(ContactSetTier { contact: maya.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } })
        };
        w.apply("tuned", w.me.clone(), tuned(|_| {})).await;
        w.moves(&maya, RunsAt::Vm(NodeId::parse(NODE).unwrap())).await;
        w.maya_says("maya-next", "go on").await;
        let turn = w.turn(&hers, Duration::from_secs(25)).await.expect("her next turn");
        assert!(turn.isolated.is_some(), "the premise: in the VM");
        w.node.send(&NodeFrame::Entry(mark_piece(&hers, 3, started_as(&turn)))).await;
        w.until_row(&hers, "known to be in the VM", |row| row.session_isolated).await;

        let helper = ThreadId::parse("thr_01JD00000000000000000000H3").unwrap();
        assert_eq!(w.asks(&hers, &helper, 1).await, Ok(()), "the premise: she starts helpers");
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
        w.at_rest(&helper).await;
        // Another of hers has the one run the machine takes at once: her own
        // conversation never counts.
        let other = ThreadId::parse("thr_01JD00000000000000000000H4").unwrap();
        assert_eq!(w.asks(&hers, &other, 1).await, Ok(()), "the premise: and another");
        w.node.send(&NodeFrame::Entry(mark_piece(&other, 1, started()))).await;
        let place = w.row(&other).await.place.expect("at the machine's place");
        let room = |at_once: u32| Command::PlaceUpdate(PlaceUpdate { region: None, place: place.clone(), name: None, kind: None, at_once: Some(at_once), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false });
        w.apply("full", w.me.clone(), room(1)).await;
        assert_eq!(w.asks(&hers, &helper, 2).await, Err(WAITS.to_owned()), "the other has the room");
        if restricted {
            w.apply("private", w.me.clone(), tuned(|caps| caps.private_from_contacts = true)).await;
            assert_eq!(w.row(&helper).await.state, ThreadState::Queued, "the premise: it waits still");
        }
        w.apply("room", w.me.clone(), room(4)).await;
        let told = w.told_of(&helper).await;
        if restricted {
            assert_eq!(told, Err(pill_hub::helper::HELPERS_NOT_ISOLATED.to_owned()));
            w.until_row(&helper, "over", |row| row.state != ThreadState::Running).await;
        } else {
            assert_eq!(told, Ok(()));
        }
        w.node.close().await;
        w.hub.stop().await;
    }
}
