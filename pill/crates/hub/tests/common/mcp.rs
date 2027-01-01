//! What the tests of the hub's skills and MCP servers share
//! (`architecture/centralized-skills-and-mcp`): stand-in nodes that speak
//! them, a turn taken, a skill's file read a piece at a time, and an MCP
//! message sent, passed on and answered through the hub. Used by
//! `hub_skills.rs`, `mcp_proxy.rs` and `centralized_skills_mcp_e2e.rs`.

use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, HUB_MCP_PROXY_FEATURE, HUB_SKILLS_FEATURE};
use pill_proto::{McpHostCatalog, McpProxyReply, McpProxyReq, ReadSkillBlob, ReadSkillBundle, SkillBlobPiece, SkillBundlePiece, ThreadId};
use serde_json::{json, Value};

use super::*;

/// What a node that hosts and reaches the hub's MCP servers says it takes:
/// one that holds an Integration's server in its own sandbox too, its network
/// included, as a Mac or a Linux machine does.
pub const MCP_FEATURES: &[&str] = &["durable_steer", HUB_MCP_PROXY_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE];

/// What a node that takes the hub's skills (or not) says it takes.
pub async fn speaking(hub: &HubProcess, id: &str, key: &str, skills: bool) -> StandIn {
    let features: &[&str] = if skills { &["durable_steer", HUB_SKILLS_FEATURE] } else { &["durable_steer"] };
    match StandIn::hello_full(&hub.address(), id, key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// The next turn sent to `node`, said applied.
pub async fn take_turn(node: &mut StandIn) -> StartTurn {
    let turn = node.until("a turn", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None }).await;
    node.applied(&turn.id).await;
    turn
}

/// One piece of a skill's file, by its hash, from `offset`.
pub async fn piece(node: &mut StandIn, n: u32, sha256: &str, offset: u64) -> SkillBlobPiece {
    let id = format!("sk-{n}");
    node.send(&NodeFrame::ReadSkillBlob(ReadSkillBlob { id: id.clone(), sha256: sha256.to_owned(), offset, length: 0 })).await;
    node.until("a piece of a skill's file", |frame| match frame {
        HubFrame::SkillBlobPiece(piece) if piece.id == id => Some(piece.clone()),
        _ => None,
    })
    .await
}

/// One piece of a whole skill's archive, by its bundle's hash, from `offset`.
pub async fn bundle_piece(node: &mut StandIn, n: u32, bundle_hash: &str, offset: u64) -> SkillBundlePiece {
    let id = format!("sb-{n}");
    node.send(&NodeFrame::ReadSkillBundle(ReadSkillBundle { id: id.clone(), bundle_hash: bundle_hash.to_owned(), offset, length: 0 })).await;
    node.until("a piece of a skill's archive", |frame| match frame {
        HubFrame::SkillBundlePiece(piece) if piece.id == id => Some(piece.clone()),
        _ => None,
    })
    .await
}

/// A piece's bytes.
pub fn bytes(piece: &SkillBlobPiece) -> Vec<u8> {
    pill_proto::sandbox_tunnel::b64_decode(&piece.base64).unwrap()
}

/// A machine paired and welcomed with `features`.
pub async fn machine(hub: &HubProcess, name: &str, features: &[&str]) -> (String, StandIn) {
    let (id, key) = hub.pair(name);
    match StandIn::hello_full(&hub.address(), &id, &key, None, false, features).await {
        Greeted::Welcomed(node, _) => (id, node),
        Greeted::Refused(why) => panic!("{name} not welcomed: {why}"),
    }
}

/// A machine paired and welcomed with [`MCP_FEATURES`], with its key to
/// welcome it again.
pub async fn keyed(hub: &HubProcess, name: &str) -> (String, String, StandIn) {
    let (id, key) = hub.pair(name);
    (id.clone(), key.clone(), welcome(hub, &id, &key).await)
}

/// A machine welcomed (again) with [`MCP_FEATURES`].
pub async fn welcome(hub: &HubProcess, id: &str, key: &str) -> StandIn {
    match StandIn::hello_full(&hub.address(), id, key, None, false, MCP_FEATURES).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("{id} not welcomed: {why}"),
    }
}

/// The next catalog `node` is sent that `wanted` takes.
pub async fn catalog(node: &mut StandIn, what: &str, wanted: impl Fn(&McpHostCatalog) -> bool) -> McpHostCatalog {
    node.until(what, |frame| match frame {
        HubFrame::McpHostCatalog(catalog) if wanted(catalog) => Some(catalog.clone()),
        _ => None,
    })
    .await
}

/// A `tools/list` of a harness's session `session-1`.
pub fn request(call_id: &str, thread: &ThreadId, server: &str, id: u64) -> NodeFrame {
    request_in(call_id, thread, server, "session-1", json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list" }), true)
}

/// A message of a harness's session for a server, as its node sends it.
pub fn request_in(call_id: &str, thread: &ThreadId, server: &str, session: &str, message: Value, expects_reply: bool) -> NodeFrame {
    NodeFrame::McpProxyReq(McpProxyReq { call_id: call_id.into(), thread: thread.clone(), server: server.parse().unwrap(), session_id: Some(session.into()), message, expects_reply })
}

/// The answer under the caller's own call id.
pub async fn reply(node: &mut StandIn, call_id: &str) -> McpProxyReply {
    node.until(&format!("an MCP reply to {call_id}"), |frame| match frame {
        HubFrame::McpProxyReply(reply) if reply.call_id == call_id => Some(reply.clone()),
        _ => None,
    })
    .await
}

/// The next message the hub passes on to a host.
pub async fn asked(node: &mut StandIn) -> McpProxyReq {
    node.until("an MCP call passed on", |frame| if let HubFrame::McpProxyReq(req) = frame { Some(req.clone()) } else { None }).await
}

/// A host's empty result for a request passed on.
pub fn answer(req: &McpProxyReq) -> NodeFrame {
    NodeFrame::McpProxyReply(McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": {} })), error: None })
}

/// A reply's JSON-RPC error code, or 0.
pub fn code(reply: &McpProxyReply) -> i64 {
    reply.message.as_ref().and_then(|m| m.pointer("/error/code")).and_then(Value::as_i64).unwrap_or_default()
}

/// Starts a turn of a new thread of `project` on `node` and writes its
/// start: the thread, and the turn.
pub async fn running(client: &mut Client, node: &mut StandIn, node_id: &str, project: &str) -> (ThreadId, StartTurn) {
    let thread = client.created("thread.create", json!({ "title": "Read the docs", "harness": "a-harness", "project": project, "target": format!("node:{node_id}") }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Look it up" }));
    let wanted = id.clone();
    let turn = node.until("a turn", |f| if let HubFrame::StartTurn(t) = f { (t.thread == wanted).then(|| t.clone()) } else { None }).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    let acked_id = id.clone();
    node.until("its first piece, acknowledged", move |frame| acked(frame, &acked_id, 1)).await;
    (id, turn)
}

/// The hub's close of every session of a server at `node`.
pub async fn closed_all(node: &mut StandIn, server: &str) {
    let wanted = server.to_owned();
    node.until("a close of every session", move |f| matches!(f, HubFrame::McpProxyClose(c) if c.server.as_str() == wanted && c.session_id.is_none()).then_some(())).await
}
