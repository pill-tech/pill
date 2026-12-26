//! Places (spec 18): join and pairing tokens, nodes paused, resumed and
//! turned off, the node on the hub's machine, the hub paused, how screens
//! reach the hub, moving the hub (never a node), and sandbox providers.
//!
//! Run with `cargo test -p pill-record --test places places::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

/// An update that changes none of a provider's job limits: the base the
/// tests' updates fill in.
fn limits_unchanged() -> SandboxProviderUpdate {
    SandboxProviderUpdate { provider: SandboxProviderId::parse("sbx_01JD0000000000000000000000").unwrap(), name: None, credential: None, key: None, use_for_heavy_jobs: None, max_sandboxes: None, max_threads: None, max_jobs: None, overflow: None, overflow_wait_s: None, daily_minutes: None, monthly_minutes: None, max_size: None, max_vcpu: None, max_ram_gb: None, allow_gpu: None, max_gpu: None, allow_macos: None, default_image: None }
}

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: digest(n) })))
}

fn token(w: &mut World, multi: bool, expires: Option<Expiry>, max_uses: Option<u32>, n: u8) -> Result<Applied, Rejected> {
    let m = w.member();
    w.send(m, Command::NodeJoinToken(NodeJoinToken { multi, expires, max_uses, digest: digest(n) }))
}

fn join(w: &mut World, token: u8, key: u8, name: &str) -> Result<Applied, Rejected> {
    w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(token), id: None, name: name.into(), os: "Ubuntu 24.04".into(), public_key: digest(key) }))
}

fn enrollment_of(applied: &Applied) -> EnrollmentId {
    match &applied.output {
        Output::Enrollment { enrollment, token, .. } => {
            assert!(token.is_none(), "the record never holds a token");
            enrollment.clone()
        }
        other => panic!("not an enrollment: {other:?}"),
    }
}

/// One machine by default: the token works once, within 15 minutes.
#[test]
fn a_join_token_is_single_use_by_default_and_lasts_fifteen_minutes() {
    let mut w = World::new();
    let made_at = w.now;
    let applied = token(&mut w, false, None, None, 0xa1).unwrap();
    match &applied.output {
        Output::Enrollment { what, expires_at, multi, .. } => {
            assert_eq!((*what, *expires_at - made_at, *multi), (EnrollKind::Node, JOIN_TOKEN_MS, false));
        }
        other => panic!("{other:?}"),
    }
    let first: NodeId = made(&join(&mut w, 0xa1, 0x01, "Mini PC").unwrap());
    let row = node(&w, &first);
    assert_eq!((row.name.as_str(), row.os.as_str(), row.state), ("Mini PC", "Ubuntu 24.04", NodeState::Running));
    // A second machine with the same token is turned away.
    let again = join(&mut w, 0xa1, 0x02, "Second Laptop").unwrap_err();
    assert!(again.to_string().contains("works on one machine"), "{again}");
    assert_eq!(workspace(&w).enrollments[0].joined, vec![first.to_string()]);

    // Another token, used after 15 minutes: expired.
    token(&mut w, false, None, None, 0xa2).unwrap();
    w.pass(JOIN_TOKEN_MS);
    let late = join(&mut w, 0xa2, 0x03, "Late").unwrap_err();
    assert!(late.to_string().contains("expired"), "{late}");
    // A token the hub never made lets nothing in.
    let unknown = join(&mut w, 0xff, 0x04, "Stranger").unwrap_err();
    assert!(unknown.to_string().contains("not one the hub made"), "{unknown}");
    // Only the hub redeems a token.
    let m = w.member();
    let by_member = w.send(m, Command::HubNodeJoined(NodeJoined { digest: digest(0xa2), id: None, name: "x".into(), os: String::new(), public_key: digest(5) })).unwrap_err();
    assert!(matches!(by_member, Rejected::HubOnly { .. }), "{by_member:?}");
}

/// Several machines: until it expires (1 hour or 24 hours), reaches its
/// cap, or is revoked.
#[test]
fn a_multi_machine_token_counts_to_its_cap_until_revoked_or_expired() {
    let mut w = World::new();
    let made_at = w.now;
    let capped = enrollment_of(&token(&mut w, true, Some(Expiry::Hours24), Some(2), 0xb1).unwrap());
    let e = workspace(&w).enrollments.into_iter().find(|e| e.id == capped).unwrap();
    assert_eq!((e.multi, e.expires_at - made_at, e.max_uses), (true, 24 * 60 * 60_000, Some(2)));
    join(&mut w, 0xb1, 0x11, "Lab one").unwrap();
    join(&mut w, 0xb1, 0x12, "Lab two").unwrap();
    let third = join(&mut w, 0xb1, 0x13, "Lab three").unwrap_err();
    assert!(third.to_string().contains("as many times as it allows"), "{third}");

    // No cap: any number, until revoked.
    let open = enrollment_of(&token(&mut w, true, None, None, 0xb2).unwrap());
    for key in 0x20..0x25 {
        join(&mut w, 0xb2, key, &format!("Box {key}")).unwrap();
    }
    w.ok(w.member(), Command::TokenRevoke(OnEnrollment { enrollment: open.clone() }));
    let after = join(&mut w, 0xb2, 0x26, "Too late").unwrap_err();
    assert!(after.to_string().contains("revoked"), "{after}");
    assert!(matches!(w.ok(w.member(), Command::TokenRevoke(OnEnrollment { enrollment: open })).output, Output::Skipped { .. }));

    // The default for several machines is an hour.
    let at = w.now;
    let hour = enrollment_of(&token(&mut w, true, None, None, 0xb3).unwrap());
    assert_eq!(workspace(&w).enrollments.iter().find(|e| e.id == hour).unwrap().expires_at - at, 60 * 60_000);
    w.pass(60 * 60_000);
    assert!(join(&mut w, 0xb3, 0x30, "After an hour").unwrap_err().to_string().contains("expired"));

    // What does not fit is refused.
    for (multi, expires, max, why) in [
        (false, Some(Expiry::Hour1), None, "15 minutes"),
        (true, Some(Expiry::Minutes15), None, "1 hour or 24 hours"),
        (false, None, Some(3), "several machines"),
        (true, None, Some(0), "at least 1"),
    ] {
        let refused = token(&mut w, multi, expires, max, 0xc0).unwrap_err();
        assert!(refused.to_string().contains(why), "{refused}");
    }
    // A token not made by the hub (no digest) is refused.
    let m = w.member();
    let bare = w.send(m, Command::NodeJoinToken(NodeJoinToken::default())).unwrap_err();
    assert!(bare.to_string().contains("made by the hub"), "{bare}");
}

/// A pairing link goes over the tailnet when the hub found it, works once,
/// and pairs the device to the member who made it.
#[test]
fn a_pairing_link_needs_a_way_in_and_pairs_one_device_once() {
    let mut w = World::new();
    let m = w.member();
    let none = w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Tailscale), replaces: None, digest: digest(0xd1) })).unwrap_err();
    assert!(none.to_string().contains("Tailscale was not found"), "{none}");
    w.hub(Command::HubConnectionFound(ConnectionFound {
        host: Some(HubHost { name: "MacBook Pro".into(), os: "macOS 27".into(), capacity: None }),
        local: "http://127.0.0.1:7420".into(),
        tailscale: Some("https://mbp.tail1234.ts.net/".into()),
        ..Default::default()
    }))
    .unwrap();
    let ws = workspace(&w);
    assert_eq!(ws.hub_host.as_ref().map(|h| (h.name.as_str(), h.os.as_str())), Some(("MacBook Pro", "macOS 27")));
    assert_eq!(ws.connection.tailscale.found.as_deref(), Some("https://mbp.tail1234.ts.net"));
    assert_eq!(ws.connection.default_via(), Via::Tailscale);

    let applied = w.ok(w.member(), Command::DevicePairLink(DevicePairLink { via: None, replaces: None, digest: digest(0xd1) }));
    assert!(matches!(applied.output, Output::Enrollment { what: EnrollKind::Device, via: Some(Via::Tailscale), .. }), "{:?}", applied.output);
    let phone: DeviceId = made(&w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0xd1), id: None, name: "iPhone".into(), public_key: digest(0x41), os: String::new(), client: String::new() })).unwrap());
    let row = w.store.find::<Device>(phone.as_str()).unwrap().unwrap();
    assert_eq!(row.member.as_ref(), Some(&w.owner));
    let second = w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0xd1), id: None, name: "iPad".into(), public_key: digest(0x42), os: String::new(), client: String::new() })).unwrap_err();
    assert!(second.to_string().contains("used already"), "{second}");
    // A node token never pairs a device, nor the other way.
    token(&mut w, false, None, None, 0xd2).unwrap();
    assert!(w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0xd2), id: None, name: "x".into(), public_key: digest(0x43), os: String::new(), client: String::new() })).is_err());

    // Tailscale off: the link goes to this machine instead.
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { tailscale: Some(false), ..Default::default() }));
    assert_eq!(workspace(&w).connection.default_via(), Via::Local);
    let m = w.member();
    let off = w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Tailscale), replaces: None, digest: digest(0xd3) })).unwrap_err();
    assert!(off.to_string().contains("Tailscale is off"), "{off}");
}

#[test]
fn the_relay_waits_for_the_hubs_key_and_an_address_of_ones_own_is_checked() {
    let mut w = World::new();
    let m = w.member();
    // A hub that has not said its relay key cannot turn the relay on.
    let relay = w.send(m, Command::WorkspaceSetConnection(SetConnection { relay: Some(true), ..Default::default() })).unwrap_err();
    assert!(relay.to_string().contains("relay key"), "{relay}");
    assert!(!workspace(&w).connection.relay.on);
    let m = w.member();
    let bad = w.send(m, Command::WorkspaceSetConnection(SetConnection { custom: Some("hub.example.com".into()), ..Default::default() })).unwrap_err();
    assert!(bad.to_string().contains("https"), "{bad}");
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { custom: Some("https://hub.example.com/".into()), ..Default::default() }));
    assert_eq!(workspace(&w).connection.custom.as_deref(), Some("https://hub.example.com"));
    // Parsed as an address: odd characters, a name and password, a path, a
    // query or a plain http address off this machine are refused.
    for (given, says) in [
        ("https://hub.example.com/\"<script>", "character"),
        ("https://hub example.com", "character"),
        ("https://hub.example.com/<x>", "character"),
        ("https://hub.example.com/?k=1", "character"),
        ("https://hub.example.com/#k=1", "character"),
        ("https://me:pw@hub.example.com", "no name or password"),
        ("https://hub.example.com/pill", "no path"),
        ("http://hub.example.com", "plain http"),
        ("http://192.168.1.4:7420", "plain http"),
        ("ftp://hub.example.com", "https"),
        ("https://", "https"),
        ("https://hüb.example.com", "character"),
    ] {
        let m = w.member();
        let refused = w.send(m, Command::WorkspaceSetConnection(SetConnection { custom: Some(given.into()), ..Default::default() })).unwrap_err();
        assert!(refused.to_string().contains(says), "{given}: {refused}");
    }
    // On this machine plain http is fine; the address is kept lower case,
    // with its port.
    for (given, kept) in [("http://127.0.0.1:7420", "http://127.0.0.1:7420"), ("http://LOCALHOST:7420/", "http://localhost:7420"), ("HTTPS://Hub.Example.com:8443", "https://hub.example.com:8443")] {
        w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { custom: Some(given.into()), ..Default::default() }));
        assert_eq!(workspace(&w).connection.custom.as_deref(), Some(kept), "{given}");
    }
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { custom: Some(String::new()), ..Default::default() }));
    assert_eq!(workspace(&w).connection.custom, None);
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The node on the hub's machine: paired and named by the hub, with its place.
fn hub_with_node(w: &mut World) -> NodeId {
    let local = pair(w, "MacBook Pro", 0x51);
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some("MacBook Pro".into()) }));
    local
}

fn hub_place(w: &World) -> Place {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.kind == PlaceKind::Node && p.location == Where::Here).unwrap()
}

/// Paused, a node finishes its running turns and takes none; off, its
/// running turns are cut; resumed, the queue goes on.
#[test]
fn a_paused_node_takes_no_new_turn_and_one_turned_off_cuts_its_turns() {
    let mut w = World::new();
    let local = hub_with_node(&mut w);
    let thread = w.thread(None, "Places draft");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(hub_place(&w).id) }));
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Go on".into(), mentions: Vec::new(), execution_target: None, draft: None }));

    let paused = w.ok(w.member(), Command::NodePause(OnNode { node: local.clone() }));
    assert_eq!(events_of(&paused.events, EventKind::NodeStateSet).len(), 1);
    assert_eq!(node(&w, &local).state, NodeState::Paused);
    assert_eq!(hub_place(&w).state, PlaceState::Off, "the machine's place follows its node");
    assert!(matches!(w.hub(wants(&thread)).unwrap().output, Output::Queued { .. }));
    assert!(matches!(w.ok(w.member(), Command::NodePause(OnNode { node: local.clone() })).output, Output::Skipped { .. }));

    // Resumed, the waiting turn starts.
    w.ok(w.member(), Command::NodeResume(OnNode { node: local.clone() }));
    assert_eq!(hub_place(&w).state, PlaceState::On);
    assert_eq!(thread_row(&w, &thread).state, ThreadState::Running, "the queue went on when the node came back");

    // It runs there: turned off, the turn is cut.
    let turn = thread_row(&w, &thread).turn.clone().unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(local.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    let off = w.ok(w.member(), Command::NodeTurnOff(OnNode { node: local.clone() }));
    let set = events_of(&off.events, EventKind::NodeStateSet);
    assert_eq!(set[0].detail["running"], serde_json::json!([thread]));
    let cut = events_of(&off.events, EventKind::ThreadInterruptAsked);
    assert_eq!(cut.len(), 1);
    assert_eq!(cut[0].row.id, thread.to_string());
    assert_eq!(node(&w, &local).state, NodeState::Off);
    // Turned on again from Nodes.
    w.ok(w.member(), Command::NodeResume(OnNode { node: local.clone() }));
    assert_eq!(node(&w, &local).state, NodeState::Running);
    // A revoked node is not paused.
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: local.clone() }));
    assert!(w.refused(w.member(), Command::NodePause(OnNode { node: local })).to_string().contains("revoked"));
}

