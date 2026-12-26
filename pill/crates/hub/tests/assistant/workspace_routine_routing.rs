//! A workspace routine's run hands what it found to the owner's assistant
//! thread and never writes on a channel itself, on every way into the hub:
//! its tools (listed whole or tiered) hold no channel tool and list
//! `assistant_a2a_send` whatever its tier; a channel tool called anyway,
//! directly, through `tool_run`, on the hub's socket or through `WayIn`, is
//! refused with where what it found goes instead, before anything of it is
//! kept; `assistant_a2a_send` with `to` left out lands in the owner's
//! assistant thread; and its turn's opening tells it so, never a channel
//! rule or the owner's assistant's own rule. The owner's assistant thread
//! and a contact's routine keep their channel tools. A ping to the
//! member's devices (`notify_user`) is held the same way, and refused with
//! words of its own.
//!
//! Run with `cargo test -p pill-hub --test assistant workspace_routine_routing::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::notifications::WORKSPACE_ROUTINE_NOTIFY_REFUSED;
use pill_hub::tools::{A2A_SEND, CHANNEL_EDIT, CHANNEL_REACT, CHANNEL_SEND, CHANNEL_UNSEND, TOOL_RUN};
use pill_hub::{Config, Hub, ManualClock, ToolSurface, ToolSurfaces};
use pill_proto::command::*;
use pill_proto::wire::{HubFrame, NodeFrame, Opening, ToolCallFrame, ToolSpec, TurnOutcome};
use pill_proto::*;
use pill_record::WORKSPACE_ROUTINE_CHANNEL_REFUSED;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const CONTACT_PHONE: &str = "+15550111";
const T0: i64 = 1_900_000_000_000;
const CHANNEL_TOOLS: [&str; 4] = [CHANNEL_SEND, CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND];

struct World {
    _scratch: Scratch,
    hub: Hub,
    /// The member's connection, kept open for the test's life.
    _member: Client,
    owner: MemberId,
    node: Option<StandIn>,
}

async fn start(name: &str, surfaces: ToolSurfaces, with_node: bool) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.tool_surface = surfaces;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node = if with_node {
        let node_id = NodeId::parse("nod_01JD0000000000000000000071").unwrap();
        let key = "the-key-of-the-routine-node";
        member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
        Some(StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), node_id.as_str(), key, &["a-harness"]).await)
    } else {
        None
    };
    World { _scratch: scratch, hub, _member: member, owner, node }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } | Output::Audited { row: Some(row), .. } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn me(w: &World) -> Actor {
    Actor::Member { member: w.owner.clone() }
}

/// The owner's iMessage line with the assistant on it, his message on it
/// (so his assistant thread answers him there), and his contact.
async fn owners_line(w: &World) -> ThreadId {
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
    apply(&w.hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() };
    apply(&w.hub, "line", me(w), Command::ChannelAdd(line)).await;
    apply(&w.hub, "owner-says-hi", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "hi", 1))).await;
    apply(&w.hub, "owner-line", me(w), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: "+15550101".into() })).await;
    w.hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap()
}

/// A place for a contact to run at, and a Trusted contact on the line.
async fn contact(w: &World) -> ContactId {
    let place = PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Here".into(), location: Where::Here, at_once: 4, when_full: WhenFull::Queue };
    let place: PlaceId = made(&apply(&w.hub, "place", me(w), Command::PlaceAdd(place)).await);
    apply(&w.hub, "maya-says-hi", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", CONTACT_PHONE), "hi it's Maya", 1))).await;
    let request = w.hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == CONTACT_PHONE).expect("held").id)).await.unwrap();
    let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place)), name: Some("Maya".into()), contact: None, confirm_preapproval: false, messages: Vec::new(), change_access: false };
    made(&apply(&w.hub, "approve", me(w), Command::AssistantContactApprove(approve)).await)
}

fn workspace_routine(name: &str) -> RoutineCreate {
    RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Look over what came in overnight".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    }
}

