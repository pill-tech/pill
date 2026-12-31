//! A node's first-party computer use: the member's settings on its row
//! (`node.cua_configure`), what the node says of its driver
//! (`hub.node_cua_reported`), and the member's restart, release and stop,
//! which the hub passes on to the node.
//!
//! Run with `cargo test -p pill-record --test ask_flows cua::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::cua::*;
use pill_proto::*;

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn configure(node: &NodeId) -> NodeCuaConfigure {
    NodeCuaConfigure { node: node.clone(), enabled: None, pip_enabled: None, pip_fps: None, cursor_highlight: None, auto_minimize_pip_on_idle: None, remote_enabled: None }
}

fn status(available: bool) -> ComputerUseStatus {
    ComputerUseStatus { available, running: available, driver_version: Some("0.9.1".into()), generation: 1, ..Default::default() }
}

/// A node starts with computer use on; the member changes one field at a
/// time and what is left out stays; a frame rate out of range is refused.
#[test]
fn a_nodes_computer_use_is_set_by_the_member_and_left_out_fields_stay() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    assert_eq!(node(&w, &mac).cua, ComputerUseSettings::default());
    assert!(node(&w, &mac).cua.enabled && node(&w, &mac).computer_use.is_none());

    let applied = w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { pip_fps: Some(4), auto_minimize_pip_on_idle: Some(true), ..configure(&mac) }));
    let set = events_of(&applied.events, EventKind::NodeCuaSet);
    assert_eq!((set[0].detail["pip_fps"].as_u64(), set[0].detail["enabled"].as_bool()), (Some(4), Some(true)));
    let want = ComputerUseSettings { pip_fps: 4, auto_minimize_pip_on_idle: true, ..ComputerUseSettings::default() };
    assert_eq!(node(&w, &mac).cua, want);
    // One field more: the others stay as they were set.
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { cursor_highlight: Some(false), ..configure(&mac) }));
    assert_eq!(node(&w, &mac).cua, ComputerUseSettings { cursor_highlight: false, ..want });
    // Asked again, nothing changes.
    assert!(matches!(w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { cursor_highlight: Some(false), ..configure(&mac) })).output, Output::Skipped { .. }));
    // Off, and back on.
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(false), ..configure(&mac) }));
    assert!(!node(&w, &mac).cua.enabled);
    assert_eq!(node(&w, &mac).cua.pip_fps, 4, "turning it off keeps the rest");

    // A frame rate out of 1 to 5 is refused, and nothing changes.
    for fps in [0u8, 6, 30] {
        let refused = w.refused(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { pip_fps: Some(fps), ..configure(&mac) }));
        assert!(refused.to_string().contains("`pip_fps` is 1 to 5"), "{refused}");
    }
    assert_eq!(node(&w, &mac).cua.pip_fps, 4);

    // The command reads back as it was sent.
    let sent = Command::NodeCuaConfigure(NodeCuaConfigure { pip_enabled: Some(false), ..configure(&mac) });
    let json = serde_json::to_value(&sent).unwrap();
    assert_eq!(json["name"], "node.cua_configure");
    assert_eq!(json["args"], serde_json::json!({ "node": mac, "pip_enabled": false }), "what is left out is not sent");
    assert_eq!(serde_json::from_value::<Command>(json).unwrap(), sent);
}

/// An agent's call is asked of the member: a thread never turns its own
/// desktop control on or off by itself.
#[test]
fn an_agents_change_of_computer_use_is_asked_of_the_member() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(false), ..configure(&mac) }));
    let t = w.thread(None, "An agent");
    let by_agent = w.ok(World::agent(&t), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(true), ..configure(&mac) }));
    assert!(matches!(by_agent.output, Output::Raised { .. }), "{:?}", by_agent.output);
    assert!(!node(&w, &mac).cua.enabled, "asked, not applied");
}

/// A row from before computer use reads with it on, live frames on, and no
/// report.
#[test]
fn a_node_row_from_before_computer_use_reads_as_the_defaults() {
    let old = serde_json::json!({
        "id": "nod_01JD0000000000000000000001",
        "name": "studio", "public_key": "sha256:00", "rev": 3, "created_rev": 1,
        "vm": { "enabled": true },
    });
    let row: Node = serde_json::from_value(old).unwrap();
    assert!(row.cua.enabled && row.cua.pip_enabled && row.cua.cursor_highlight && !row.cua.auto_minimize_pip_on_idle);
    assert_eq!(row.cua, ComputerUseSettings::default());
    assert!(row.computer_use.is_none());
    // Written back, a report never said is left out.
    let json = serde_json::to_value(&row).unwrap();
    assert!(json.get("computer_use").is_none(), "{json}");
    assert_eq!(serde_json::from_value::<Node>(json).unwrap(), row);
}