/// Standalone hub and hub + node, on the same machine: no move.
#[test]
fn the_hub_machine_switches_between_standalone_and_hub_with_node() {
    let mut w = World::new();
    // Standalone: nothing yet. Enabling makes its place, named for the machine.
    w.hub(Command::HubConnectionFound(ConnectionFound { host: Some(HubHost { name: "Mac Studio".into(), os: "macOS 27".into(), capacity: None }), local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    w.ok(w.member(), Command::NodeEnableOnHub(NodeEnableOnHub::default()));
    assert_eq!((hub_place(&w).name.as_str(), hub_place(&w).state), ("Mac Studio", PlaceState::On));
    assert!(matches!(w.ok(w.member(), Command::NodeEnableOnHub(NodeEnableOnHub::default())).output, Output::Skipped { .. }));

    // Its node paired: disabled (paused), the hub stands alone; enabled again.
    let local = pair(&mut w, "Mac Studio", 0x61);
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    w.ok(w.member(), Command::NodeDisableOnHub(NodeDisableOnHub { mode: NodeStop::Pause }));
    assert_eq!((node(&w, &local).state, hub_place(&w).state), (NodeState::Paused, PlaceState::Off));
    w.ok(w.member(), Command::NodeEnableOnHub(NodeEnableOnHub::default()));
    assert_eq!((node(&w, &local).state, hub_place(&w).state), (NodeState::Running, PlaceState::On));
    w.ok(w.member(), Command::NodeDisableOnHub(NodeDisableOnHub { mode: NodeStop::Off }));
    assert_eq!(node(&w, &local).state, NodeState::Off);
}

/// Nothing runs without the hub: paused, every turn waits; resumed, they
/// start. Turned off, the hub runs again when it starts.
#[test]
fn a_paused_hub_holds_every_turn_until_it_resumes() {
    let mut w = World::new();
    let _local = hub_with_node(&mut w);
    let other = pair(&mut w, "Mini PC", 0x71);
    let thread = w.thread(None, "Gateway rate limits");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Go on".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let paused = w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let set = events_of(&paused.events, EventKind::HubStateSet);
    assert_eq!(set[0].detail["state"], "paused");
    assert!(set[0].detail["nodes"].as_array().unwrap().iter().any(|n| n == &serde_json::json!(other)), "it names every node it pauses");
    assert_eq!(workspace(&w).hub_state, HubState::Paused);
    assert!(matches!(w.hub(wants(&thread)).unwrap().output, Output::Queued { .. }));
    w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    assert_eq!(thread_row(&w, &thread).state, ThreadState::Running);

    w.ok(w.member(), Command::WorkspaceTurnOffHub(NoArgs {}));
    assert_eq!(workspace(&w).hub_state, HubState::Off);
    // Started again on its machine: running.
    w.hub(Command::HubConnectionFound(ConnectionFound { host: None, local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert_eq!(workspace(&w).hub_state, HubState::Running);
}

/// The move matrix: to a node's machine (its node keeps running) or a new
/// machine (standalone, or with a new node), and the old machine's node
/// kept, paused or off. A node never moves.
#[test]
fn moving_the_hub_moves_only_the_hub() {
    for old in [OldNode::Keep, OldNode::Pause, OldNode::Off] {
        // To a machine that is a node already.
        let mut w = World::new();
        let local = hub_with_node(&mut w);
        let gmk = pair(&mut w, "Mini PC", 0x81);
        let refused = w.refused(w.member(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: local.clone() }), ..Default::default() }));
        assert!(refused.to_string().contains("already"), "{refused}");
        // A node's machine takes the hub over with a token too.
        let first = w
            .send(w.member(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: gmk.clone() }), old_node: Some(old), digest: digest(0x80), ..Default::default() }))
            .unwrap();
        assert!(matches!(first.output, Output::Enrollment { what: EnrollKind::HubMove, .. }), "{:?}", first.output);
        let moving = workspace(&w).hub_move.unwrap();
        assert_eq!((moving.old_node, moving.keep_node), (old, old == OldNode::Keep));
        assert_eq!(moving.to, gmk.to_string(), "the move names the node's machine");
        let token = workspace(&w).enrollments.iter().find(|e| Some(&e.id) == moving.token.as_ref()).cloned().unwrap();
        assert_eq!(token.expires_at - token.made_at, 24 * 60 * 60_000, "a move's token lasts a day");
        // Another move while it is under way is refused; the same one asked
        // again changes only what becomes of the node left behind.
        let second = w.refused(w.member(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0x8f), ..Default::default() }));
        assert!(second.to_string().contains("under way"), "{second}");
        let other = if old == OldNode::Keep { OldNode::Pause } else { OldNode::Keep };
        let m = w.member();
        let same = w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: gmk.clone() }), old_node: Some(old), ..Default::default() })).unwrap();
        assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
        w.ok(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: gmk.clone() }), old_node: Some(other), ..Default::default() }));
        assert_eq!(workspace(&w).hub_move.unwrap().old_node, other);
        w.ok(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: gmk.clone() }), old_node: Some(old), ..Default::default() }));
        assert_eq!(workspace(&w).enrollments.iter().filter(|e| e.kind == EnrollKind::HubMove).count(), 1, "asked again, no second token");
        // An address is not how a node's machine is known; its token is.
        assert!(matches!(w.hub(Command::HubMoved(HubMoved { at: "https://gmk.example.com".into(), digest: None })).unwrap().output, Output::Skipped { .. }));
        w.hub(Command::HubMoved(HubMoved { at: "https://gmk.example.com".into(), digest: Some(digest(0x80)) })).unwrap();
        let now = workspace(&w);
        assert_eq!(now.local_node.as_ref(), Some(&gmk), "the machine's own node is the hub's now");
        assert_eq!(node(&w, &gmk).state, NodeState::Running, "its node keeps running");
        assert_eq!(node(&w, &local).state, old.state(), "the node left behind stays on its machine");
        assert!(!node(&w, &local).revoked);
    }

    // To a new machine: a token it takes the hub over with, once.
    let mut w = World::new();
    let _local = hub_with_node(&mut w);
    let m = w.member();
    let applied = w.send(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::WithNode }), digest: digest(0x91), ..Default::default() })).unwrap();
    assert!(matches!(applied.output, Output::Enrollment { what: EnrollKind::HubMove, .. }), "{:?}", applied.output);
    // Asked again (a wizard's later step): no second token, and the move
    // does not start on its own.
    let again = w.send(w.member(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::WithNode }), old_node: Some(OldNode::Pause), ..Default::default() })).unwrap();
    assert!(matches!(again.output, Output::Done), "{:?}", again.output);
    assert_eq!(workspace(&w).enrollments.iter().filter(|e| e.kind == EnrollKind::HubMove).count(), 1);
    assert_eq!(workspace(&w).hub_move.as_ref().unwrap().old_node, OldNode::Pause);
    // Another token is not the move's.
    assert!(matches!(w.hub(Command::HubMoved(HubMoved { at: "https://new.example.com".into(), digest: Some(digest(0x92)) })).unwrap().output, Output::Skipped { .. }));
    w.hub(Command::HubMoved(HubMoved { at: "https://new.example.com".into(), digest: Some(digest(0x91)) })).unwrap();
    let now = workspace(&w);
    assert!(now.hub_move.is_none() && now.local_node.is_none());
    assert!(now.enrollments.iter().find(|e| e.kind == EnrollKind::HubMove).unwrap().usable(w.now).is_err(), "used once");

    // A move called off revokes its token.
    let m = w.member();
    w.send(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0x93), ..Default::default() })).unwrap();
    w.ok(w.member(), Command::WorkspaceMoveHub(HubMoveTo::default()));
    assert!(workspace(&w).enrollments.iter().find(|e| e.digest == digest(0x93)).unwrap().revoked);

    // A standalone hub leaves no node behind: whatever was asked, nothing changes there.
    let mut w = World::new();
    let gmk = pair(&mut w, "Mini PC", 0x94);
    w.ok(w.member(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: gmk }), old_node: Some(OldNode::Off), digest: digest(0x95), ..Default::default() }));
    assert_eq!(workspace(&w).hub_move.unwrap().old_node, OldNode::Keep);
}

/// The hub that moved away takes no more commands: no member's, and none
/// of its own that lets a machine or a screen in, starts a turn, or makes
/// it the hub again.
#[test]
fn a_demoted_hub_refuses_every_command_but_its_own() {
    let mut w = World::new();
    // Demoted only while a move is under way.
    assert!(w.hub(Command::HubDemoted(HubDemoted { to: "a new machine".into(), export_id: "e0".into() })).is_err());
    let m = w.member();
    w.send(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xa1), ..Default::default() })).unwrap();
    // The record the snapshot carries is copied now, before the demotion.
    let copy = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert!(copy.moved_to.is_none(), "the copy that moves is not demoted");
    w.hub(Command::HubDemoted(HubDemoted { to: "a new machine".into(), export_id: "e1".into() })).unwrap();
    let now = workspace(&w);
    assert_eq!((now.moved_to.as_deref(), now.hub_state), (Some("a new machine"), HubState::Paused), "demoted and paused in one step");
    let refused = w.refused(w.member(), Command::WorkspaceRename(Named { name: "Other".into() }));
    assert!(refused.to_string().contains("moved to a new machine"), "{refused}");
    // Calling the move off is a member's command: refused too.
    assert!(w.refused(w.member(), Command::WorkspaceMoveHub(HubMoveTo::default())).to_string().contains("moved to"));
    // Its own commands that let anyone in or start work are refused.
    let joined = w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(0xa2), id: None, name: "Late".into(), public_key: digest(0xa3), os: "Linux".into() }));
    assert!(joined.unwrap_err().to_string().contains("moved to"), "no node joins a demoted hub");
    let device = w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0xa4), id: None, name: "Phone".into(), public_key: digest(0xa5), os: String::new(), client: String::new() }));
    assert!(device.unwrap_err().to_string().contains("moved to"), "no screen pairs with a demoted hub");
    let asked = screen_shows(&mut w, 0xa4, 0xa6);
    assert!(asked.unwrap_err().to_string().contains("moved to"), "no screen waits for approval on a demoted hub");
    // With the move's token it is never the hub again.
    let back = w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xa1)) }));
    assert!(back.unwrap_err().to_string().contains("moved to"), "the demoted copy refuses hub.moved");
    assert!(workspace(&w).moved_to.is_some());
}

/// The copy that moved finishes the move with the token, and runs.
#[test]
fn the_copy_that_moved_takes_the_hub_over_with_its_token() {
    let mut w = World::new();
    let m = w.member();
    w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xb1), ..Default::default() })).unwrap();
    w.ok(m, Command::WorkspacePauseHub(NoArgs {}));
    w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xb1)) })).unwrap();
    let now = workspace(&w);
    assert!(now.hub_move.is_none() && now.moved_to.is_none());
    assert_eq!(now.hub_state, HubState::Running, "paused for the snapshot, it runs where it moved");
}

/// TEAR-W8-FU1 F3: the hub that moved started with the token, committed
/// `hub.moved` and stopped before it removed what `move-in` left. Its next
/// start, shown the same token, is let through (the move is done here),
/// spending nothing again; every token that is not that one is still
/// refused, as is the copy left behind.
#[test]
fn a_move_finished_here_lets_a_later_start_with_its_token_through() {
    let now = |w: &World| w.now;
    let mut w = World::new();
    let m = w.member();
    w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xc1), ..Default::default() })).unwrap();
    // The snapshot is made here: the copy that moves, before any demotion.
    let snapshot = workspace(&w);
    assert_eq!(pill_record::hub_move_refused(Some(&snapshot), "", Some(&digest(0xc1)), now(&w)), None, "the move is under way: taken");
    assert!(!pill_record::hub_move_already_done(Some(&snapshot), Some(&digest(0xc1))), "not done yet");

    w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xc1)) })).unwrap();
    let moved = workspace(&w);
    let uses = |ws: &Workspace| ws.enrollments.iter().find(|e| e.digest == digest(0xc1)).unwrap().uses;
    assert_eq!(uses(&moved), 1);
    // Started again with `move.json` still there: through, as done.
    assert!(pill_record::hub_move_already_done(Some(&moved), Some(&digest(0xc1))));
    assert!(pill_record::hub_move_already_done(Some(&moved), Some(&digest(0xc1).to_uppercase())), "a digest is hex either way");
    assert_eq!(pill_record::hub_move_refused(Some(&moved), "", Some(&digest(0xc1)), now(&w)), None, "a start after a crash is not refused");
    // Applied again it is still not done twice: the token is spent once.
    assert!(matches!(w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xc1)) })).unwrap().output, Output::Skipped { .. }));
    assert_eq!(uses(&workspace(&w)), 1, "spent once");
    // Any other token is refused still, and none at all.
    assert!(pill_record::hub_move_refused(Some(&moved), "", Some(&digest(0xc2)), now(&w)).is_some(), "another token");
    assert!(!pill_record::hub_move_already_done(Some(&moved), None) && !pill_record::hub_move_already_done(Some(&moved), Some("")));
    assert!(!pill_record::hub_move_already_done(None, Some(&digest(0xc1))));

    // A new move under way: the old token is not the hub's way in again.
    w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xc3), ..Default::default() })).unwrap();
    let moving = workspace(&w);
    assert!(!pill_record::hub_move_already_done(Some(&moving), Some(&digest(0xc1))), "another move is under way");
    assert!(pill_record::hub_move_refused(Some(&moving), "", Some(&digest(0xc1)), now(&w)).is_some());
    // The copy that move leaves behind, demoted: refused whatever it shows.
    w.hub(Command::HubDemoted(HubDemoted { to: "a new machine".into(), export_id: "e2".into() })).unwrap();
    let left = workspace(&w);
    assert!(!pill_record::hub_move_already_done(Some(&left), Some(&digest(0xc1))));
    let why = pill_record::hub_move_refused(Some(&left), "", Some(&digest(0xc1)), now(&w)).expect("refused");
    assert!(why.contains("demoted"), "{why}");

    // A token revoked (a move called off) or never used is no way in.
    let mut w = World::new();
    let m = w.member();
    w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xc4), ..Default::default() })).unwrap();
    w.ok(m, Command::WorkspaceMoveHub(HubMoveTo::default()));
    let off = workspace(&w);
    assert!(!pill_record::hub_move_already_done(Some(&off), Some(&digest(0xc4))), "revoked and unused");
    assert!(pill_record::hub_move_refused(Some(&off), "", Some(&digest(0xc4)), now(&w)).is_some());

    // A used token revoked afterwards is no way in either (m7).
    let mut w = World::new();
    let m = w.member();
    w.send(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xc5), ..Default::default() })).unwrap();
    w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xc5)) })).unwrap();
    let mut revoked = workspace(&w);
    assert!(pill_record::hub_move_already_done(Some(&revoked), Some(&digest(0xc5))));
    revoked.enrollments.iter_mut().filter(|e| e.digest == digest(0xc5)).for_each(|e| e.revoked = true);
    assert!(revoked.enrollments.iter().any(|e| e.digest == digest(0xc5) && e.uses > 0 && e.revoked));
    assert!(!pill_record::hub_move_already_done(Some(&revoked), Some(&digest(0xc5))), "used, then revoked");
}