fn assistant_routine(name: &str, owner: Option<ContactId>, to: Option<RoutineTarget>) -> RoutineUpsert {
    RoutineUpsert {
        routine: None,
        name: name.into(),
        owner,
        line: "imessage".into(),
        when: RoutineWhen::Manual,
        text: "Remind about the bill".into(),
        on: true,
        model: None,
        harness: None,
        effort: None,
        target: None,
        to,
        speed: None,
    }
}

/// A thread the member makes, on the test's harness.
fn new_thread(title: &str) -> ThreadCreate {
    let mut create = bare_thread(title);
    create.harness = Some("a-harness".into());
    create
}

/// A thread a routine's run or another thread makes: what it runs on is
/// the member's to choose, so it names none.
fn bare_thread(title: &str) -> ThreadCreate {
    serde_json::from_value(json!({ "title": title })).unwrap()
}

/// A run of a routine: the thread it opens for itself.
async fn run_of(w: &World, routine: &RoutineId, title: &str) -> ThreadId {
    apply(&w.hub, &format!("run-{routine}"), Actor::Hub, Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).await;
    made(&apply(&w.hub, &format!("run-thread-{routine}"), Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(bare_thread(title))).await)
}

async fn row(hub: &Hub, thread: &ThreadId) -> Thread {
    let id = thread.clone();
    hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.expect("the thread"))).await.unwrap()
}

async fn is_routine(hub: &Hub, thread: &ThreadId) -> bool {
    let row = row(hub, thread).await;
    hub.record.read(move |store| store.is_workspace_routine_thread(&row)).await.unwrap()
}

async fn names(hub: &Hub, thread: &ThreadId) -> Vec<String> {
    hub.tools.list_for(thread).await.1.into_iter().map(|tool| tool.name).collect()
}

/// A client speaking as a thread on the hub's socket, with its token.
fn as_thread(hub: &Hub, thread: &ThreadId) -> Client {
    let token = hub.tokens.for_thread(thread, T0).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
    client
}

fn refused_with_a2a(answer: &Value, what: &str) {
    let why = answer["error"].as_str().unwrap_or_else(|| panic!("{what}: no error: {answer}"));
    assert!(why.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED) && why.contains("`assistant_a2a_send`"), "{what}: {why}");
}

/// Every channel write, as a command's name and its arguments.
fn channel_writes() -> Vec<(&'static str, Value)> {
    vec![
        ("channel.send", json!({ "to": "member", "messages": ["The bill is due tomorrow"] })),
        ("channel.send", json!({ "messages": ["The bill is due tomorrow"] })),
        ("channel.send", json!({ "channel": "imessage", "to": OWNER_PHONE, "messages": ["The bill is due tomorrow"] })),
        ("channel.react", json!({ "emoji": "👍", "message_id": "m-1" })),
        ("channel.edit", json!({ "message_id": "m-1", "text": "The bill is due today" })),
        ("channel.unsend", json!({ "message_id": "m-1" })),
    ]
}