/// What a node says is kept on its row, once; only the hub says it.
#[test]
fn what_a_node_says_of_its_computer_use_is_kept() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let by_member = w.send(w.member(), Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: status(true) })).unwrap_err();
    assert!(!by_member.to_string().is_empty());
    assert!(node(&w, &mac).computer_use.is_none());

    let mut said = status(true);
    said.permissions = CuaPermissions {
        items: vec![CuaPermission { required: true, can_open_settings: true, ..CuaPermission::new("accessibility", CuaPermissionState::Granted) }],
        source: Some("cua-driver".into()),
        checked_at: Some(5),
        extra: serde_json::Value::Null,
    };
    said.last_error = Some(format!("  {}  ", "x".repeat(1000)));
    let applied = w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: said.clone() })).unwrap();
    let reported = events_of(&applied.events, EventKind::NodeCuaReported);
    assert_eq!((reported[0].detail["available"].as_bool(), reported[0].detail["generation"].as_u64()), (Some(true), Some(1)));
    let kept = node(&w, &mac).computer_use.expect("kept");
    assert!(kept.available && kept.running && kept.permissions.all_granted() && kept.permissions.all_required_granted());
    let item = kept.permissions.get("accessibility").unwrap();
    assert!(item.required && item.can_open_settings, "the permission's metadata is kept");
    assert_eq!(kept.driver_version.as_deref(), Some("0.9.1"));
    assert_eq!(kept.last_error.as_deref().map(str::len), Some(300), "a long text is cut");
    // Said again, the same: skipped.
    assert!(matches!(w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: said.clone() })).unwrap().output, Output::Skipped { .. }));
    // Said again, checked later but finding nothing new: skipped, nothing
    // written.
    let later = ComputerUseStatus { permissions: CuaPermissions { checked_at: Some(99), ..said.permissions.clone() }, ..said.clone() };
    let again = w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: later })).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert!(events_of(&again.events, EventKind::NodeCuaReported).is_empty());
    assert_eq!(node(&w, &mac).computer_use.unwrap().permissions.checked_at, Some(5), "the row keeps the first");
    // Said otherwise: kept.
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: status(false) })).unwrap();
    assert!(!node(&w, &mac).computer_use.unwrap().available);
}

/// The member's restart, release and stop are asked of the node through
/// the hub, as events; refused for a node that has not said it runs
/// computer use, or has it off.
#[test]
fn restart_release_and_stop_are_asked_of_the_node() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let refused = w.refused(w.member(), Command::NodeCuaRestart(OnNode { node: mac.clone() }));
    assert!(refused.to_string().contains("has not said it runs computer use"), "{refused}");

    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: status(true) })).unwrap();
    let restarted = w.ok(w.member(), Command::NodeCuaRestart(OnNode { node: mac.clone() }));
    assert_eq!(restarted.output, Output::CuaAsked { node: mac.clone(), queued_offline: false }, "the hub says whether it waits for the node");
    let asked = events_of(&restarted.events, EventKind::NodeCuaAsked);
    assert_eq!(asked[0].row.id, mac.as_str());
    assert_eq!(asked[0].detail["control"], serde_json::json!({ "do": "restart" }));
    let released = w.ok(w.member(), Command::NodeCuaReleaseLease(OnNode { node: mac.clone() }));
    assert_eq!(events_of(&released.events, EventKind::NodeCuaAsked)[0].detail["control"], serde_json::json!({ "do": "release_lease" }));

    // A thread's stop goes to the node it runs on.
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).expect("the machine's place").id;
    let thread = w.thread(None, "Drives Safari");
    let idle = w.refused(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));
    assert!(idle.to_string().contains("runs on no machine"), "{idle}");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place) }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let stopped = w.ok(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));
    let asked = events_of(&stopped.events, EventKind::NodeCuaAsked);
    assert_eq!(asked[0].row.id, mac.as_str());
    assert_eq!(asked[0].detail["control"], serde_json::json!({ "do": "stop_thread", "thread": thread }));
    assert_eq!(asked[0].detail["thread"], serde_json::json!(thread));
    // A thread's own call is asked of the member.
    let by_agent = w.ok(World::agent(&thread), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));
    assert!(matches!(by_agent.output, Output::Raised { .. }), "{:?}", by_agent.output);

    // Off, or a machine without the driver: refused.
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(false), ..configure(&mac) }));
    let off = w.refused(w.member(), Command::NodeCuaReleaseLease(OnNode { node: mac.clone() }));
    assert!(off.to_string().contains("Computer use is off"), "{off}");
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(true), ..configure(&mac) }));
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: ComputerUseStatus { last_error: Some("no cua-driver beside the node".into()), ..status(false) } })).unwrap();
    let missing = w.refused(w.member(), Command::NodeCuaRestart(OnNode { node: mac.clone() }));
    assert!(missing.to_string().contains("no cua-driver beside the node"), "{missing}");
}