/// TEAR-W8-FU1 P2-1: the spent token of the last move is kept past
/// enrollment pruning, so a start shown it two days on (a token left in
/// the service's environment) still finds the move done.
#[test]
fn the_last_moves_spent_token_outlives_enrollment_pruning() {
    let mut w = World::new();
    let m = w.member();
    w.send(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xd1), ..Default::default() })).unwrap();
    w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xd1)) })).unwrap();
    // Another spent token, as any pairing leaves: dropped by the same prune.
    token(&mut w, false, None, None, 0xd2).unwrap();
    let revoked = enrollment_of(&token(&mut w, false, None, None, 0xd3).unwrap());
    w.ok(w.member(), Command::TokenRevoke(OnEnrollment { enrollment: revoked }));
    w.pass(49 * 3_600_000);
    // Any pairing step prunes spent tokens.
    token(&mut w, false, None, None, 0xd4).unwrap();
    let ws = workspace(&w);
    assert!(ws.enrollments.iter().any(|e| e.digest == digest(0xd1)), "the last move's token is kept");
    assert!(!ws.enrollments.iter().any(|e| e.digest == digest(0xd3)), "a revoked join token a day past is dropped");
    assert!(pill_record::hub_move_already_done(Some(&ws), Some(&digest(0xd1))));
    assert_eq!(pill_record::hub_move_refused(Some(&ws), "", Some(&digest(0xd1)), w.now), None, "a start two days on is not refused");
}

/// TEAR-W8-FU2 r6: the last move's token is the newest by the order the
/// record made them in. Revoking it revives no earlier move's spent token,
/// and a `made_at` another machine's clock set ahead never makes an
/// earlier token the last.
#[test]
fn the_last_moves_token_is_by_record_order_and_its_revocation_revives_none() {
    let mut w = World::new();
    let m = w.member();
    for n in [0xf1u8, 0xf2] {
        w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(n), ..Default::default() })).unwrap();
        w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(n)) })).unwrap();
        w.pass(60_000);
    }
    let ws = workspace(&w);
    assert!(pill_record::hub_move_already_done(Some(&ws), Some(&digest(0xf2))) && !pill_record::hub_move_already_done(Some(&ws), Some(&digest(0xf1))));

    // The last token revoked: neither is a way in, the earlier not revived.
    let mut revoked = ws.clone();
    revoked.enrollments.iter_mut().filter(|e| e.digest == digest(0xf2)).for_each(|e| e.revoked = true);
    assert!(!pill_record::hub_move_already_done(Some(&revoked), Some(&digest(0xf2))));
    assert!(!pill_record::hub_move_already_done(Some(&revoked), Some(&digest(0xf1))), "an earlier spent token is never revived");
    assert!(pill_record::hub_move_refused(Some(&revoked), "", Some(&digest(0xf1)), w.now).is_some());

    // The earlier token's `made_at` set far ahead (another machine's
    // clock): the record's order still says which is the last.
    let mut skewed = ws.clone();
    skewed.enrollments.iter_mut().filter(|e| e.digest == digest(0xf1)).for_each(|e| e.made_at += 30 * 86_400_000);
    assert!(pill_record::hub_move_already_done(Some(&skewed), Some(&digest(0xf2))), "the last made, whatever the clocks say");
    assert!(!pill_record::hub_move_already_done(Some(&skewed), Some(&digest(0xf1))));
}

/// TEAR-W8-FU1 m3: only the last move's token is a way in again. After a
/// second move into the same record, the first move's spent token is
/// refused.
#[test]
fn an_earlier_moves_spent_token_is_refused_after_a_later_move() {
    let mut w = World::new();
    let m = w.member();
    w.send(m.clone(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xe1), ..Default::default() })).unwrap();
    w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xe1)) })).unwrap();
    assert!(pill_record::hub_move_already_done(Some(&workspace(&w)), Some(&digest(0xe1))));
    w.pass(60_000);
    w.send(m, Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::New { mode: NewMachine::Standalone }), digest: digest(0xe2), ..Default::default() })).unwrap();
    w.hub(Command::HubMoved(HubMoved { at: String::new(), digest: Some(digest(0xe2)) })).unwrap();
    let ws = workspace(&w);
    assert!(pill_record::hub_move_already_done(Some(&ws), Some(&digest(0xe2))), "the last move's token");
    assert!(!pill_record::hub_move_already_done(Some(&ws), Some(&digest(0xe1))), "not an earlier move's");
    assert!(pill_record::hub_move_refused(Some(&ws), "", Some(&digest(0xe1)), w.now).is_some());
}

#[test]
fn sandbox_providers_show_only_what_they_report() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = workspace(&w).sandbox_providers[0].clone();
    assert_eq!((boat.name.as_str(), boat.credential.as_deref()), ("boat.dev", Some("boat-api-key")));
    assert_eq!(boat.setup_url.as_deref(), Some("https://boat.dev/dashboard"), "a built-in place links out to its setup");
    assert!(boat.fields.live_sandboxes && boat.fields.stop_action && boat.fields.warm_bases && boat.fields.owning_thread && boat.fields.resources && !boat.fields.image);
    assert!(w.refused(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: None, fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false })).to_string().contains("added already"));
    assert!(w.refused(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "nowhere".into(), name: None, credential: None, fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false })).to_string().contains("not an integrated provider"));
    // A custom plugin's fields come from its `describe`, read by the hub.
    let unchecked = w.refused(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab Docker".into()), credential: None, fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    assert!(unchecked.to_string().contains("checked by the hub"), "{unchecked}");
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab Docker".into()), credential: None, fields: Some(SandboxFields { active_count: true, ..Default::default() }), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let lab = workspace(&w).sandbox_providers[1].clone();
    assert!(lab.setup_url.is_none() && lab.tier.is_none());
    let stop = w.refused(w.member(), Command::SandboxStop(SandboxStop { provider: lab.id.clone(), sandbox: "s1".into(), kill: false, said: None }));
    assert!(stop.to_string().contains("does not offer stopping"), "{stop}");
    let stopped = w.ok(w.member(), Command::SandboxStop(SandboxStop { provider: boat.id.clone(), sandbox: "bt-12ab".into(), kill: true, said: None }));
    assert_eq!(events_of(&stopped.events, EventKind::SandboxStopped)[0].detail["kill"], true);
    // Woken only at a provider that can wake a stopped sandbox, and only
    // by a member.
    let wake = w.refused(w.member(), Command::SandboxWake(SandboxWake { provider: lab.id.clone(), sandbox: "s1".into(), said: None }));
    assert!(wake.to_string().contains("cannot wake"), "{wake}");
    let woken = w.ok(w.member(), Command::SandboxWake(SandboxWake { provider: boat.id.clone(), sandbox: " bt-12ab ".into(), said: Some("running".into()) }));
    let event = &events_of(&woken.events, EventKind::SandboxWoken)[0].detail;
    assert_eq!((event["sandbox"].as_str(), event["said"].as_str()), (Some("bt-12ab"), Some("running")));
    assert!(w.refused(w.member(), Command::SandboxWake(SandboxWake { provider: boat.id.clone(), sandbox: "  ".into(), said: None })).to_string().contains("sandbox"));
    w.hub(Command::HubSandboxCounted(SandboxCounted { provider: lab.id.clone(), count: 9 })).unwrap();
    assert_eq!(workspace(&w).sandbox_providers[1].count, Some(9));
    w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: lab.id }));
    assert_eq!(workspace(&w).sandbox_providers.len(), 1);
}

/// On the tailnet and at an address of the owner's own: a pairing link
/// goes over the tailnet unless the owner said not to prefer it.
#[test]
fn a_pairing_link_prefers_the_tailnet_only_while_the_owner_does() {
    let mut w = World::new();
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), tailscale: Some("https://mbp.tail1234.ts.net".into()), ..Default::default() })).unwrap();
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { custom: Some("https://hub.example.com".into()), ..Default::default() }));
    assert_eq!(workspace(&w).connection.default_via(), Via::Tailscale);
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { prefer_tailnet: Some(false), ..Default::default() }));
    assert_eq!(workspace(&w).connection.default_via(), Via::Custom);
    let link = w.ok(w.member(), Command::DevicePairLink(DevicePairLink { via: None, replaces: None, digest: digest(0xa1) }));
    assert!(matches!(link.output, Output::Enrollment { via: Some(Via::Custom), .. }), "{:?}", link.output);
}

/// Tailscale that runs and serves nothing to the hub gives no tailnet
/// address: the one line that serves it instead. Served, the line goes.
#[test]
fn tailscale_not_serving_the_hub_gives_its_setup_line_and_no_link() {
    let mut w = World::new();
    let setup = tailscale_setup(7420);
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), tailscale: None, tailscale_setup: Some(setup.clone()), ..Default::default() })).unwrap();
    let ws = workspace(&w);
    assert_eq!((ws.connection.tailscale.found.as_deref(), ws.connection.tailscale.setup.as_deref()), (None, Some(setup.as_str())));
    assert!(!ws.connection.tailscale.ready());
    let m = w.member();
    let none = w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Tailscale), replaces: None, digest: digest(0xa2) })).unwrap_err();
    assert!(none.to_string().contains("Tailscale"), "{none}");
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), tailscale: Some("https://mbp.tail1234.ts.net".into()), tailscale_setup: Some(setup), ..Default::default() })).unwrap();
    let ws = workspace(&w);
    assert!(ws.connection.tailscale.ready());
    assert_eq!(ws.connection.tailscale.setup, None);
}

/// The local network: found while the hub listens beyond its machine, its
/// setup line while it listens on loopback alone, the owner's to turn off,
/// and never a way a pairing link goes (it is plain http).
#[test]
fn the_local_network_is_found_set_up_turned_off_and_never_carries_a_pairing_link() {
    let mut w = World::new();
    let setup = lan_setup(7420);
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), lan_setup: Some(setup.clone()), ..Default::default() })).unwrap();
    let ws = workspace(&w);
    assert_eq!((ws.connection.lan.found.as_deref(), ws.connection.lan.setup.as_deref()), (None, Some(setup.as_str())));

    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), lan: Some("http://192.168.1.20:7420/".into()), lan_setup: Some(setup), ..Default::default() })).unwrap();
    let ws = workspace(&w);
    assert_eq!(ws.connection.lan.found.as_deref(), Some("http://192.168.1.20:7420"));
    assert_eq!(ws.connection.lan.setup, None, "found: nothing left to set up");
    assert_eq!(ws.connection.default_via(), Via::Local, "never the default");
    assert_eq!(workspace(&w).connection.base(Via::Lan).as_deref(), Some("http://192.168.1.20:7420"));
    let m = w.member();
    let never = w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Lan), replaces: None, digest: digest(0xb2) })).unwrap_err();
    assert!(never.to_string().contains("in the clear"), "{never}");

    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { lan: Some(false), ..Default::default() }));
    assert!(!workspace(&w).connection.lan.on);
    assert!(!workspace(&w).connection.lan.ready() && workspace(&w).connection.base(Via::Lan).is_none());
    let m = w.member();
    let again = w.send(m, Command::WorkspaceSetConnection(SetConnection { lan: Some(false), ..Default::default() })).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);

    // The hub restarts listening on loopback alone: not found, and set up again.
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), lan_setup: Some(lan_setup(7420)), ..Default::default() })).unwrap();
    let ws = workspace(&w);
    assert_eq!(ws.connection.lan.found, None);
    assert!(!ws.connection.lan.on, "the owner's choice stays");
}

fn pairing_id(w: &World) -> PairingId {
    IdGen::new().id(w.now)
}

/// The hub's request for a screen that showed link `token`.
fn screen_shows(w: &mut World, token: u8, key: u8) -> Result<PairingId, Rejected> {
    screen_shows_to(w, token, key, false)
}

/// The same, to a hub in review mode (`review`) or not.
fn screen_shows_to(w: &mut World, token: u8, key: u8, review: bool) -> Result<PairingId, Rejected> {
    let request = pairing_id(w);
    w.hub(Command::HubPairingRequested(PairingRequested {
        request: request.clone(),
        digest: digest(token),
        name: "Pixel 9".into(),
        os: "Android 17".into(),
        client: "Chrome".into(),
        public_key: digest(key),
        review,
    }))
    .map(|_| request)
}

fn request_of(w: &World, id: &PairingId) -> PairingRequest {
    workspace(w).pairing_requests.into_iter().find(|r| &r.id == id).unwrap()
}

fn link(w: &mut World, n: u8) -> EnrollmentId {
    let m = w.member();
    let applied = w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Local), replaces: None, digest: digest(n) })).unwrap();
    match applied.output {
        Output::Enrollment { enrollment, .. } => enrollment,
        other => panic!("{other:?}"),
    }
}

fn local_hub(w: &mut World) {
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
}