/// Under the full and the tiered surface: a workspace routine's run (the
/// owner's own, tagged his and bound to his line, too) is listed no channel
/// tool and is listed `assistant_a2a_send`; a channel write on the socket
/// or through `WayIn` is refused before anything of it is kept, and
/// `assistant_a2a_send` lands with the owner's assistant. His assistant
/// thread and a contact's routine still have `channel_send`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workspace_routines_run_is_listed_and_held_to_assistant_a2a_send_on_every_surface() {
    for (n, surfaces) in [ToolSurfaces::all(ToolSurface::Full), ToolSurfaces::all(ToolSurface::Tiered)].into_iter().enumerate() {
        let w = start(&format!("workspace-routine-routing-{n}"), surfaces, false).await;
        let mine = owners_line(&w).await;
        let maya = contact(&w).await;
        let sweep: RoutineId = made(&apply(&w.hub, "sweep", me(&w), Command::RoutineCreate(workspace_routine("Overnight sweep"))).await);
        let sweep_run = run_of(&w, &sweep, "Overnight sweep").await;
        let bills: RoutineId = made(&apply(&w.hub, "bills", me(&w), Command::AssistantRoutineUpsert(assistant_routine("Bill reminder", None, Some(RoutineTarget::SameThread)))).await);
        let bills_run = run_of(&w, &bills, "Bill reminder").await;
        let tagged = row(&w.hub, &bills_run).await;
        assert_eq!(tagged.assistant.as_ref().map(|tag| tag.contact_tier), Some(Tier::Owner), "the premise: tagged his");
        assert!(tagged.reply_on.is_some(), "the premise: bound to his line");
        let hers: RoutineId = made(&apply(&w.hub, "hers", me(&w), Command::AssistantRoutineUpsert(assistant_routine("Maya's plan", Some(maya), None))).await);
        let her_run = run_of(&w, &hers, "Maya's plan").await;

        // Listed.
        for thread in [&sweep_run, &bills_run] {
            assert!(is_routine(&w.hub, thread).await, "{n}: {thread}");
            let listed = names(&w.hub, thread).await;
            for tool in CHANNEL_TOOLS {
                assert!(!listed.iter().any(|name| name == tool), "{n}: {thread} is listed {tool}: {listed:?}");
            }
            assert!(listed.iter().any(|name| name == A2A_SEND), "{n}: {thread} is not listed {A2A_SEND}: {listed:?}");
        }
        for (thread, whose) in [(&mine, "the owner's assistant thread"), (&her_run, "a contact's routine")] {
            assert!(!is_routine(&w.hub, thread).await, "{n}: {whose}");
            let listed = names(&w.hub, thread).await;
            assert!(listed.iter().any(|name| name == CHANNEL_SEND), "{n}: {whose} is not listed {CHANNEL_SEND}: {listed:?}");
        }

        // Refused on the socket, however it is named.
        for thread in [&sweep_run, &bills_run] {
            let mut client = as_thread(&w.hub, thread);
            for (name, args) in channel_writes() {
                let answer = client.cmd(name, args.clone()).unwrap_err();
                refused_with_a2a(&answer, &format!("{n}: {thread} {name} {args}"));
            }
            // And through `WayIn`, before an attachment is read or kept.
            let sent = json!({ "to": "member", "messages": ["See the attached"], "attachments": ["/tmp/workspace-routine-statement.pdf"] });
            let rejected = w.hub.way.send(Actor::Thread { thread: thread.clone() }, None, "channel.send", sent, Vec::new()).await.unwrap_err();
            assert!(matches!(&rejected, Rejected::NotAllowed { reason } if reason == WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{n}: {rejected:?}");
        }
        let sent = w.hub.record.read(|store| Ok(store.all::<Thread>()?.into_iter().map(|t| t.sent.len()).sum::<usize>())).await.unwrap();
        assert_eq!(sent, 0, "{n}: nothing went out");

        // Handed to the owner's assistant instead.
        for (thread, from) in [(&sweep_run, "routine Overnight sweep"), (&bills_run, "routine Bill reminder")] {
            let mut client = as_thread(&w.hub, thread);
            let text = format!("The card on file expires soon, {n}");
            let answer = client.cmd("assistant.a2a.send", json!({ "kind": "alert", "text": text })).unwrap_or_else(|refused| panic!("{n}: {thread}: {refused}"));
            let id = answer["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("{n}: {answer}")).to_owned();
            let message = w.hub.record.read(move |store| Ok(store.find::<A2aMessage>(&id)?.expect("the message"))).await.unwrap();
            // Sent as itself, to the owner's assistant: how it lands there,
            // named for the routine, the record's tests read.
            assert_eq!((&message.from, &message.to, message.text.as_str()), (&A2aParty::Thread { thread: thread.clone() }, &A2aParty::Owner, text.as_str()), "{n}: from {from}");
        }
    }
}

/// What `thread`'s node is sent once a turn of it is under way: its tools
/// and its opening.
async fn opened(w: &mut World, thread: &ThreadId) -> (Vec<ToolSpec>, Opening) {
    let node = w.node.as_mut().expect("a node");
    let mut tools: Option<Vec<ToolSpec>> = None;
    let (turn, opening) = node
        .until("the thread's turn", |frame| match frame {
            HubFrame::Tools(order) if &order.thread == thread => {
                tools = Some(order.tools.clone());
                None
            }
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some((turn.id.clone(), turn.opening.clone())),
            _ => None,
        })
        .await;
    node.applied(&turn).await;
    (tools.unwrap_or_else(|| panic!("no list was sent for {thread}")), opening.unwrap_or_else(|| panic!("no opening for {thread}")))
}

async fn call(w: &mut World, call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> Result<Value, String> {
    let node = w.node.as_mut().expect("a node");
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
    let result = node
        .until("the tool's result", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await;
    match result.error {
        Some(why) => Err(why),
        None => Ok(serde_json::from_str(&result.content).unwrap_or_else(|_| json!(result.content))),
    }
}

/// A workspace routine's turn of an existing Home thread, run by the hub
/// on the tiered surface, as its node sees it: told to hand what it found
/// to the owner's assistant, never a channel rule or his assistant's own
/// rule; listed `assistant_a2a_send` and no channel tool; a channel tool
/// called directly or through `tool_run` refused with where it goes
/// instead; and `assistant_a2a_send` called directly lands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_turn_of_a_home_thread_is_told_and_held_on_its_node() {
    let mut w = start("workspace-routine-routing-node", ToolSurfaces::all(ToolSurface::Tiered), true).await;
    let _mine = owners_line(&w).await;
    let run: ThreadId = made(&apply(&w.hub, "home", me(&w), Command::ThreadCreate(new_thread("Home plans"))).await);
    let mut nudge = workspace_routine("Evening nudge");
    nudge.does = RoutineDoes::Turn { text: "Check the parcel".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: run.clone() }, model: None, harness: None, effort: None, speed: None };
    let nudge: RoutineId = made(&apply(&w.hub, "nudge", me(&w), Command::RoutineCreate(nudge)).await);
    apply(&w.hub, "nudge-now", me(&w), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() })).await;
    let (tools, opening) = opened(&mut w, &run).await;
    assert!(matches!(&row(&w.hub, &run).await.turn_by, Some(Actor::Routine { routine }) if routine == &nudge), "the premise: the routine's turn");
    let listed: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert!(listed.contains(&A2A_SEND), "{listed:?}");
    for tool in CHANNEL_TOOLS {
        assert!(!listed.contains(&tool), "{tool} in {listed:?}");
    }
    let rules = opening.rules.join("\n\n");
    assert!(opening.rules.iter().any(|rule| rule.starts_with("This is a workspace routine run.") && rule.contains("`assistant_a2a_send` (leaving `to` out)")), "{rules}");
    assert!(!rules.contains("assistant_a2a_reply") && !rules.contains("This is the owner's own assistant thread"), "{rules}");
    assert!(!rules.contains("Messages in this thread can come in on the channel") && !rules.contains("`channel_send`"), "{rules}");

    let message = json!({ "to": "member", "messages": ["The bill is due tomorrow"] });
    let direct = call(&mut w, "direct-send", &run, CHANNEL_SEND, message.clone()).await.unwrap_err();
    assert!(direct.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{direct}");
    let through = call(&mut w, "run-send", &run, TOOL_RUN, json!({ "name": CHANNEL_SEND, "args": message })).await.unwrap_err();
    assert!(through.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{through}");
    let react = call(&mut w, "direct-react", &run, CHANNEL_REACT, json!({ "emoji": "👍", "message_id": "m-1" })).await.unwrap_err();
    assert!(react.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{react}");
    let handed = call(&mut w, "direct-a2a", &run, A2A_SEND, json!({ "kind": "alert", "text": "The card on file expires soon" })).await.unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(handed["output"]["row"]["kind"], "a2a_message", "{handed}");
}

/// A workspace routine's turn, as its node sees it, is listed no
/// `notify_user`, and calling it anyway (directly, or through `tool_run`)
/// is refused through the hub's own dispatch with words of its own: not a
/// channel's, and naming `assistant_a2a_send`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_notify_user_is_refused_with_its_own_words_however_it_is_called() {
    let mut w = start("workspace-routine-routing-notify", ToolSurfaces::all(ToolSurface::Tiered), true).await;
    let _mine = owners_line(&w).await;
    let run: ThreadId = made(&apply(&w.hub, "home", me(&w), Command::ThreadCreate(new_thread("Home plans"))).await);
    let mut nudge = workspace_routine("Evening nudge");
    nudge.does = RoutineDoes::Turn { text: "Check the parcel".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: run.clone() }, model: None, harness: None, effort: None, speed: None };
    let nudge: RoutineId = made(&apply(&w.hub, "nudge", me(&w), Command::RoutineCreate(nudge)).await);
    apply(&w.hub, "nudge-now", me(&w), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() })).await;
    let (tools, _) = opened(&mut w, &run).await;
    assert!(is_routine(&w.hub, &run).await, "the premise: a workspace routine's turn");
    assert!(!tools.iter().any(|tool| tool.name == pill_hub::notifications::TOOL), "listed {}", pill_hub::notifications::TOOL);

    let ping = json!({ "title": "The parcel is late", "body": "It was due today." });
    let direct = call(&mut w, "direct-notify", &run, pill_hub::notifications::TOOL, ping.clone()).await.unwrap_err();
    let through = call(&mut w, "run-notify", &run, TOOL_RUN, json!({ "name": pill_hub::notifications::TOOL, "args": ping })).await.unwrap_err();
    for (how, why) in [("directly", &direct), ("through tool_run", &through)] {
        assert!(why.contains(WORKSPACE_ROUTINE_NOTIFY_REFUSED), "{how}: {why}");
        assert!(!why.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{how}: a channel's words: {why}");
        assert!(why.contains("`assistant_a2a_send`"), "{how}: {why}");
    }
    assert_ne!(WORKSPACE_ROUTINE_NOTIFY_REFUSED, WORKSPACE_ROUTINE_CHANNEL_REFUSED);
    // A channel tool keeps the channel's words.
    let send = call(&mut w, "direct-send", &run, CHANNEL_SEND, json!({ "to": "member", "messages": ["The parcel is late"] })).await.unwrap_err();
    assert!(send.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{send}");
}

/// Waits until `thread`'s turn is `routine`'s, asking for one if none is
/// under way yet.
async fn routine_turn(hub: &Hub, thread: &ThreadId, routine: &RoutineId) {
    let wanted = TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false };
    let _ = hub.record.apply(Envelope::new(format!("want-{thread}"), Actor::Hub, Command::HubTurnWanted(wanted))).await;
    for _ in 0..100 {
        if matches!(&row(hub, thread).await.turn_by, Some(Actor::Routine { routine: by }) if by == routine) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{thread}'s turn never became the routine's: {:?}", row(hub, thread).await.turn_by);
}

/// Under the full and the tiered surface: a thread a workspace routine's
/// run starts with no parent, and an existing Home thread during a
/// workspace routine's turn, are listed no channel tool and are listed
/// `assistant_a2a_send`, and a channel write from either on the socket is
/// refused; a parentless thread of the owner's assistant thread or of a
/// Home thread keeps `channel_send`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parentless_thread_and_a_routines_turn_of_a_home_thread_are_held_on_every_surface() {
    for (n, surfaces) in [ToolSurfaces::all(ToolSurface::Full), ToolSurfaces::all(ToolSurface::Tiered)].into_iter().enumerate() {
        let w = start(&format!("workspace-routine-routing-lineage-{n}"), surfaces, false).await;
        let mine = owners_line(&w).await;
        let sweep: RoutineId = made(&apply(&w.hub, "sweep", me(&w), Command::RoutineCreate(workspace_routine("Overnight sweep"))).await);
        let run = run_of(&w, &sweep, "Overnight sweep").await;
        let started: ThreadId = made(&apply(&w.hub, "started", Actor::Thread { thread: run.clone() }, Command::ThreadCreate(bare_thread("Tell the owner"))).await);
        assert!(row(&w.hub, &started).await.parent.is_none(), "{n}: the premise, no parent");
        let home: ThreadId = made(&apply(&w.hub, "home", me(&w), Command::ThreadCreate(new_thread("Home plans"))).await);
        let of_mine: ThreadId = made(&apply(&w.hub, "of-mine", Actor::Thread { thread: mine.clone() }, Command::ThreadCreate(bare_thread("Look it up"))).await);
        let of_home: ThreadId = made(&apply(&w.hub, "of-home", Actor::Thread { thread: home.clone() }, Command::ThreadCreate(bare_thread("Look it up too"))).await);

        // Not held: what the owner's assistant thread starts, and what a
        // Home thread starts while no routine's turn drives it. (During a
        // workspace routine's turn of that Home thread, what is under it
        // is held too, for that turn.)
        for (thread, what) in [(&of_mine, "a parentless thread of the owner's assistant thread"), (&of_home, "a parentless thread of a Home thread")] {
            assert!(!is_routine(&w.hub, thread).await, "{n}: {what}");
            let listed = names(&w.hub, thread).await;
            assert!(listed.iter().any(|name| name == CHANNEL_SEND), "{n}: {what} is not listed {CHANNEL_SEND}: {listed:?}");
        }

        // A workspace routine posting into the Home thread: its turn.
        let mut nudge = workspace_routine("Evening nudge");
        nudge.does = RoutineDoes::Turn { text: "Check the parcel".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: home.clone() }, model: None, harness: None, effort: None, speed: None };
        let nudge: RoutineId = made(&apply(&w.hub, "nudge", me(&w), Command::RoutineCreate(nudge)).await);
        apply(&w.hub, "nudge-now", me(&w), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() })).await;
        routine_turn(&w.hub, &home, &nudge).await;

        for (thread, what) in [(&started, "a parentless thread of a routine's run"), (&home, "a Home thread during a routine's turn"), (&of_home, "a thread under it during that turn")] {
            assert!(is_routine(&w.hub, thread).await, "{n}: {what}");
            let listed = names(&w.hub, thread).await;
            for tool in CHANNEL_TOOLS {
                assert!(!listed.iter().any(|name| name == tool), "{n}: {what} is listed {tool}: {listed:?}");
            }
            assert!(listed.iter().any(|name| name == A2A_SEND), "{n}: {what} is not listed {A2A_SEND}: {listed:?}");
            let mut client = as_thread(&w.hub, thread);
            let answer = client.cmd("channel.send", json!({ "to": "member", "messages": ["The parcel is still at the depot"] })).unwrap_err();
            refused_with_a2a(&answer, &format!("{n}: {what}"));
        }
        assert!(!is_routine(&w.hub, &of_mine).await, "{n}: the owner's assistant thread's stays unheld");
    }
}