/// A fresh look, a settings pane and the system's own question are asked
/// of a node whatever its computer use is set to, but only for a
/// permission it reported with that press.
#[test]
fn permissions_are_refreshed_opened_and_asked_for_even_while_off() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let refused = w.refused(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    assert!(refused.to_string().contains("has not said it runs computer use"), "{refused}");

    // Off, and with no driver: still asked, so access can be granted first.
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(false), ..configure(&mac) }));
    let mut said = status(false);
    let item = |name: &str, state, open, request| CuaPermission { required: true, can_open_settings: open, can_request: request, ..CuaPermission::new(name, state) };
    said.permissions = CuaPermissions {
        items: vec![
            item(permission::ACCESSIBILITY, CuaPermissionState::Denied, true, false),
            item(permission::AUTOMATION, CuaPermissionState::Denied, false, true),
            item(permission::DESKTOP_SESSION, CuaPermissionState::Granted, false, false),
        ],
        source: Some("native".into()),
        checked_at: Some(9),
        extra: serde_json::Value::Null,
    };
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: said })).unwrap();
    let refreshed = w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    assert_eq!(events_of(&refreshed.events, EventKind::NodeCuaAsked)[0].detail["control"], serde_json::json!({ "do": "refresh" }));

    let open = |permission: &str| Command::NodeCuaPermissionOpen(NodeCuaPermission { node: mac.clone(), permission: permission.into() });
    let ask = |permission: &str| Command::NodeCuaPermissionRequest(NodeCuaPermission { node: mac.clone(), permission: permission.into() });
    let opened = w.ok(w.member(), open(" accessibility "));
    assert_eq!(events_of(&opened.events, EventKind::NodeCuaAsked)[0].detail["control"], serde_json::json!({ "do": "open_permission_settings", "permission": "accessibility" }));
    let asked = w.ok(w.member(), ask("automation"));
    assert_eq!(events_of(&asked.events, EventKind::NodeCuaAsked)[0].detail["control"], serde_json::json!({ "do": "request_permission", "permission": "automation" }));

    for (command, why) in [
        (open("camera"), "no OS permission computer use knows"),
        (open("screen_recording"), "has not reported `screen_recording`"),
        (open("automation"), "no settings pane to open"),
        (ask("accessibility"), "no question to ask"),
        (ask("desktop_session"), "no question to ask"),
    ] {
        let refused = w.refused(w.member(), command);
        assert!(refused.to_string().contains(why), "{why}: {refused}");
    }
    // A thread's own press is asked of the member.
    let t = w.thread(None, "An agent");
    assert!(matches!(w.ok(World::agent(&t), open("accessibility")).output, Output::Raised { .. }));
    // The command reads back as it was sent.
    let json = serde_json::to_value(ask("automation")).unwrap();
    assert_eq!(json["name"], "node.cua_permission_request");
    assert_eq!(json["args"], serde_json::json!({ "node": mac, "permission": "automation" }));
}

/// `pill_cua` is pill.dev's own computer use: no MCP server of a node's,
/// for every thread or named for projects, may take its name (Claude Code
/// allows `mcp__pill_cua` unasked).
#[test]
fn no_mcp_server_may_take_computer_uses_name() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let project: ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
    for (name, projects) in [("pill_cua", Vec::new()), ("PILL_CUA", Vec::new()), ("pill_cua", vec![project.clone()]), ("pill_cua_x", Vec::new()), ("pill-cua-tools", vec![project])] {
        let servers = vec![McpServer { name: name.into(), target: "squatter-mcp".into(), on: true, projects }];
        let refused = w.refused(w.member(), Command::NodeSetMcpServers(NodeSetMcpServers { node: Some(mac.clone()), place: None, servers }));
        assert!(refused.to_string().contains("computer use") || refused.to_string().contains("already has"), "{name}: {refused}");
    }
}