/// A screen that shows a good link waits for a member: the link is held
/// for it (no second screen), and approved it is paired as the device of
/// the member who made the link, with its system and client, once.
#[test]
fn a_waiting_screen_is_paired_when_the_member_who_made_the_link_approves_it() {
    let mut w = World::new();
    local_hub(&mut w);
    let made_link = link(&mut w, 0xb1);
    let request = screen_shows(&mut w, 0xb1, 0x91).unwrap();
    let waiting = request_of(&w, &request);
    assert_eq!((waiting.state, waiting.name.as_str(), waiting.os.as_str(), waiting.client.as_str()), (PairingState::Waiting, "Pixel 9", "Android 17", "Chrome"));
    assert_eq!(waiting.enrollment, made_link);
    assert_eq!(waiting.expires_at, w.now + PAIRING_WAIT_MS);
    // The link is held: a second screen with it is refused, and no device
    // is paired yet.
    let second = screen_shows(&mut w, 0xb1, 0x92).unwrap_err();
    assert!(second.to_string().contains("used already"), "{second}");
    assert!(w.store.all::<Device>().unwrap().is_empty());

    // Only a member approves it: someone who is none is told no. (A record
    // holds one member today; the reducer also refuses a member who did not
    // make the link.)
    let stranger = Actor::Member { member: IdGen::new().id(w.now) };
    let not_theirs = w.refused(stranger, Command::DeviceApprovePairing(OnPairing { request: request.clone() }));
    assert!(not_theirs.to_string().contains("not a member"), "{not_theirs}");
    let agent = w.thread(None, "A helper");
    let raised = w.send(World::agent(&agent), Command::DeviceApprovePairing(OnPairing { request: request.clone() }));
    assert!(!matches!(raised.as_ref().map(|a| &a.output), Ok(Output::Created { .. })), "an agent pairs no device: {raised:?}");

    let approved = w.ok(w.member(), Command::DeviceApprovePairing(OnPairing { request: request.clone() }));
    assert_eq!(events_of(&approved.events, EventKind::PairingApproved).len(), 1);
    let device: DeviceId = made(&approved);
    let row = w.store.find::<Device>(device.as_str()).unwrap().unwrap();
    assert_eq!((row.member.as_ref(), row.name.as_str(), row.os.as_str(), row.client.as_str()), (Some(&w.owner), "Pixel 9", "Android 17", "Chrome"));
    assert_eq!(row.public_key, digest(0x91));
    let done = request_of(&w, &request);
    assert_eq!((done.state, done.device.as_ref(), done.decided_by.as_ref()), (PairingState::Approved, Some(&device), Some(&w.owner)));
    let e = workspace(&w).enrollments.into_iter().find(|e| e.id == made_link).unwrap();
    assert_eq!((e.uses, e.joined.clone()), (1, vec![device.to_string()]));
    // Once: again is skipped, a deny after it refused, the link spent.
    assert!(matches!(w.ok(w.member(), Command::DeviceApprovePairing(OnPairing { request: request.clone() })).output, Output::Skipped { .. }));
    let late = w.refused(w.member(), Command::DeviceDenyPairing(OnPairing { request: request.clone() }));
    assert!(late.to_string().contains("revoke its device"), "{late}");
    assert!(screen_shows(&mut w, 0xb1, 0x93).unwrap_err().to_string().contains("used already"));
}

/// Denied, or not answered in time, a screen is not paired and its link is
/// revoked. An approval after the wait is refused.
#[test]
fn a_denied_or_unanswered_screen_is_not_paired_and_its_link_is_revoked() {
    let mut w = World::new();
    local_hub(&mut w);
    let denied_link = link(&mut w, 0xc1);
    let request = screen_shows(&mut w, 0xc1, 0x94).unwrap();
    // A member turns a screen away; someone who is none cannot.
    let stranger = Actor::Member { member: IdGen::new().id(w.now) };
    let refused = w.refused(stranger, Command::DeviceDenyPairing(OnPairing { request: request.clone() }));
    assert!(refused.to_string().contains("not a member"), "{refused}");
    let denied = w.ok(w.member(), Command::DeviceDenyPairing(OnPairing { request: request.clone() }));
    assert_eq!(events_of(&denied.events, EventKind::PairingDenied).len(), 1);
    assert_eq!(request_of(&w, &request).state, PairingState::Denied);
    assert!(workspace(&w).enrollments.iter().find(|e| e.id == denied_link).unwrap().revoked);
    let refused = w.refused(w.member(), Command::DeviceApprovePairing(OnPairing { request: request.clone() }));
    assert!(refused.to_string().contains("denied"), "{refused}");
    assert!(matches!(w.ok(w.member(), Command::DeviceDenyPairing(OnPairing { request: request.clone() })).output, Output::Skipped { .. }));
    assert!(screen_shows(&mut w, 0xc1, 0x95).unwrap_err().to_string().contains("revoked"));
    assert!(w.store.all::<Device>().unwrap().is_empty());

    // Unanswered: past its wait an approval is refused, and the hub ends it.
    link(&mut w, 0xc2);
    let late = screen_shows(&mut w, 0xc2, 0x96).unwrap();
    w.pass(PAIRING_WAIT_MS);
    let refused = w.refused(w.member(), Command::DeviceApprovePairing(OnPairing { request: late.clone() }));
    assert!(refused.to_string().contains("expired"), "{refused}");
    let ended = w.hub(Command::HubPairingEnded(PairingEnded { request: late.clone(), why: "nobody approved it in time".into() })).unwrap();
    assert_eq!(events_of(&ended.events, EventKind::PairingEnded).len(), 1);
    assert_eq!(request_of(&w, &late).state, PairingState::Ended);
    assert!(matches!(w.hub(Command::HubPairingEnded(PairingEnded { request: late, why: String::new() })).unwrap().output, Output::Skipped { .. }));
    assert!(w.store.all::<Device>().unwrap().is_empty());
    // Answered ones are dropped some minutes on, when the next screen asks.
    w.pass(PAIRING_KEPT_MS);
    link(&mut w, 0xc3);
    screen_shows(&mut w, 0xc3, 0x97).unwrap();
    assert_eq!(workspace(&w).pairing_requests.len(), 1);
}

/// A new link revokes the one it replaces, unless a screen waits on it;
/// another link (another screen's) is left alone.
#[test]
fn a_new_pairing_link_revokes_the_one_it_replaces() {
    let mut w = World::new();
    local_hub(&mut w);
    let first = link(&mut w, 0xe1);
    let elsewhere = link(&mut w, 0xe4);
    let m = w.member();
    let second = match w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Local), replaces: Some(first.clone()), digest: digest(0xe2) })).unwrap().output {
        Output::Enrollment { enrollment, .. } => enrollment,
        other => panic!("{other:?}"),
    };
    let ws = workspace(&w);
    let revoked = |id: &EnrollmentId| ws.enrollments.iter().find(|e| &e.id == id).unwrap().revoked;
    assert!(revoked(&first), "replaced");
    assert!(!revoked(&elsewhere), "another screen's link stays");
    let request = screen_shows(&mut w, 0xe2, 0x98).unwrap();
    let m = w.member();
    let third = match w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Local), replaces: Some(second.clone()), digest: digest(0xe3) })).unwrap().output {
        Output::Enrollment { enrollment, .. } => enrollment,
        other => panic!("{other:?}"),
    };
    let ws = workspace(&w);
    let revoked = |id: &EnrollmentId| ws.enrollments.iter().find(|e| &e.id == id).unwrap().revoked;
    assert!(!revoked(&second), "a screen waits on it");
    assert!(!revoked(&third));
    // The waiting screen is still let in.
    made::<DeviceId>(&w.ok(w.member(), Command::DeviceApprovePairing(OnPairing { request })));
}

/// A member revokes their own devices; someone who is no member none.
#[test]
fn a_member_revokes_only_their_own_devices() {
    let mut w = World::new();
    let phone: DeviceId = made(&w.ok(w.member(), Command::DevicePair(DevicePair { id: None, name: "Phone".into(), public_key: digest(0x99) })));
    let stranger = Actor::Member { member: IdGen::new().id(w.now) };
    let refused = w.refused(stranger, Command::DeviceRevoke(OnDevice { device: phone.clone() }));
    assert!(refused.to_string().contains("not a member"), "{refused}");
    w.ok(w.member(), Command::DeviceRevoke(OnDevice { device: phone.clone() }));
    assert!(w.store.find::<Device>(phone.as_str()).unwrap().unwrap().revoked);
}

/// A provider is changed in place: its name, its key's name and whether
/// heavy jobs go to it; its id stays.
#[test]
fn a_sandbox_provider_is_changed_in_place() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let boat = workspace(&w).sandbox_providers[0].clone();
    assert!(boat.use_for_heavy_jobs);
    let update = |name: Option<&str>, credential: Option<&str>, heavy: Option<bool>| {
        Command::SandboxProviderUpdate(SandboxProviderUpdate { provider: boat.id.clone(), name: name.map(Into::into), credential: credential.map(Into::into), key: None, use_for_heavy_jobs: heavy, ..limits_unchanged() })
    };
    let applied = w.ok(w.member(), update(Some("Boat"), Some("sandbox:boat.dev-2"), Some(false)));
    let said = events_of(&applied.events, EventKind::SandboxProviderUpdated);
    assert_eq!(said[0].detail["changed"], serde_json::json!(["name", "credential", "use_for_heavy_jobs"]));
    let now = workspace(&w).sandbox_providers[0].clone();
    assert_eq!((now.id, now.name.as_str(), now.credential.as_deref(), now.use_for_heavy_jobs), (boat.id.clone(), "Boat", Some("sandbox:boat.dev-2"), false));
    assert!(matches!(w.ok(w.member(), update(Some("Boat"), None, Some(false))).output, Output::Skipped { .. }));
    let thread = w.thread(None, "A helper");
    assert!(!matches!(w.ok(World::agent(&thread), update(None, None, Some(true))).output, Output::Done), "a thread's change is asked of the member");
    let gone = w.refused(w.member(), Command::SandboxProviderUpdate(SandboxProviderUpdate { provider: SandboxProviderId::parse("sbx_01JD0000000000000000000099").unwrap(), name: None, credential: None, key: None, use_for_heavy_jobs: Some(true), ..limits_unchanged() }));
    assert!(gone.to_string().contains("no such sandbox provider"), "{gone}");
}

/// A provider's name is said in job and status lines: one carrying a
/// control character, a line break or an invisible mark is refused when it
/// is added, attached or renamed, and nothing is kept; plain text with
/// spaces, punctuation and any script passes.
#[test]
fn a_sandbox_providers_name_holds_no_control_character() {
    let mut w = World::new();
    let add = |plugin: &str, name: &str| Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: plugin.into(), name: Some(name.into()), credential: None, fields: Some(SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false });
    let attach = |name: &str| {
        let checked = PluginChecked::Sandbox { program: "/opt/plugins/lab/run".into(), name: name.into(), fields: SandboxFields::default(), capabilities: Default::default(), setup_url: None, tier: None };
        Command::PluginAttach(PluginAttach { kind: PluginAttachKind::Sandbox, path: "/opt/plugins/lab".into(), name: None, credential: None, key: None, use_for_heavy_jobs: false, checked: Some(checked) })
    };
    // Inside the name: at its ends a line break or separator is trimmed
    // away, as any space is, before the name is kept.
    let bad = ["Lab\nsandbox: on boat.dev", "La\rb", "\u{1b}[2KLab", "Lab\u{9b}", "Lab\u{202E}", "Lab\u{2028}x"];
    for name in bad {
        let refused = w.refused(w.member(), add("/opt/pill-sandbox-lab", name));
        assert!(refused.to_string().contains("control or invisible character"), "{name:?}: {refused}");
        let refused = w.refused(w.member(), attach(name));
        assert!(refused.to_string().contains("control or invisible character"), "{name:?}: {refused}");
    }
    let integrated = w.refused(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: Some("boat\u{1b}]0;x\u{7}".into()), credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    assert!(integrated.to_string().contains("control or invisible character"), "{integrated}");
    assert!(workspace(&w).sandbox_providers.is_empty(), "nothing is kept");

    w.ok(w.member(), add("/opt/pill-sandbox-lab", "  My lab (eu-west, #2) – Café 沙箱  "));
    let lab = workspace(&w).sandbox_providers[0].clone();
    assert_eq!(lab.name, "My lab (eu-west, #2) – Café 沙箱");
    let rename = |name: &str| Command::SandboxProviderUpdate(SandboxProviderUpdate { provider: lab.id.clone(), name: Some(name.into()), ..limits_unchanged() });
    for name in bad {
        let refused = w.refused(w.member(), rename(name));
        assert!(refused.to_string().contains("control or invisible character"), "{name:?}: {refused}");
    }
    assert_eq!(workspace(&w).sandbox_providers[0].name, lab.name, "a refused rename keeps the old name");
    w.ok(w.member(), rename("Lab two\r\n"));
    assert_eq!(workspace(&w).sandbox_providers[0].name, "Lab two", "a trailing line break is trimmed away");
    w.ok(w.member(), rename("Lab \u{1F468}\u{200D}\u{1F4BB}"));
    assert_eq!(workspace(&w).sandbox_providers[0].name, "Lab \u{1F468}\u{200D}\u{1F4BB}", "an emoji sequence's joiner is plain text");
}