/// The opening `thread`'s node is sent when its next turn starts, the turn
/// taken: none when it is the one the node has already.
async fn next_opening(w: &mut World, thread: &ThreadId) -> Option<Opening> {
    let node = w.node.as_mut().expect("a node");
    let (turn, opening) = node
        .until("the thread's next turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some((turn.id.clone(), turn.opening.clone())),
            _ => None,
        })
        .await;
    node.applied(&turn).await;
    opening
}

/// The turn of `thread` under way on its node ends, its pieces from `seq`;
/// waits until the hub has it at rest.
async fn turn_over(w: &mut World, thread: &ThreadId, seq: u64) {
    let node = w.node.as_mut().expect("a node");
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, ended(TurnOutcome::Completed)))).await;
    for _ in 0..100 {
        if row(&w.hub, thread).await.state != ThreadState::Running {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{thread}'s turn never ended");
}

/// A workspace routine's turn of an existing Home thread holds it through
/// the turn that follows (its own message to itself, neither the
/// routine's nor a member's), as its node sees that turn: still told to
/// hand what it found to the owner's assistant, listed `assistant_a2a_send`
/// and no channel tool, a channel tool called directly or through
/// `tool_run` refused, and `assistant_a2a_send` landing. The member's turn
/// lets it go: told no routine's rule and listed `channel_send` again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_hold_on_a_home_thread_lasts_through_its_follow_up_turn_on_its_node() {
    let mut w = start("workspace-routine-routing-hold", ToolSurfaces::all(ToolSurface::Tiered), true).await;
    let _mine = owners_line(&w).await;
    let home: ThreadId = made(&apply(&w.hub, "home", me(&w), Command::ThreadCreate(new_thread("Home plans"))).await);
    let mut nudge = workspace_routine("Evening nudge");
    nudge.does = RoutineDoes::Turn { text: "Check the parcel".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: home.clone() }, model: None, harness: None, effort: None, speed: None };
    let nudge: RoutineId = made(&apply(&w.hub, "nudge", me(&w), Command::RoutineCreate(nudge)).await);
    apply(&w.hub, "nudge-now", me(&w), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() })).await;
    let (_, first) = opened(&mut w, &home).await;
    let is_routines_rule = |rule: &String| rule.starts_with("This is a workspace routine run.") && rule.contains("`assistant_a2a_send` (leaving `to` out)");
    assert!(first.rules.iter().any(is_routines_rule), "{:?}", first.rules);
    assert!(matches!(&row(&w.hub, &home).await.turn_by, Some(Actor::Routine { routine }) if routine == &nudge), "the premise: the routine's turn");
    assert_eq!(row(&w.hub, &home).await.routine_hold.as_ref(), Some(&nudge), "the routine's turn holds it");
    turn_over(&mut w, &home, 1).await;

    // Its own message to itself: a turn that is neither the routine's nor
    // a member's.
    let itself = Actor::Thread { thread: home.clone() };
    apply(&w.hub, "self-send", itself.clone(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "Carry on".into(), mentions: Vec::new(), execution_target: None, draft: None })).await;
    let opening = next_opening(&mut w, &home).await;
    let after = row(&w.hub, &home).await;
    assert_eq!(after.turn_by.as_ref(), Some(&itself), "the premise: its own message's turn");
    assert_eq!(after.routine_hold.as_ref(), Some(&nudge), "still held");
    assert!(is_routine(&w.hub, &home).await);
    // Told as on the routine's turn: the same opening, unsent again, or
    // one sent with the same rule.
    if let Some(opening) = &opening {
        let rules = opening.rules.join("\n\n");
        assert!(opening.rules.iter().any(is_routines_rule), "{rules}");
        assert!(!rules.contains("Messages in this thread can come in on the channel") && !rules.contains("`channel_send`"), "{rules}");
    }
    let listed = names(&w.hub, &home).await;
    for tool in CHANNEL_TOOLS {
        assert!(!listed.iter().any(|name| name == tool), "{tool} in {listed:?}");
    }
    assert!(listed.iter().any(|name| name == A2A_SEND), "{listed:?}");
    let message = json!({ "to": "member", "messages": ["The parcel is still at the depot"] });
    let direct = call(&mut w, "held-direct-send", &home, CHANNEL_SEND, message.clone()).await.unwrap_err();
    assert!(direct.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{direct}");
    let through = call(&mut w, "held-run-send", &home, TOOL_RUN, json!({ "name": CHANNEL_SEND, "args": message })).await.unwrap_err();
    assert!(through.contains(WORKSPACE_ROUTINE_CHANNEL_REFUSED), "{through}");
    let handed = call(&mut w, "held-a2a", &home, A2A_SEND, json!({ "kind": "alert", "text": "The parcel is still at the depot" })).await.unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(handed["output"]["row"]["kind"], "a2a_message", "{handed}");
    turn_over(&mut w, &home, 3).await;

    // The member's turn lets it go.
    apply(&w.hub, "member-send", me(&w), Command::ThreadSend(ThreadText { thread: home.clone(), text: "Plan dinner".into(), mentions: Vec::new(), execution_target: None, draft: None })).await;
    let opening = next_opening(&mut w, &home).await;
    let after = row(&w.hub, &home).await;
    assert!(matches!(after.turn_by, Some(Actor::Member { .. })), "the premise: the member's turn: {:?}", after.turn_by);
    assert_eq!(after.routine_hold, None, "the member's turn lets it go");
    assert!(!is_routine(&w.hub, &home).await);
    let opening = opening.expect("an opening changed by the member's turn");
    assert!(!opening.rules.iter().any(is_routines_rule), "{:?}", opening.rules);
    let listed = names(&w.hub, &home).await;
    assert!(listed.iter().any(|name| name == CHANNEL_SEND), "{listed:?}");
}