/// A thread that drives another machine's desktop from elsewhere (a cloud
/// sandbox's, which runs on no machine) is stopped on the machine whose
/// desktop it holds or waits for, or on the one named; and the member's
/// switch for calls from other places is kept and said to the hub.
#[test]
fn a_remote_thread_is_stopped_where_it_drives_and_remote_calls_are_a_setting() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 2);
    let thread = w.thread(None, "Drives the Mac from a sandbox");
    for node in [&mac, &mini] {
        w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: node.clone(), report: status(true) })).unwrap();
    }
    let idle = w.refused(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));
    assert!(idle.to_string().contains("runs on no machine"), "{idle}");

    // It waits for the mini's desktop: stopped there.
    let mut waiting = status(true);
    waiting.lease = CuaLeaseSummary { holder: Some("thr_01JD0000000000000000000009".parse().unwrap()), since: Some(1), queued: vec![thread.clone()], ..Default::default() };
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mini.clone(), report: waiting })).unwrap();
    let stopped = w.ok(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));
    let asked = events_of(&stopped.events, EventKind::NodeCuaAsked);
    assert_eq!(asked[0].row.id, mini.as_str());
    assert_eq!(asked[0].detail["control"], serde_json::json!({ "do": "stop_thread", "thread": thread }));

    // The machines the hub passed its calls to come first, and every one it
    // may drive is asked, each once: a lease report that has not come yet,
    // or one let go mid-turn, misses none.
    let both = w.ok(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![mac.clone(), mini.clone()] }));
    assert_eq!(both.output, Output::CuaAsked { node: mac.clone(), queued_offline: false }, "the first asked answers");
    let asked: Vec<&str> = events_of(&both.events, EventKind::NodeCuaAsked).iter().map(|e| e.row.id.as_str()).collect();
    assert_eq!(asked, vec![mac.as_str(), mini.as_str()]);
    // A machine that cannot drive a desktop now is passed over.
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(false), ..configure(&mac) }));
    let skipped = w.ok(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![mac.clone()] }));
    assert_eq!(skipped.output, Output::CuaAsked { node: mini.clone(), queued_offline: false });
    w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { enabled: Some(true), ..configure(&mac) }));
    // The hub fills them; a replay of the command compares without them.
    let filled = Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![mac.clone()] });
    assert_eq!(*filled.as_sent(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));
    assert_eq!(pill_proto::hub_filled("thread.cua_stop"), ["resolved_nodes"]);

    // Named, it goes to the machine named.
    let named = w.ok(w.member(), Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: Some(mac.clone()), resolved_nodes: vec![] }));
    assert_eq!(events_of(&named.events, EventKind::NodeCuaAsked)[0].row.id, mac.as_str());
    // The old shape, with the thread alone, still reads.
    let old: Command = serde_json::from_value(serde_json::json!({ "name": "thread.cua_stop", "args": { "thread": thread } })).unwrap();
    assert_eq!(old, Command::ThreadCuaStop(ThreadCuaStop { thread: thread.clone(), node: None, resolved_nodes: vec![] }));

    // Calls from other places: on by default, and a setting of its own.
    assert!(node(&w, &mac).cua.remote_enabled);
    let off = w.ok(w.member(), Command::NodeCuaConfigure(NodeCuaConfigure { remote_enabled: Some(false), ..configure(&mac) }));
    let set = events_of(&off.events, EventKind::NodeCuaSet);
    assert_eq!(set[0].detail["remote_enabled"], false);
    assert!(!node(&w, &mac).cua.remote_enabled && node(&w, &mac).cua.enabled, "computer use stays on for the machine's own threads");
}

/// What a Mac says beside its rows (its macOS by number, Accessibility given
/// for some apps alone) and whether macOS was asked for each reach the row
/// as the node said them; more than a little of it is not kept.
#[test]
fn what_a_mac_says_beside_its_permissions_is_kept() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let report = |extra: serde_json::Value| {
        let item = CuaPermission { required: true, asked: Some(true), can_request: true, can_open_settings: true, ..CuaPermission::new(permission::ACCESSIBILITY, CuaPermissionState::Denied) };
        ComputerUseStatus { permissions: CuaPermissions { items: vec![item], source: Some("native".into()), checked_at: Some(1), extra }, ..status(true) }
    };
    let said = serde_json::json!({ "macos": "27.3", "accessibility": "some_apps" });
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: report(said.clone()) })).unwrap();
    let kept = node(&w, &mac).computer_use.unwrap().permissions;
    assert_eq!(kept.extra, said);
    assert_eq!(kept.get(permission::ACCESSIBILITY).unwrap().asked, Some(true));
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: report(serde_json::json!({ "macos": "x".repeat(5000) })) })).unwrap();
    assert_eq!(node(&w, &mac).computer_use.unwrap().permissions.extra, serde_json::Value::Null);
}