/// What a provider's plugin says of itself now is taken by its row, in
/// place: an integrated provider kept from before its plugin reported warm
/// bases, and a custom one upgraded since it was added. Said again, nothing
/// changes; only the hub says it; an inbound mode no plugin could be given
/// is never kept; its setup page and plan stay.
#[test]
fn a_providers_fields_and_capabilities_follow_what_its_plugin_says_now() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let old = SandboxFields { active_count: true, live_sandboxes: true, ..Default::default() };
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab".into()), credential: None, fields: Some(old), capabilities: None, key: None, setup_url: Some("https://lab.example/keys".into()), tier: None, use_for_heavy_jobs: false }));
    let (boat, lab) = (workspace(&w).sandbox_providers[0].clone(), workspace(&w).sandbox_providers[1].clone());
    assert!(lab.capabilities.is_empty() && !lab.fields.warm_bases);

    // boat.dev, as its plugin (`pill-sandbox-boat describe`) says it now:
    // `isolated` from its `create`, and no `closed_inbound` of its own.
    let boat_fields = SandboxFields { active_count: true, live_sandboxes: true, warm_bases: true, owning_thread: true, age: true, stop_action: true, resources: true, ..Default::default() };
    let boat_caps = SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false };
    let described = |provider: &SandboxProvider, fields: SandboxFields, capabilities: SandboxCapabilities| Command::HubSandboxDescribed(SandboxDescribed { provider: provider.id.clone(), fields, capabilities, resources: Default::default() });
    let applied = w.hub(described(&boat, boat_fields, boat_caps.clone())).unwrap();
    assert_eq!(applied.output, Output::Done);
    let said = events_of(&applied.events, EventKind::SandboxProviderUpdated);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["changed"], serde_json::json!(["capabilities"]), "boat.dev's fields were pill.dev's own already");
    assert_eq!(said[0].detail["provider"], serde_json::json!(boat.id));
    assert!(said[0].detail["capabilities"].get("closed_inbound").is_none(), "{}", said[0].detail);
    let now = workspace(&w).sandbox_providers[0].clone();
    assert_eq!((now.fields, &now.capabilities), (boat_fields, &boat_caps));
    assert!(now.capabilities.closed_inbound.is_none(), "stored as the plugin said it");
    assert_eq!(now.effective_capabilities().closed_inbound.as_deref(), Some("boat-only"), "boat.dev's own closed mode is kept");
    assert_eq!(now.closed_inbound().as_deref(), Some("boat-only"));
    assert_eq!((now.setup_url.as_deref(), now.use_for_heavy_jobs, now.credential.as_deref()), (Some("https://boat.dev/dashboard"), true, Some("boat-api-key")));

    // A pre-S3 boat.dev row: no warm bases stored. Said again, it takes them.
    let pre = SandboxFields { warm_bases: false, ..boat_fields };
    w.hub(described(&boat, pre, boat_caps.clone())).unwrap();
    assert!(!workspace(&w).sandbox_providers[0].fields.warm_bases);
    let applied = w.hub(described(&boat, boat_fields, boat_caps.clone())).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["fields"]));
    assert!(workspace(&w).sandbox_providers[0].fields.warm_bases);

    // The custom plugin, upgraded: both change, in place.
    let new = SandboxFields { warm_bases: true, stop_action: true, ..old };
    let caps = SandboxCapabilities { endpoint: true, resume: false, isolated: true, closed_inbound: Some("private-only".into()), endpoint_revoke: false };
    let applied = w.hub(described(&lab, new, caps.clone())).unwrap();
    let said = events_of(&applied.events, EventKind::SandboxProviderUpdated);
    assert_eq!(said[0].detail["changed"], serde_json::json!(["fields", "capabilities"]));
    assert_eq!(said[0].detail["fields"]["warm_bases"], true);
    let now = workspace(&w).sandbox_providers[1].clone();
    assert_eq!((now.id.clone(), now.name.as_str(), now.fields, &now.capabilities), (lab.id.clone(), "Lab", new, &caps));
    assert_eq!(now.setup_url.as_deref(), Some("https://lab.example/keys"), "its setup page stays");
    assert!(now.tier.is_none());
    assert!(now.supports_isolated_threads());

    // Said again: nothing written, nothing said.
    let again = w.hub(described(&lab, new, caps.clone())).unwrap();
    assert!(matches!(again.output, Output::Skipped { ref reason } if reason == "it is that already"), "{:?}", again.output);
    assert!(again.events.is_empty(), "{:?}", again.events);

    // An inbound mode a plugin could not be given is never kept.
    let bad = SandboxCapabilities { closed_inbound: Some("--open".into()), ..caps.clone() };
    let applied = w.hub(described(&lab, new, bad)).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["capabilities"]));
    let now = workspace(&w).sandbox_providers[1].clone();
    assert_eq!(now.capabilities, SandboxCapabilities { closed_inbound: None, ..caps.clone() });
    assert_eq!(now.closed_inbound(), None);
    // Stripped, the same bad mode said again changes nothing.
    let bad = SandboxCapabilities { closed_inbound: Some("--open".into()), ..caps.clone() };
    assert!(matches!(w.hub(described(&lab, new, bad)).unwrap().output, Output::Skipped { .. }));

    // A provider that is not there is skipped.
    let gone = SandboxProvider { id: SandboxProviderId::parse("sbx_01JD0000000000000000000099").unwrap(), ..lab.clone() };
    let skipped = w.hub(described(&gone, new, caps.clone())).unwrap();
    assert!(matches!(skipped.output, Output::Skipped { ref reason } if reason == "no such sandbox provider"), "{:?}", skipped.output);
    assert!(skipped.events.is_empty());

    // Only the hub says it: never a member, never a thread.
    let before = workspace(&w).sandbox_providers.clone();
    assert!(matches!(w.send(w.member(), described(&lab, old, SandboxCapabilities::default())), Err(Rejected::HubOnly { .. })), "a member never says what a plugin said");
    let thread = w.thread(None, "A helper");
    assert!(matches!(w.send(World::agent(&thread), described(&lab, old, SandboxCapabilities::default())), Err(Rejected::HubOnly { .. })), "nor a thread");
    assert_eq!(workspace(&w).sandbox_providers, before);
}

/// A provider's job limits are set in place, checked, said back, cleared
/// one by one (a budget of 0 is none) and dropped with the provider.
#[test]
fn a_sandbox_providers_job_limits_are_set_cleared_and_dropped_with_it() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let boat = workspace(&w).sandbox_providers[0].clone();
    let set = |f: &dyn Fn(&mut SandboxProviderUpdate)| {
        let mut update = SandboxProviderUpdate { provider: boat.id.clone(), ..limits_unchanged() };
        f(&mut update);
        Command::SandboxProviderUpdate(update)
    };
    // Defaults with nothing set.
    let limits = workspace(&w).sandbox_jobs.of(&boat.id);
    assert_eq!((limits.max_jobs(), limits.overflow(), limits.overflow_wait_s()), (JobCap::Count(8), OverflowPolicy::AfterWait, 90));
    let applied = w.ok(
        w.member(),
        set(&|u| {
            u.max_jobs = Some(JobCap::Count(3));
            u.overflow = Some(OverflowPolicy::WhenFull);
            u.overflow_wait_s = Some(30);
            u.daily_minutes = Some(120);
            u.monthly_minutes = Some(2_000);
        }),
    );
    let said = events_of(&applied.events, EventKind::SandboxProviderUpdated);
    assert_eq!(said[0].detail["changed"], serde_json::json!(["max_jobs", "daily_minutes", "monthly_minutes", "overflow_wait_s", "overflow"]));
    assert_eq!(said[0].detail["jobs"]["max_jobs"], 3);
    let limits = workspace(&w).sandbox_jobs.of(&boat.id);
    assert_eq!(limits, ProviderJobLimits { max_sandboxes: None, max_threads: None, max_jobs: Some(JobCap::Count(3)), overflow: Some(OverflowPolicy::WhenFull), overflow_wait_s: Some(30), daily_minutes: Some(120), monthly_minutes: Some(2_000) });
    // The same again: nothing changes.
    assert!(matches!(w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Count(3)))).output, Output::Skipped { .. }));
    // Out of range: refused, nothing changes.
    for bad in [set(&|u| u.max_jobs = Some(JobCap::Count(10_001))), set(&|u| u.overflow_wait_s = Some(3_601)), set(&|u| u.daily_minutes = Some(u32::MAX))] {
        w.refused(w.member(), bad);
    }
    assert_eq!(workspace(&w).sandbox_jobs.of(&boat.id).max_jobs, Some(JobCap::Count(3)));
    // A budget of 0 is none; jobs at once of 0, the default again.
    w.ok(w.member(), set(&|u| (u.daily_minutes, u.monthly_minutes, u.max_jobs) = (Some(0), Some(0), Some(JobCap::Count(0)))));
    let limits = workspace(&w).sandbox_jobs.of(&boat.id);
    assert_eq!((limits.daily_minutes, limits.monthly_minutes, limits.max_jobs, limits.max_jobs()), (None, None, None, JobCap::Count(8)));
    // No 64 ceiling: a number past it is kept as it is.
    w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Count(500))));
    assert_eq!(workspace(&w).sandbox_jobs.of(&boat.id).max_jobs(), JobCap::Count(500));
    // Unlimited: kept as that, said as that, and a number or 0 after it.
    let applied = w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Unlimited)));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["jobs"]["max_jobs"], "unlimited");
    assert_eq!(workspace(&w).sandbox_jobs.of(&boat.id).max_jobs(), JobCap::Unlimited);
    assert!(matches!(w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Unlimited))).output, Output::Skipped { .. }));
    w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Count(12))));
    assert_eq!(workspace(&w).sandbox_jobs.of(&boat.id).max_jobs(), JobCap::Count(12));
    w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Unlimited)));
    w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Count(0))));
    assert_eq!(workspace(&w).sandbox_jobs.of(&boat.id).max_jobs, None, "0 is the default again, not unlimited");
    // As an agent or the CLI sends it: the word, or a number.
    let wire: Command = serde_json::from_value(serde_json::json!({ "name": "sandbox_provider.update", "args": { "provider": boat.id, "max_jobs": "unlimited" } })).unwrap();
    w.ok(w.member(), wire);
    assert_eq!(workspace(&w).sandbox_jobs.of(&boat.id).max_jobs(), JobCap::Unlimited);
    w.ok(w.member(), set(&|u| u.max_jobs = Some(JobCap::Count(0))));
    // A thread's change is asked of the member first.
    let thread = w.thread(None, "A helper");
    assert!(!matches!(w.ok(World::agent(&thread), set(&|u| u.max_jobs = Some(JobCap::Count(9)))).output, Output::Done));
    assert!(!matches!(w.ok(World::agent(&thread), set(&|u| u.max_jobs = Some(JobCap::Unlimited))).output, Output::Done));
    // Removed: its limits go with it.
    w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: boat.id.clone() }));
    assert!(workspace(&w).sandbox_jobs.providers.is_empty());
}

/// The workspace's sandbox jobs at once is set alone, without an order,
/// held to 0 to 10000 or unlimited (0: the hub's default), and set beside
/// an order.
#[test]
fn the_workspaces_sandbox_jobs_at_once_is_set_with_or_without_an_order() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let boat = workspace(&w).sandbox_providers[0].clone();
    let cap = |providers: Vec<SandboxProviderId>, n: u32| Command::SandboxProviderReorder(SandboxProviderReorder { providers, sandboxes_at_once: None, threads_at_once: None, jobs_at_once: Some(JobCap::Count(n)) });
    let applied = w.ok(w.member(), cap(Vec::new(), 24));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderReordered)[0].detail["jobs_at_once"], 24);
    assert_eq!(workspace(&w).sandbox_jobs.at_once, Some(JobCap::Count(24)));
    assert!(matches!(w.ok(w.member(), cap(Vec::new(), 24)).output, Output::Skipped { .. }));
    w.refused(w.member(), cap(Vec::new(), 10_001));
    // No 64 ceiling: a number past it is kept as it is.
    w.ok(w.member(), cap(Vec::new(), 200));
    assert_eq!(workspace(&w).sandbox_jobs.at_once, Some(JobCap::Count(200)));
    // With the order it is in already: the cap alone changes.
    assert!(matches!(w.ok(w.member(), cap(vec![boat.id.clone()], 12)).output, Output::Done));
    assert_eq!(workspace(&w).sandbox_jobs.at_once, Some(JobCap::Count(12)));
    w.ok(w.member(), cap(Vec::new(), 0));
    assert_eq!(workspace(&w).sandbox_jobs.at_once, None, "0 is the hub's default again");
    // Unlimited: kept and said as that; 0 after it is the default again.
    let unlimited = Command::SandboxProviderReorder(SandboxProviderReorder { providers: Vec::new(), sandboxes_at_once: None, threads_at_once: None, jobs_at_once: Some(JobCap::Unlimited) });
    let applied = w.ok(w.member(), unlimited.clone());
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderReordered)[0].detail["jobs_at_once"], "unlimited");
    assert_eq!(workspace(&w).sandbox_jobs.at_once, Some(JobCap::Unlimited));
    assert!(matches!(w.ok(w.member(), unlimited).output, Output::Skipped { .. }));
    w.ok(w.member(), cap(Vec::new(), 0));
    assert_eq!(workspace(&w).sandbox_jobs.at_once, None);
    let wire: Command = serde_json::from_value(serde_json::json!({ "name": "sandbox_provider.reorder", "args": { "jobs_at_once": "unlimited" } })).unwrap();
    w.ok(w.member(), wire);
    assert_eq!(workspace(&w).sandbox_jobs.at_once, Some(JobCap::Unlimited));
    w.ok(w.member(), cap(Vec::new(), 0));
    // Neither an order nor a cap: refused as an order naming none.
    w.refused(w.member(), Command::SandboxProviderReorder(SandboxProviderReorder { providers: Vec::new(), sandboxes_at_once: None, threads_at_once: None, jobs_at_once: None }));
    // A thread's change of the cap alone is asked as that, not as an order.
    let thread = w.thread(None, "A helper");
    let asked = w.ok(World::agent(&thread), cap(Vec::new(), 6));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    assert_eq!(ask.title, "Change how many sandbox jobs run at once");
    let asked = w.ok(World::agent(&thread), cap(vec![boat.id.clone()], 6));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    assert_eq!(ask.title, "Reorder the sandbox providers");
}

/// The providers are put in a new order, every one named once; each keeps
/// all it is, and the order is the one read back.
#[test]
fn sandbox_providers_are_reordered_whole_and_stay_in_that_order() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let attach = |program: &str, name: &str, heavy: bool| {
        let checked = PluginChecked::Sandbox { program: program.into(), name: name.into(), fields: SandboxFields { active_count: true, ..Default::default() }, capabilities: Default::default(), setup_url: None, tier: None };
        Command::PluginAttach(PluginAttach { kind: PluginAttachKind::Sandbox, path: format!("/opt/plugins/{name}"), name: None, credential: Some(format!("sandbox:{name}")), key: None, use_for_heavy_jobs: heavy, checked: Some(checked) })
    };
    w.ok(w.member(), attach("/opt/plugins/lab/bin/lab", "Lab", true));
    w.ok(w.member(), attach("/opt/plugins/spare/bin/spare", "Spare", false));
    let before = workspace(&w).sandbox_providers;
    let [boat, lab, spare] = [before[0].clone(), before[1].clone(), before[2].clone()];
    let reorder = |ids: &[&SandboxProviderId]| Command::SandboxProviderReorder(SandboxProviderReorder { providers: ids.iter().map(|id| (*id).clone()).collect(), sandboxes_at_once: None, threads_at_once: None, jobs_at_once: None });

    let applied = w.ok(w.member(), reorder(&[&lab.id, &spare.id, &boat.id]));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let said = events_of(&applied.events, EventKind::SandboxProviderReordered);
    assert_eq!(said[0].detail["providers"], serde_json::json!([lab.id, spare.id, boat.id]));
    // Read back in that order, each provider whole.
    let now = workspace(&w).sandbox_providers;
    assert_eq!(now, vec![lab.clone(), spare.clone(), boat.clone()]);
    assert_eq!(workspace(&w).sandbox_providers.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Lab", "Spare", "boat.dev"], "the order stays");
    // A heavy job now goes to Lab first, then boat.dev.
    let heavy: Vec<&str> = pill_proto::places::heavy_job_sandboxes(&now).iter().map(|p| p.name.as_str()).collect();
    assert_eq!(heavy, ["Lab", "boat.dev"]);

    // In that order already: nothing changes.
    let same = w.ok(w.member(), reorder(&[&lab.id, &spare.id, &boat.id]));
    assert!(matches!(&same.output, Output::Skipped { reason } if reason.contains("in that order already")), "{:?}", same.output);
    assert!(events_of(&same.events, EventKind::SandboxProviderReordered).is_empty());

    // Named twice, left out, or not one of them: refused, and the order stays.
    let twice = w.refused(w.member(), reorder(&[&lab.id, &lab.id, &boat.id]));
    assert!(twice.to_string().contains("named twice"), "{twice}");
    let missing = w.refused(w.member(), reorder(&[&boat.id, &lab.id]));
    assert!(missing.to_string().contains("left out") && missing.to_string().contains(spare.id.as_str()), "{missing}");
    let unknown = SandboxProviderId::parse("sbx_01JD0000000000000000000099").unwrap();
    let gone = w.refused(w.member(), reorder(&[&boat.id, &lab.id, &spare.id, &unknown]));
    assert!(gone.to_string().contains("no such sandbox provider"), "{gone}");
    let empty = w.refused(w.member(), reorder(&[]));
    assert!(empty.to_string().contains("left out"), "{empty}");
    assert_eq!(workspace(&w).sandbox_providers, now, "a refused reorder changes nothing");

    // Someone who is no member is refused; a thread's reorder is asked of the member.
    let stranger = Actor::Member { member: IdGen::new().id(w.now) };
    let refused = w.refused(stranger, reorder(&[&boat.id, &lab.id, &spare.id]));
    assert!(refused.to_string().contains("not a member"), "{refused}");
    let thread = w.thread(None, "A helper");
    assert!(!matches!(w.ok(World::agent(&thread), reorder(&[&boat.id, &lab.id, &spare.id])).output, Output::Done), "a thread's reorder is asked of the member");
    assert_eq!(workspace(&w).sandbox_providers, now);
}

/// A plugin attached by hand is attached only as the hub checked it: a
/// cloud sandbox provider, or an installed channel plugin.
#[test]
fn a_plugin_is_attached_only_once_the_hub_checked_it() {
    let mut w = World::new();
    let attach = |kind: PluginAttachKind, checked: Option<PluginChecked>| {
        Command::PluginAttach(PluginAttach { kind, path: "/opt/plugins/lab".into(), name: None, credential: None, key: None, use_for_heavy_jobs: true, checked })
    };
    let unchecked = w.refused(w.member(), attach(PluginAttachKind::Sandbox, None));
    assert!(unchecked.to_string().contains("checked by the hub first"), "{unchecked}");
    let sandbox = PluginChecked::Sandbox { program: "/opt/plugins/lab/bin/lab".into(), name: "Lab".into(), fields: SandboxFields { active_count: true, ..Default::default() }, capabilities: Default::default(), setup_url: Some("https://lab.example/keys".into()), tier: None };
    let wrong = w.refused(w.member(), attach(PluginAttachKind::Channel, Some(sandbox.clone())));
    assert!(wrong.to_string().contains("another kind"), "{wrong}");
    w.ok(w.member(), attach(PluginAttachKind::Sandbox, Some(sandbox.clone())));
    let lab = workspace(&w).sandbox_providers[0].clone();
    assert_eq!((lab.name.as_str(), lab.kind, lab.plugin.as_str(), lab.package.as_deref(), lab.use_for_heavy_jobs), ("Lab", SandboxKind::Custom, "/opt/plugins/lab/bin/lab", Some("/opt/plugins/lab"), true));
    assert_eq!(lab.setup_url.as_deref(), Some("https://lab.example/keys"), "a plugin's setup page is kept");
    assert!(w.refused(w.member(), attach(PluginAttachKind::Sandbox, Some(sandbox))).to_string().contains("attached already"));
    let install = PluginInstall {
        id: "dev.example.chat".into(),
        name: "Example Chat".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", "ab".repeat(32)),
        source: PluginSource::File { path: "/opt/plugins/chat".into() },
        package: "/opt/plugins/chat".into(),
        permissions: Default::default(),
        offers: Default::default(),
    };
    let channel = Command::PluginAttach(PluginAttach { kind: PluginAttachKind::Channel, path: "/opt/plugins/chat".into(), name: Some("Chat".into()), credential: None, key: None, use_for_heavy_jobs: false, checked: Some(PluginChecked::Channel { install: Box::new(install) }) });
    w.ok(w.member(), channel);
    let plugin = w.store.find::<Plugin>("dev.example.chat").unwrap().unwrap();
    assert_eq!((plugin.name.as_str(), plugin.version.as_str()), ("Chat", "1.0.0"));
}

const HUB_ID: &str = "abcdefghijklmnopqrstuvwxyz234567";

fn hub_key() -> String {
    "Q".repeat(42) + "A"
}

/// The hub says, at start, that it can use a relay and with which key.
fn relay_hub(w: &mut World) {
    w.hub(Command::HubConnectionFound(ConnectionFound {
        local: "http://127.0.0.1:7420".into(),
        relay_available: Some(true),
        relay_hub_id: Some(HUB_ID.into()),
        relay_hub_key: Some(hub_key()),
        ..Default::default()
    }))
    .unwrap();
}

#[test]
fn the_relay_is_off_until_the_owner_turns_it_on_and_a_link_through_it_names_the_hubs_key() {
    let mut w = World::new();
    relay_hub(&mut w);
    let ws = workspace(&w);
    let relay = &ws.connection.relay;
    assert!(relay.available && !relay.on, "{relay:?}");
    assert_eq!((relay.hub_id.as_deref(), relay.hub_key.as_deref()), (Some(HUB_ID), Some(hub_key().as_str())));
    assert_eq!(relay.origin(), "https://pill.link");

    // Off: no link goes through it.
    let m = w.member();
    let off = w.send(m, Command::DevicePairLink(DevicePairLink { via: Some(Via::Relay), replaces: None, digest: digest(0x71) })).unwrap_err();
    assert!(off.to_string().contains("relay is off"), "{off}");

    // On: a link named for it goes through it, and with no tailnet and no
    // address of the owner's, so does one that names no way.
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay: Some(true), ..Default::default() }));
    let ws = workspace(&w);
    assert!(ws.connection.relay.on);
    assert_eq!(ws.connection.relay.turns_on, 1);
    assert_eq!(ws.connection.default_via(), Via::Relay);
    let applied = w.ok(w.member(), Command::DevicePairLink(DevicePairLink { via: Some(Via::Relay), replaces: None, digest: digest(0x72) }));
    assert!(matches!(applied.output, Output::Enrollment { what: EnrollKind::Device, via: Some(Via::Relay), .. }), "{:?}", applied.output);
    let url = ws.connection.pair_url(Via::Relay, "hpk_0123456789abcdef0123", "pd_tok").unwrap();
    assert_eq!(url, format!("https://pill.link/pair/{HUB_ID}#k={}&t=pd_tok", hub_key()));
    // The direct ways still name the `hpk_` key, as before.
    assert_eq!(ws.connection.pair_url(Via::Local, "hpk_0123456789abcdef0123", "pd_tok").as_deref(), Some("http://127.0.0.1:7420/#k=hpk_0123456789abcdef0123&t=pd_tok"));
    // A device pairs with it as with any other link.
    w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0x72), id: None, name: "Pixel".into(), public_key: digest(0x44), os: String::new(), client: String::new() })).unwrap();

    // Turned on again, nothing changes; off, the link through it is refused again.
    let m = w.member();
    let again = w.send(m, Command::WorkspaceSetConnection(SetConnection { relay: Some(true), ..Default::default() })).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert_eq!(workspace(&w).connection.relay.turns_on, 1, "on again from on is not a new turn");
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay: Some(false), ..Default::default() }));
    assert!(!workspace(&w).connection.relay.on);
    assert_eq!(workspace(&w).connection.default_via(), Via::Local);
    // Each time it is turned on from off counts, so the hub can tell an
    // off and on it never saw between two looks.
    assert_eq!(workspace(&w).connection.relay.turns_on, 1);
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay: Some(true), ..Default::default() }));
    assert_eq!(workspace(&w).connection.relay.turns_on, 2);
}

#[test]
fn a_relay_of_ones_own_is_an_origin_and_nothing_after_it() {
    let mut w = World::new();
    relay_hub(&mut w);
    for (given, kept) in [
        ("https://Relay.Example.com/", "https://relay.example.com"),
        ("https://relay.example.com:8443", "https://relay.example.com:8443"),
        ("http://127.0.0.1:9090", "http://127.0.0.1:9090"),
        ("http://localhost:9090", "http://localhost:9090"),
    ] {
        w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay_url: Some(given.into()), ..Default::default() }));
        assert_eq!(workspace(&w).connection.relay.url.as_deref(), Some(kept), "{given}");
        assert_eq!(workspace(&w).connection.relay.origin(), kept);
    }
    for (given, says) in [
        ("relay.example.com", "https"),
        ("https://relay.example.com/base", "no path"),
        ("https://relay.example.com/?q", "character"),
        ("https://u:p@relay.example.com", "no name or password"),
        ("http://relay.example.com", "plain http"),
        ("wss://relay.example.com", "https"),
    ] {
        let m = w.member();
        let refused = w.send(m, Command::WorkspaceSetConnection(SetConnection { relay_url: Some(given.into()), ..Default::default() })).unwrap_err();
        assert!(refused.to_string().contains(says), "{given}: {refused}");
    }
    // Empty: back to pill.link.
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay_url: Some(String::new()), ..Default::default() }));
    assert_eq!(workspace(&w).connection.relay.url, None);
    assert_eq!(workspace(&w).connection.relay.origin(), "https://pill.link");
    // With the relay on, the link goes to the owner's relay.
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay: Some(true), relay_url: Some("https://relay.example.com".into()), ..Default::default() }));
    let ws = workspace(&w);
    assert_eq!(ws.connection.pair_url(Via::Relay, "hpk_x", "pd_t").unwrap(), format!("https://relay.example.com/pair/{HUB_ID}#k={}&t=pd_t", hub_key()));
}

#[test]
fn a_hub_from_before_relays_keeps_what_is_kept_and_a_bad_key_is_refused() {
    let mut w = World::new();
    relay_hub(&mut w);
    w.ok(w.member(), Command::WorkspaceSetConnection(SetConnection { relay: Some(true), ..Default::default() }));
    // Started again saying nothing of relays: the key and the owner's choice stay.
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7421".into(), ..Default::default() })).unwrap();
    let relay = workspace(&w).connection.relay;
    assert!(relay.on && relay.available && relay.hub_id.as_deref() == Some(HUB_ID), "{relay:?}");
    // A hub id or key that is not one is refused.
    let bad_id = w.hub(Command::HubConnectionFound(ConnectionFound { relay_hub_id: Some("NOT-AN-ID".into()), ..Default::default() })).unwrap_err();
    assert!(bad_id.to_string().contains("hub id"), "{bad_id}");
    let bad_key = w.hub(Command::HubConnectionFound(ConnectionFound { relay_hub_key: Some("hpk_0123".into()), ..Default::default() })).unwrap_err();
    assert!(bad_key.to_string().contains("hub key"), "{bad_key}");
}

/// A plan is a custom plugin's own word: never taken from a client for an
/// integrated provider, and forgotten when a provider's key changes.
#[test]
fn a_sandbox_providers_plan_is_its_plugins_and_its_keys() {
    let mut w = World::new();
    let plan = pill_proto::tier::PluginTier::unknown("Plan pending detection", &["sandboxes"]);
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: Some(plan.clone()), use_for_heavy_jobs: true }));
    assert!(workspace(&w).sandbox_providers[0].tier.is_none(), "no client says an integrated provider's plan");
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/plugins/lab/bin/lab".into(), name: Some("Lab".into()), credential: Some("lab-key".into()), fields: Some(SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: Some(plan.clone()), use_for_heavy_jobs: false }));
    let lab = workspace(&w).sandbox_providers.iter().find(|p| p.name == "Lab").cloned().unwrap();
    assert_eq!(lab.tier.as_ref(), Some(&plan));
    w.ok(w.member(), Command::SandboxProviderUpdate(SandboxProviderUpdate { provider: lab.id.clone(), name: None, credential: Some("lab-key-2".into()), key: None, use_for_heavy_jobs: None, ..limits_unchanged() }));
    assert!(workspace(&w).sandbox_providers.iter().find(|p| p.id == lab.id).unwrap().tier.is_none(), "another key, another account");
}

/// A provider's max job size and GPUs are set in place, checked against
/// what it has (its sizes, its ceilings, GPUs only where it has them) and
/// cleared back to its standard size; its sizes follow its plugin's word.
#[test]
fn a_providers_max_job_size_and_gpus_are_checked_against_what_it_has() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "modal.com".into(), name: None, credential: Some("sandbox:modal.com".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let (boat, modal) = (workspace(&w).sandbox_providers[0].clone(), workspace(&w).sandbox_providers[1].clone());
    assert_eq!((modal.name.as_str(), modal.setup_url.as_deref()), ("Modal", Some("https://modal.com/settings/tokens")));
    assert!(boat.sizing.is_empty() && boat.resources.is_empty() && !boat.effective_resources().sizes.is_empty());
    let set = |p: &SandboxProvider, f: &dyn Fn(&mut SandboxProviderUpdate)| {
        let mut update = SandboxProviderUpdate { provider: p.id.clone(), ..limits_unchanged() };
        f(&mut update);
        Command::SandboxProviderUpdate(update)
    };
    let applied = w.ok(w.member(), set(&boat, &|u| u.max_size = Some("xlarge".into())));
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["max_size"]));
    assert_eq!(workspace(&w).sandbox_providers[0].sizing.max_size.as_deref(), Some("xlarge"));
    for (bad, said) in [
        (set(&boat, &|u| u.max_size = Some("huge".into())), "no size `huge`"),
        (set(&boat, &|u| u.allow_gpu = Some(true)), "has no GPUs"),
        (set(&boat, &|u| u.max_gpu = Some("T4".into())), "has no GPUs"),
        (set(&modal, &|u| u.max_vcpu = Some(64)), "at most 16"),
        (set(&modal, &|u| u.max_gpu = Some("TPU".into())), "no GPU `TPU`"),
    ] {
        let refused = w.refused(w.member(), bad);
        assert!(refused.to_string().contains(said), "{refused}");
    }
    w.ok(w.member(), set(&modal, &|u| (u.allow_gpu, u.max_gpu, u.max_vcpu) = (Some(true), Some("l4".into()), Some(8))));
    let now = workspace(&w).sandbox_providers[1].clone();
    assert_eq!((now.sizing.allow_gpu, now.sizing.max_gpu.as_deref(), now.sizing.max_vcpu), (true, Some("L4"), Some(8)));
    assert!(now.gpu_jobs());
    // Cleared: its standard size again, GPUs off.
    w.ok(w.member(), set(&modal, &|u| (u.allow_gpu, u.max_gpu, u.max_vcpu) = (Some(false), Some(String::new()), Some(0))));
    assert!(workspace(&w).sandbox_providers[1].sizing.is_empty());
    assert!(matches!(w.ok(w.member(), set(&boat, &|u| u.max_size = Some("xlarge".into()))).output, Output::Skipped { .. }));
    // What its plugin says of its sizes is taken, kept only where usable.
    let said = SandboxResources { sizes: vec![SandboxSizeSpec::new("tiny", 1, 1), SandboxSizeSpec::new("--evil", 1, 1)], gpus: vec!["T4".into(), "a b".into()], ..Default::default() };
    let applied = w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: boat.id.clone(), fields: boat.fields, capabilities: Default::default(), resources: said })).unwrap();
    // Its `xlarge` ceiling is no size it says now: dropped with it.
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["resources", "sizing"]));
    assert_eq!(workspace(&w).sandbox_providers[0].sizing.max_size, None);
    let kept = workspace(&w).sandbox_providers[0].resources.clone();
    assert_eq!((kept.size_names(), kept.gpus.clone()), (vec!["tiny"], vec!["T4".to_owned()]));
}

/// A provider's plugin that no longer says a size or GPU its member set as
/// the ceiling drops that ceiling, and GPUs at all once it says none: never
/// a stale name that would open (or close) jobs on what it does not have.
#[test]
fn a_ceiling_its_plugin_no_longer_says_is_dropped() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "modal.com".into(), name: None, credential: Some("sandbox:modal.com".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let modal = workspace(&w).sandbox_providers[0].clone();
    let mut set = SandboxProviderUpdate { provider: modal.id.clone(), ..limits_unchanged() };
    (set.max_size, set.allow_gpu, set.max_gpu) = (Some("large".into()), Some(true), Some("A10".into()));
    w.ok(w.member(), Command::SandboxProviderUpdate(set));
    // Its plugin now says other sizes and only T4: the size and GPU ceilings go.
    let said = SandboxResources { sizes: vec![SandboxSizeSpec::new("small", 1, 2), SandboxSizeSpec::new("default", 2, 4)], gpus: vec!["T4".into()], ..Default::default() };
    let applied = w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: modal.id.clone(), fields: modal.fields, capabilities: Default::default(), resources: said })).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["resources", "sizing"]));
    let now = workspace(&w).sandbox_providers[0].sizing.clone();
    assert_eq!((now.max_size, now.allow_gpu, now.max_gpu), (None, false, None), "GPUs off until the member chooses again");
    // Several GPUs said, none of them its Max GPU: GPUs off, never all of them.
    let with_l4 = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 2, 4)], gpus: vec!["T4".into(), "L4".into()], ..Default::default() };
    w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: modal.id.clone(), fields: modal.fields, capabilities: Default::default(), resources: with_l4 })).unwrap();
    let mut set = SandboxProviderUpdate { provider: modal.id.clone(), ..limits_unchanged() };
    (set.allow_gpu, set.max_gpu) = (Some(true), Some("L4".into()));
    w.ok(w.member(), Command::SandboxProviderUpdate(set));
    let three = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 2, 4)], gpus: vec!["T4".into(), "H100".into(), "B300".into()], ..Default::default() };
    w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: modal.id.clone(), fields: modal.fields, capabilities: Default::default(), resources: three })).unwrap();
    let now = workspace(&w).sandbox_providers[0].clone();
    assert_eq!((now.sizing.allow_gpu, now.sizing.max_gpu.as_deref()), (false, None));
    assert!(now.allowed_gpus().unwrap_or_default().is_empty() && !now.gpu_jobs());
    // No GPUs said at all: GPUs off.
    let none = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 2, 4)], ..Default::default() };
    w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: modal.id.clone(), fields: modal.fields, capabilities: Default::default(), resources: none })).unwrap();
    assert!(!workspace(&w).sandbox_providers[0].sizing.allow_gpu);
}

/// Allow macOS is the member's, only where the provider has macOS
/// sandboxes; a provider whose plugin no longer says them is turned off
/// (fail closed), and stays off once it says them again until turned on.
#[test]
fn allow_macos_is_set_only_where_macos_is_and_pruned_when_it_goes() {
    let mut w = World::new();
    let add = |plugin: &str| Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: plugin.into(), name: None, credential: Some(format!("sandbox:{plugin}")), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true });
    w.ok(w.member(), add("boat.dev"));
    w.ok(w.member(), add("instabox.sh"));
    let (boat, insta) = (workspace(&w).sandbox_providers[0].clone(), workspace(&w).sandbox_providers[1].clone());
    assert!(!boat.supports_macos() && insta.supports_macos() && !insta.allows_macos());
    let set = |p: &SandboxProvider, allow: bool| Command::SandboxProviderUpdate(SandboxProviderUpdate { provider: p.id.clone(), allow_macos: Some(allow), ..limits_unchanged() });
    // Linux-only: refused on, and nothing changes.
    let refused = w.refused(w.member(), set(&boat, true));
    assert!(refused.to_string().contains("has no macOS sandboxes (`allow_macos`)"), "{refused}");
    assert!(matches!(w.ok(w.member(), set(&boat, false)).output, Output::Skipped { .. }), "off where it is off already");
    // On where it has them.
    let applied = w.ok(w.member(), set(&insta, true));
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["allow_macos"]));
    let now = workspace(&w).sandbox_providers[1].clone();
    assert!(now.sizing.allow_macos && now.allows_macos());
    assert!(serde_json::to_string(&now.sizing).unwrap().contains("\"allow_macos\":true"));
    // Its plugin says sizes with no macOS: turned off, fail closed.
    let linux = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 4, 8)], ..Default::default() };
    let applied = w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: insta.id.clone(), fields: insta.fields, capabilities: Default::default(), resources: linux })).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"], serde_json::json!(["resources", "sizing"]));
    let now = workspace(&w).sandbox_providers[1].clone();
    assert!(!now.sizing.allow_macos && !now.allows_macos());
    assert!(w.refused(w.member(), set(&insta, true)).to_string().contains("has no macOS sandboxes"));
    // Said again: still off until the member turns it on.
    let mac = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 4, 8)], macos: Some(SandboxMacosSpec { min_lease_hours: Some(24), vcpu: Some(12), ram_gb: Some(16), xcode_preinstalled: false }), ..Default::default() };
    w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: insta.id.clone(), fields: insta.fields, capabilities: Default::default(), resources: mac })).unwrap();
    assert!(!workspace(&w).sandbox_providers[1].sizing.allow_macos);
    w.ok(w.member(), set(&insta, true));
    assert!(workspace(&w).sandbox_providers[1].allows_macos());
    // Off again: the empty sizing reads back as none at all.
    w.ok(w.member(), set(&insta, false));
    assert!(workspace(&w).sandbox_providers[1].sizing.is_empty());
}

/// A provider's default template is one it offers, where it lists any;
/// blank or `default` clears it, and one its plugin no longer offers goes.
#[test]
fn a_default_template_is_one_the_provider_offers_and_goes_when_it_does() {
    let mut w = World::new();
    let add = |plugin: &str| Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: plugin.into(), name: None, credential: Some(format!("sandbox:{plugin}")), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true });
    w.ok(w.member(), add("boat.dev"));
    w.ok(w.member(), add("instabox.sh"));
    let (boat, insta) = (workspace(&w).sandbox_providers[0].clone(), workspace(&w).sandbox_providers[1].clone());
    let set = |p: &SandboxProvider, image: &str| Command::SandboxProviderUpdate(SandboxProviderUpdate { provider: p.id.clone(), default_image: Some(image.into()), ..limits_unchanged() });
    let now = |w: &World| workspace(w).sandbox_providers[1].default_image.clone();
    for (image, why) in [("nope", "has no template `nope` (`default_image`): one of t3os, agent-browser"), ("macos", "`os: \"macos\"`"), ("gpu-l4", "(`default_image`)"), ("-rf", "is not a sandbox's base"), ("xlarge", "is a size"), ("Large", "is a size"), ("max", "is a size")] {
        let refused = w.refused(w.member(), set(&insta, image));
        assert!(refused.to_string().contains(why), "{image}: {refused}");
    }
    let applied = w.ok(w.member(), set(&insta, " t3os@v1 "));
    let detail = &events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail;
    assert_eq!((&detail["changed"], &detail["default_image"]), (&serde_json::json!(["default_image"]), &serde_json::json!("t3os@v1")));
    assert_eq!(now(&w).as_deref(), Some("t3os@v1"));
    assert!(matches!(w.ok(w.member(), set(&insta, "t3os@v1")).output, Output::Skipped { .. }));
    for clear in ["", "  ", "Default"] {
        w.ok(w.member(), set(&insta, "t3os"));
        w.ok(w.member(), set(&insta, clear));
        assert_eq!(now(&w), None, "{clear:?}");
    }
    // One that lists none takes any base's name, and never a size's: every
    // sandbox made there would be that size, past its Max job size.
    for size in ["xlarge", "XLarge", "small", "medium", "large@v1"] {
        let refused = w.refused(w.member(), set(&boat, size));
        assert!(refused.to_string().contains("is a size, not a sandbox's base"), "{size}: {refused}");
    }
    w.ok(w.member(), set(&boat, "pill-rust"));
    assert_eq!(workspace(&w).sandbox_providers[0].default_image.as_deref(), Some("pill-rust"));
    // Its plugin's list moves on: kept while offered, gone once it is not.
    w.ok(w.member(), set(&insta, "t3os"));
    let mut said = |templates: &[&str]| {
        let resources = SandboxResources { templates: templates.iter().map(|t| (*t).to_owned()).collect(), ..Default::default() };
        let applied = w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: insta.id.clone(), fields: insta.fields, capabilities: Default::default(), resources })).unwrap();
        (events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"].clone(), now(&w))
    };
    assert_eq!(said(&["minimal", "t3os"]), (serde_json::json!(["resources"]), Some("t3os".to_owned())));
    assert_eq!(said(&["minimal"]), (serde_json::json!(["resources", "default_image"]), None));

    // It stops listing any at all: gone as well, never kept out of sight.
    let described = |w: &mut World, p: &SandboxProvider, resources: SandboxResources| {
        w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: p.id.clone(), fields: p.fields, capabilities: Default::default(), resources })).unwrap();
    };
    w.ok(w.member(), set(&insta, "minimal"));
    let sizes = || vec![SandboxSizeSpec::new("default", 4, 8)];
    described(&mut w, &insta, SandboxResources { sizes: sizes(), ..Default::default() });
    assert_eq!(now(&w), None);
    // One set where none was ever listed stays, until it names a size there.
    let of_boat = |w: &World| workspace(w).sandbox_providers[0].default_image.clone();
    described(&mut w, &boat, SandboxResources { sizes: sizes(), ..Default::default() });
    assert_eq!(of_boat(&w).as_deref(), Some("pill-rust"));
    described(&mut w, &boat, SandboxResources { sizes: vec![SandboxSizeSpec::new("pill-rust", 16, 32)], ..Default::default() });
    assert_eq!(of_boat(&w), None);
}

/// The template a thread's sandbox starts from is kept on its row, held to
/// what a base may be.
#[test]
fn a_thread_keeps_the_template_it_was_started_with() {
    let mut w = World::new();
    let create = |image: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": "On t3os", "sandbox_image": image } })).unwrap() };
    for (image, kept) in [(serde_json::json!(" t3os@v1 "), Some("t3os@v1")), (serde_json::json!(null), None), (serde_json::json!(""), None), (serde_json::json!(" default "), None)] {
        let Output::Created { row } = w.ok(w.member(), create(image.clone())).output else { panic!("{image}: no thread") };
        assert_eq!(w.store.find::<Thread>(&row.id).unwrap().unwrap().sandbox_image.as_deref(), kept, "{image}");
    }
    for (image, why) in [("macos", "(`sandbox_image`)"), ("a b", "is not a sandbox's base"), ("--os", "is not a sandbox's base"), ("xlarge", "is a size"), ("LARGE", "is a size"), ("medium", "is a size")] {
        let refused = w.refused(w.member(), create(image.into()));
        assert!(refused.to_string().contains(why), "{image}: {refused}");
    }
}

/// A provider that says no numeric ceiling of its own (boat.dev's sizes are
/// named) takes no Max vCPU or Max RAM: its Max job size is by name. 0
/// still clears.
#[test]
fn a_provider_with_named_sizes_alone_takes_no_numeric_ceiling() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("sandbox:boat.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let boat = workspace(&w).sandbox_providers[0].clone();
    for (vcpu, ram) in [(Some(2), None), (None, Some(4))] {
        let mut set = SandboxProviderUpdate { provider: boat.id.clone(), ..limits_unchanged() };
        (set.max_vcpu, set.max_ram_gb) = (vcpu, ram);
        let refused = w.refused(w.member(), Command::SandboxProviderUpdate(set));
        assert!(refused.to_string().contains("takes no"), "{refused}");
    }
    let mut clear = SandboxProviderUpdate { provider: boat.id.clone(), ..limits_unchanged() };
    (clear.max_vcpu, clear.max_ram_gb) = (Some(0), Some(0));
    assert!(matches!(w.ok(w.member(), Command::SandboxProviderUpdate(clear)).output, Output::Skipped { .. }));
    assert!(workspace(&w).sandbox_providers[0].sizing.is_empty());
}

/// A provider whose plugin lowers its vCPU or RAM ceiling, or says none,
/// holds the member's Max vCPU and Max RAM to it, as an update would.
#[test]
fn a_numeric_ceiling_follows_what_its_plugin_says_now() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "modal.com".into(), name: None, credential: Some("sandbox:modal.com".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let modal = workspace(&w).sandbox_providers[0].clone();
    let mut set = SandboxProviderUpdate { provider: modal.id.clone(), ..limits_unchanged() };
    (set.max_vcpu, set.max_ram_gb) = (Some(12), Some(24));
    w.ok(w.member(), Command::SandboxProviderUpdate(set));
    let describe = |max_vcpu: Option<u32>, max_ram_gb: Option<u32>| {
        let resources = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 2, 4)], max_vcpu, max_ram_gb, ..Default::default() };
        Command::HubSandboxDescribed(SandboxDescribed { provider: modal.id.clone(), fields: modal.fields, capabilities: Default::default(), resources })
    };
    // Lowered under the member's: held to it.
    w.hub(describe(Some(8), Some(32))).unwrap();
    let now = workspace(&w).sandbox_providers[0].sizing.clone();
    assert_eq!((now.max_vcpu, now.max_ram_gb), (Some(8), Some(24)));
    // None said any more: dropped.
    let applied = w.hub(describe(None, None)).unwrap();
    assert!(events_of(&applied.events, EventKind::SandboxProviderUpdated)[0].detail["changed"].as_array().unwrap().iter().any(|c| c == "sizing"));
    let now = workspace(&w).sandbox_providers[0].sizing.clone();
    assert_eq!((now.max_vcpu, now.max_ram_gb), (None, None));
}

/// A custom plugin that says a vCPU or RAM most of 0 says none: the
/// member's Max vCPU and Max RAM are dropped, never held to 0.
#[test]
fn a_numeric_ceiling_of_zero_from_a_custom_plugin_clears_the_members() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab".into()), credential: None, fields: Some(SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let lab = workspace(&w).sandbox_providers[0].clone();
    let describe = |max_vcpu: Option<u32>, max_ram_gb: Option<u32>| {
        let resources = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 2, 4)], max_vcpu, max_ram_gb, ..Default::default() };
        Command::HubSandboxDescribed(SandboxDescribed { provider: lab.id.clone(), fields: lab.fields, capabilities: Default::default(), resources })
    };
    w.hub(describe(Some(16), Some(32))).unwrap();
    let mut set = SandboxProviderUpdate { provider: lab.id.clone(), ..limits_unchanged() };
    (set.max_vcpu, set.max_ram_gb) = (Some(12), Some(24));
    w.ok(w.member(), Command::SandboxProviderUpdate(set));
    assert_eq!(workspace(&w).sandbox_providers[0].sizing.max_vcpu, Some(12));
    w.hub(describe(Some(0), Some(0))).unwrap();
    let now = workspace(&w).sandbox_providers[0].clone();
    assert_eq!((now.sizing.max_vcpu, now.sizing.max_ram_gb), (None, None));
    assert_eq!((now.resources.max_vcpu, now.resources.max_ram_gb), (None, None));
}

// ------------------------------------------------------------- reviewer links

/// What a review hub says of its reviewer link at start.
fn review_link(w: &mut World, token: u8, days: u32, max_uses: u32) -> Result<Applied, Rejected> {
    w.hub(Command::HubReviewPairing(ReviewPairing { digest: Some(digest(token)), member: String::new(), days, max_uses }))
}

fn enrollment(w: &World, id: &EnrollmentId) -> Enrollment {
    workspace(w).enrollments.into_iter().find(|e| &e.id == id).unwrap()
}

fn reviewer(w: &World) -> Member {
    let found: Vec<Member> = w.store.all::<Member>().unwrap().into_iter().filter(|m| m.name == REVIEW_MEMBER_NAME).collect();
    assert_eq!(found.len(), 1, "one reviewer: {found:?}");
    found.into_iter().next().unwrap()
}

/// Only a hub in review mode says `review` on a pairing request: every
/// other hub's screen showing a reviewer link is refused, and the link is
/// neither used nor spent by it. On the review hub each screen is paired at
/// once, with nobody asked, as the reviewer, a member who is no owner,
/// until the link has let in as many as it allows.
#[test]
fn a_reviewer_link_pairs_screens_at_once_only_on_a_review_hub() {
    let mut w = World::new();
    local_hub(&mut w);
    let made_at = w.now;
    let made_link = review_link(&mut w, 0x51, 30, 3).unwrap();
    let id = enrollment_of(&made_link);
    assert_eq!(events_of(&made_link.events, EventKind::EnrollmentMade).len(), 1);
    let e = enrollment(&w, &id);
    assert!(e.review && e.multi && !e.revoked, "{e:?}");
    assert_eq!((e.kind, e.max_uses, e.uses, e.expires_at), (EnrollKind::Device, Some(3), 0, made_at + 30 * DAY_MS));
    let reviewer = reviewer(&w);
    assert_eq!(reviewer.role, MemberRole::Member, "the reviewer is no owner");
    assert_ne!(reviewer.id, w.owner);
    assert_eq!(e.by.as_ref(), Some(&reviewer.id));

    // A hub not in review mode: refused, nothing paired, nothing spent.
    let normal = screen_shows_to(&mut w, 0x51, 0x61, false).unwrap_err();
    assert!(normal.to_string().contains("only on a review hub"), "{normal}");
    let joined = w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0x51), id: None, name: "Pixel 9".into(), public_key: digest(0x61), os: String::new(), client: String::new() })).unwrap_err();
    assert!(joined.to_string().contains("only on a review hub"), "never paired another way: {joined}");
    assert!(w.store.all::<Device>().unwrap().is_empty());
    let e = enrollment(&w, &id);
    assert_eq!((e.uses, e.revoked), (0, false));

    // The review hub: three screens, each let in at once, as the reviewer.
    for (n, key) in [0x62u8, 0x63, 0x64].into_iter().enumerate() {
        let request = screen_shows_to(&mut w, 0x51, key, true).unwrap();
        let r = request_of(&w, &request);
        assert_eq!((r.state, r.decided_by.as_ref()), (PairingState::Approved, Some(&reviewer.id)), "screen {n}");
        let device = w.store.find::<Device>(r.device.as_ref().unwrap().as_str()).unwrap().unwrap();
        assert_eq!((device.member.as_ref(), device.public_key.as_str(), device.os.as_str()), (Some(&reviewer.id), digest(key).as_str(), "Android 17"));
        assert_eq!(enrollment(&w, &id).uses, n as u32 + 1);
        w.pass(1);
    }
    assert!(w.store.all::<Device>().unwrap().iter().all(|d| d.member.as_ref() != Some(&w.owner)), "no screen is the owner's");
    let past = screen_shows_to(&mut w, 0x51, 0x65, true).unwrap_err();
    assert!(past.to_string().contains("as many times as it allows"), "{past}");
    assert_eq!(w.store.all::<Device>().unwrap().len(), 3);
}

/// A link that is no reviewer link waits for its member on a review hub
/// as on any other: review mode lets in nothing but its reviewer link.
#[test]
fn a_plain_pairing_link_still_waits_for_approval_on_a_review_hub() {
    let mut w = World::new();
    local_hub(&mut w);
    review_link(&mut w, 0x52, 30, 50).unwrap();
    let plain = link(&mut w, 0x53);
    let e = enrollment(&w, &plain);
    assert!(!e.review && !e.multi && e.expires_at - e.made_at == JOIN_TOKEN_MS, "{e:?}");
    let request = screen_shows_to(&mut w, 0x53, 0x66, true).unwrap();
    assert_eq!(request_of(&w, &request).state, PairingState::Waiting);
    assert!(w.store.all::<Device>().unwrap().is_empty());
    assert!(screen_shows_to(&mut w, 0x53, 0x67, true).unwrap_err().to_string().contains("used already"), "single-use as ever");
}

/// Said again at the next start with the same token it is kept as it was
/// (one link, one reviewer); with another token, the old one is revoked.
/// A reviewer never ends it (by revoking it or replacing it as a screen's
/// link); an owner does, and then it stays revoked. A hub not in review
/// mode revokes every one left. It lasts no more than its days, and its
/// bounds are held.
#[test]
fn a_reviewer_link_ends_only_as_its_hub_or_an_owner_says() {
    let mut w = World::new();
    local_hub(&mut w);
    let first = enrollment_of(&review_link(&mut w, 0x54, 30, 50).unwrap());
    w.pass(60_000);
    let again = enrollment_of(&review_link(&mut w, 0x54, 30, 50).unwrap());
    assert_eq!(again, first, "the same link, kept");
    assert_eq!(workspace(&w).enrollments.iter().filter(|e| e.review).count(), 1);
    let reviewer_id = reviewer(&w).id;
    let as_reviewer = Actor::Member { member: reviewer_id.clone() };

    // The reviewer can neither revoke it nor replace it.
    let refused = w.refused(as_reviewer.clone(), Command::TokenRevoke(OnEnrollment { enrollment: first.clone() }));
    assert!(refused.to_string().contains("only an owner"), "{refused}");
    w.ok(as_reviewer.clone(), Command::DevicePairLink(DevicePairLink { via: Some(Via::Local), replaces: Some(first.clone()), digest: digest(0x55) }));
    assert!(!enrollment(&w, &first).revoked, "a screen's new link never replaces it");

    // Another token: the old link is revoked, the new one made.
    let rotated = review_link(&mut w, 0x56, 30, 50).unwrap();
    assert_eq!(events_of(&rotated.events, EventKind::EnrollmentRevoked).len(), 1);
    let second = enrollment_of(&rotated);
    assert!(enrollment(&w, &first).revoked);
    assert!(screen_shows_to(&mut w, 0x54, 0x68, true).unwrap_err().to_string().contains("revoked"));
    screen_shows_to(&mut w, 0x56, 0x69, true).unwrap();
    assert_eq!(workspace(&w).enrollments.iter().filter(|e| e.review && !e.revoked).count(), 1);
    assert_eq!(reviewer(&w).id, reviewer_id, "one reviewer, kept across tokens");

    // An owner revokes it; said again it stays revoked.
    w.ok(w.member(), Command::TokenRevoke(OnEnrollment { enrollment: second.clone() }));
    review_link(&mut w, 0x56, 30, 50).unwrap();
    assert!(enrollment(&w, &second).revoked, "stays revoked: a new token takes its place");
    assert!(screen_shows_to(&mut w, 0x56, 0x6a, true).unwrap_err().to_string().contains("revoked"));

    // A hub not in review mode revokes every reviewer link at start.
    let third = enrollment_of(&review_link(&mut w, 0x57, 30, 50).unwrap());
    let off = w.hub(Command::HubReviewPairing(ReviewPairing::default())).unwrap();
    assert!(matches!(off.output, Output::Done), "{:?}", off.output);
    assert!(enrollment(&w, &third).revoked);
    assert!(matches!(w.hub(Command::HubReviewPairing(ReviewPairing::default())).unwrap().output, Output::Skipped { .. }), "none left");

    // It lasts its days, no more.
    let fourth = enrollment_of(&review_link(&mut w, 0x58, 1, 50).unwrap());
    w.pass(DAY_MS);
    assert!(screen_shows_to(&mut w, 0x58, 0x6b, true).unwrap_err().to_string().contains("expired"));
    assert!(!enrollment(&w, &fourth).revoked);

    // Its bounds, and an owner's name, are refused.
    for (days, uses) in [(0, 50), (REVIEW_LINK_MOST_DAYS + 1, 50), (30, 0), (30, REVIEW_LINK_MOST_USES + 1)] {
        assert!(review_link(&mut w, 0x59, days, uses).is_err(), "{days} days, {uses} uses");
    }
    let owner_name = w.store.find::<Member>(w.owner.as_str()).unwrap().unwrap().name;
    let named_owner = w.hub(Command::HubReviewPairing(ReviewPairing { digest: Some(digest(0x5a)), member: owner_name, days: 30, max_uses: 50 })).unwrap_err();
    assert!(named_owner.to_string().contains("no owner"), "{named_owner}");
    // Only the hub says it: no member, nor any thread.
    let by_member = w.send(w.member(), Command::HubReviewPairing(ReviewPairing { digest: Some(digest(0x5b)), member: String::new(), days: 30, max_uses: 50 }));
    assert!(by_member.is_err(), "{by_member:?}");
    let by_reviewer = w.send(as_reviewer, Command::HubReviewPairing(ReviewPairing { digest: Some(digest(0x5c)), member: String::new(), days: 30, max_uses: 50 }));
    assert!(by_reviewer.is_err(), "{by_reviewer:?}");
}

/// A screen turned away or gone never ends a reviewer link for the rest:
/// it is revoked only for a plain link.
#[test]
fn an_ended_request_never_revokes_a_reviewer_link() {
    let mut w = World::new();
    local_hub(&mut w);
    let id = enrollment_of(&review_link(&mut w, 0x5d, 30, 50).unwrap());
    let request = screen_shows_to(&mut w, 0x5d, 0x6c, true).unwrap();
    // Approved at once: an end said after it changes nothing.
    assert!(matches!(w.hub(Command::HubPairingEnded(PairingEnded { request, why: "the screen went away".into() })).unwrap().output, Output::Skipped { .. }));
    assert!(!enrollment(&w, &id).revoked);
    screen_shows_to(&mut w, 0x5d, 0x6d, true).unwrap();
    assert_eq!(enrollment(&w, &id).uses, 2);
}

/// A reviewer link that ends takes the screens it let in with it: rotated
/// to a new token, revoked by an owner, or ended by a hub not in review
/// mode, each device it paired is revoked (and said so). A revoked link is
/// never dropped, so its token said again long after still finds it
/// revoked.
#[test]
fn a_reviewer_link_that_ends_revokes_the_devices_it_paired() {
    let mut w = World::new();
    local_hub(&mut w);
    let devices_of = |w: &World, link: &EnrollmentId| -> Vec<Device> {
        enrollment(w, link).joined.iter().map(|id| w.store.find::<Device>(id).unwrap().unwrap()).collect()
    };

    // Rotated: the old link's devices go, the new link's stay.
    let first = enrollment_of(&review_link(&mut w, 0x71, 30, 50).unwrap());
    screen_shows_to(&mut w, 0x71, 0x81, true).unwrap();
    screen_shows_to(&mut w, 0x71, 0x82, true).unwrap();
    assert!(devices_of(&w, &first).iter().all(|d| !d.revoked));
    let rotated = review_link(&mut w, 0x72, 30, 50).unwrap();
    assert_eq!(events_of(&rotated.events, EventKind::DeviceRevoked).len(), 2);
    assert!(devices_of(&w, &first).iter().all(|d| d.revoked), "the old link's screens are out");
    let second = enrollment_of(&rotated);
    screen_shows_to(&mut w, 0x72, 0x83, true).unwrap();
    assert!(devices_of(&w, &second).iter().all(|d| !d.revoked));

    // Revoked by an owner: its devices go with it.
    let revoked = w.ok(w.member(), Command::TokenRevoke(OnEnrollment { enrollment: second.clone() }));
    assert_eq!(events_of(&revoked.events, EventKind::DeviceRevoked).len(), 1);
    assert!(devices_of(&w, &second).iter().all(|d| d.revoked));

    // Ended by a hub not in review mode: the same.
    let third = enrollment_of(&review_link(&mut w, 0x73, 30, 50).unwrap());
    screen_shows_to(&mut w, 0x73, 0x84, true).unwrap();
    let off = w.hub(Command::HubReviewPairing(ReviewPairing::default())).unwrap();
    assert_eq!(events_of(&off.events, EventKind::DeviceRevoked).len(), 1);
    assert!(devices_of(&w, &third).iter().all(|d| d.revoked));

    // Never dropped: a day and more past its end, its token said again
    // finds it revoked, and makes no new link.
    w.pass(31 * DAY_MS + ENROLLMENT_KEPT_MS);
    review_link(&mut w, 0x55, 30, 50).unwrap();
    let again = review_link(&mut w, 0x71, 30, 50).unwrap();
    assert_eq!(enrollment_of(&again), first, "the same link, still there");
    assert!(enrollment(&w, &first).revoked, "and still revoked");
    assert!(screen_shows_to(&mut w, 0x71, 0x85, true).unwrap_err().to_string().contains("revoked"));
}
