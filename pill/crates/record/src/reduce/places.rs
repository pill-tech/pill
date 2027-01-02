//! Places (spec 18): nodes paused, resumed and turned off, the node on the
//! hub's machine switched on and off, the hub paused, join and pairing
//! tokens, how screens reach the hub, and sandbox providers.
//!
//! A token is made by the hub, which shows it once and gives the record
//! only its digest. The record decides whether it still lets one in: it is
//! not revoked, not expired, and not used as often as it allows.

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use super::named;
use super::upkeep::{hub_node, hub_set_node};
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

/// `sha256:` and 64 hex digits, as the hub fills it.
fn a_digest(digest: &str) -> R<()> {
    let hex = digest.strip_prefix("sha256:").unwrap_or("");
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return invalid("a token is made by the hub: send this command through the hub");
    }
    Ok(())
}

fn workspace(ctx: &Ctx) -> R<Workspace> {
    ctx.need(WORKSPACE_KEY)
}

/// The turns running on a node now.
fn running_on(ctx: &Ctx, node: &NodeId) -> R<Vec<Thread>> {
    Ok(ctx.list::<Thread>("1", &[])?.into_iter().filter(|t| t.node.as_ref() == Some(node) && t.state == ThreadState::Running).collect())
}

/// Sets a node's state. Off cuts the turns running on it. The node on the
/// hub's machine takes its place along: on while it runs, off otherwise.
fn set_state(ctx: &mut Ctx, id: &NodeId, state: NodeState) -> R<Output> {
    let mut row: Node = ctx.need(id.as_str())?;
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    if row.state == state {
        return skipped(match state {
            NodeState::Running => "it is running already",
            NodeState::Paused => "it is paused already",
            NodeState::Off => "it is off already",
        });
    }
    row.state = state;
    ctx.put(&mut row)?;
    let running = if state == NodeState::Off { running_on(ctx, id)? } else { Vec::new() };
    ctx.emit(
        EventKind::NodeStateSet,
        ctx::row_ref(&row),
        json!({ "state": state, "running": running.iter().map(|t| &t.id).collect::<Vec<_>>() }),
    );
    for thread in &running {
        if let Some(turn) = &thread.turn {
            ctx.emit(
                EventKind::ThreadInterruptAsked,
                ctx::row_ref(thread),
                json!({ "turn": turn, "by": ctx.actor, "why": format!("{} was turned off", row.name) }),
            );
        }
    }
    // The machine the hub is on is one place: its place follows its node.
    if workspace(ctx)?.local_node.as_ref() == Some(id) {
        if let Some(mut place) = hub_node(ctx)? {
            let want = if state.takes_work() { PlaceState::On } else { PlaceState::Off };
            if place.state != want {
                place.state = want;
                ctx.put(&mut place)?;
                ctx.emit(EventKind::HubNodeSet, ctx::row_ref(&place), json!({ "on": state.takes_work() }));
            }
        }
    }
    Ok(Output::Done)
}

pub(crate) fn node_pause(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.owner("node.pause", "pauses a machine")?;
    set_state(ctx, &a.node, NodeState::Paused)
}

pub(crate) fn node_resume(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.owner("node.resume", "resumes a machine")?;
    set_state(ctx, &a.node, NodeState::Running)
}

pub(crate) fn node_turn_off(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.owner("node.turn_off", "turns a machine off")?;
    set_state(ctx, &a.node, NodeState::Off)
}

/// `workspace.set_hub_node`: a member's is the owner's alone, as switching
/// the hub's machine on and off by name is ([`node_enable_on_hub`],
/// [`node_disable_on_hub`]).
pub(crate) fn set_hub_node(ctx: &mut Ctx, a: &HubSetNode) -> R<Output> {
    if matches!(ctx.actor, Actor::Member { .. }) {
        ctx.owner("workspace.set_hub_node", "says whether work runs on the hub's machine")?;
    }
    hub_set_node(ctx, a)
}

/// A standalone hub becomes a hub with a node: the node on its machine runs
/// threads (made, as a place, if there is none yet).
pub(crate) fn node_enable_on_hub(ctx: &mut Ctx, a: &NodeEnableOnHub) -> R<Output> {
    ctx.owner("node.enable_on_hub", "runs work on the hub's machine")?;
    let local = workspace(ctx)?.local_node;
    let mut changed = false;
    if let Some(node) = &local {
        if !matches!(set_state(ctx, node, NodeState::Running)?, Output::Skipped { .. }) {
            changed = true;
        }
    }
    let name = a.name.clone().or_else(|| workspace(ctx).ok().and_then(|w| w.hub_host).map(|h| h.name).filter(|n| !n.trim().is_empty()));
    if !matches!(hub_set_node(ctx, &HubSetNode { on: true, name })?, Output::Skipped { .. }) {
        changed = true;
    }
    if changed {
        Ok(Output::Done)
    } else {
        skipped("the hub's machine runs a node already")
    }
}

/// A hub with a node becomes a standalone hub: the node on its machine is
/// paused or turned off. The hub keeps running.
pub(crate) fn node_disable_on_hub(ctx: &mut Ctx, a: &NodeDisableOnHub) -> R<Output> {
    ctx.owner("node.disable_on_hub", "stops work on the hub's machine")?;
    let state = match a.mode {
        NodeStop::Pause => NodeState::Paused,
        NodeStop::Off => NodeState::Off,
    };
    match workspace(ctx)?.local_node {
        Some(node) => set_state(ctx, &node, state),
        // Not paired yet: its place alone says it takes no work.
        None => hub_set_node(ctx, &HubSetNode { on: false, name: None }),
    }
}

// ------------------------------------------------------------- the hub

fn set_hub_state(ctx: &mut Ctx, state: HubState) -> R<Output> {
    let mut row = workspace(ctx)?;
    if row.hub_state == state {
        return skipped(match state {
            HubState::Running => "the hub is running already",
            HubState::Paused => "the hub is paused already",
            HubState::Off => "the hub is off already",
        });
    }
    if row.hub_state == HubState::Off && state == HubState::Paused {
        return skipped("the hub is off");
    }
    row.hub_state = state;
    ctx.put(&mut row)?;
    // Every node is held while the hub is: named so a screen can say which.
    let nodes: Vec<NodeId> = ctx.list::<Node>("1", &[])?.into_iter().filter(|n| !n.revoked && n.state == NodeState::Running).map(|n| n.id).collect();
    ctx.emit(EventKind::HubStateSet, ctx::row_ref(&row), json!({ "state": state, "nodes": nodes }));
    Ok(Output::Done)
}

pub(crate) fn pause_hub(ctx: &mut Ctx) -> R<Output> {
    ctx.owner("workspace.pause_hub", "pauses the hub")?;
    set_hub_state(ctx, HubState::Paused)
}

pub(crate) fn resume_hub(ctx: &mut Ctx) -> R<Output> {
    ctx.owner("workspace.resume_hub", "resumes the hub")?;
    set_hub_state(ctx, HubState::Running)
}

pub(crate) fn turn_off_hub(ctx: &mut Ctx) -> R<Output> {
    ctx.owner("workspace.turn_off_hub", "turns the hub off")?;
    set_hub_state(ctx, HubState::Off)
}

/// What an earlier hub left in the record, put right each time the hub
/// starts: how many rows changed. It reads whole tables (of the jobs and
/// their events, only what is new since the last start), so it is a start's
/// alone, never a refresh's on a hub at work.
fn put_right_at_start(ctx: &mut Ctx) -> R<usize> {
    // A project made before every project had its fixed rules page is given
    // one.
    let seeded = super::wiki::seed_missing_rules(ctx)?;
    // An account an older record kept as held by a node is the hub's now:
    // one with no credential here needs signing in again, and says so.
    let seeded = seeded + super::account::retire_node_held(ctx)?;
    // What an earlier hub kept of Gemini CLI, which pill no longer runs.
    let seeded = seeded + super::account::retire_gemini_cli(ctx)?;
    // What an earlier hub left of a harness that never reaches the gateway
    // (Muse Code) on an API provider or pill-router.
    let seeded = seeded + super::account::clean_non_gateway_routing(ctx)?;
    // A skill's or MCP server's address an earlier hub kept with a user
    // name, token or password in it, cut, and the asks and removed rows
    // that quote it. Until this runs (the moments a starting hub reads its
    // record before it is told where it is reached), a row is still read
    // back with the address cut: `NodeSkill::from` and `McpServer::target`
    // are always written so.
    let seeded = seeded + super::upkeep::scrub_tool_userinfo(ctx)?;
    // A sandbox preview's or a download link's key an earlier hub kept in an
    // ended job, or in what the history says of any, cut. Told as the hub's
    // own start, never as an event of the jobs' (it would set off the
    // routines on them again): the record's revision moves on, so a screen
    // holding one of them is sent it cut.
    let job_keys_cut = super::upkeep::scrub_job_keys(ctx)?;
    if job_keys_cut > 0 {
        let row = workspace(ctx)?;
        ctx.emit(EventKind::ConnectionSet, ctx::row_ref(&row), json!({ "job_keys_scrubbed": job_keys_cut }));
    }
    let seeded = seeded + job_keys_cut;
    // A soft supersession edge an earlier hub wrote onto the Rules page or
    // a pinned page, dropped: whatever Memory's setting, as the index is
    // read either way. Only the index changes, never a row, so it counts
    // as nothing seeded.
    crate::curated::clear_standing_edges(ctx.conn)?;
    // And one an earlier hub's enrichment wrote onto a subwiki entry by a
    // sibling entry or a page elsewhere (a film's page by another film's).
    crate::curated::clear_cross_entry_edges(ctx.conn)?;
    Ok(seeded)
}

/// What the hub found at start, or when it was asked to look again
/// ([`ConnectionFound::refresh`]). A hub that was turned off runs again at
/// its start.
pub(crate) fn connection_found(ctx: &mut Ctx, a: &ConnectionFound) -> R<Output> {
    let seeded = if a.refresh { 0 } else { put_right_at_start(ctx)? };
    let mut row = workspace(ctx)?;
    let before = (row.hub_host.clone(), row.connection.clone(), row.hub_state);
    if let Some(host) = a.host.clone().filter(|h| !h.name.trim().is_empty()) {
        row.hub_host = Some(HubHost { name: host.name.trim().to_owned(), os: host.os.trim().to_owned(), capacity: host.capacity });
    }
    if !a.local.trim().is_empty() {
        row.connection.local = a.local.trim().to_owned();
    }
    row.connection.tailscale.found = a.tailscale.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(|t| t.trim_end_matches('/').to_owned());
    // Served, nothing is left to set up; not served, the line that serves it.
    row.connection.tailscale.setup = match row.connection.tailscale.found {
        Some(_) => None,
        None => a.tailscale_setup.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned),
    };
    // The local network, as the tailnet: found while the clients' address
    // listens beyond this machine; otherwise what makes it.
    row.connection.lan.found = a.lan.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.trim_end_matches('/').to_owned());
    row.connection.lan.setup = match row.connection.lan.found {
        Some(_) => None,
        None => a.lan_setup.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned),
    };
    // What the hub is at the relay: its id and key, said at each start. A
    // hub from before relays says nothing, and what is kept stays.
    if let Some(available) = a.relay_available {
        row.connection.relay.available = available;
    }
    if let Some(id) = a.relay_hub_id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        relay_hub_id(id)?;
        row.connection.relay.hub_id = Some(id.to_owned());
    }
    if let Some(key) = a.relay_hub_key.as_deref().map(str::trim).filter(|key| !key.is_empty()) {
        relay_hub_key(key)?;
        row.connection.relay.hub_key = Some(key.to_owned());
    }
    if row.hub_state == HubState::Off && !a.refresh {
        row.hub_state = HubState::Running;
    }
    if (row.hub_host.clone(), row.connection.clone(), row.hub_state) == before {
        return if seeded > 0 { Ok(Output::Done) } else { skipped("it is that already") };
    }
    let state = row.hub_state;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ConnectionSet,
        ctx::row_ref(&row),
        json!({ "host": row.hub_host, "lan": row.connection.lan.found, "lan_setup": row.connection.lan.setup, "tailscale": row.connection.tailscale.found, "tailscale_setup": row.connection.tailscale.setup, "relay": row.connection.relay }),
    );
    if before.2 != state {
        ctx.emit(EventKind::HubStateSet, ctx::row_ref(&row), json!({ "state": state, "nodes": [] }));
    }
    Ok(Output::Done)
}

pub(crate) fn set_connection(ctx: &mut Ctx, a: &SetConnection) -> R<Output> {
    ctx.owner("workspace.set_connection", "changes how screens reach the hub")?;
    let mut row = workspace(ctx)?;
    let before = row.connection.clone();
    if let Some(on) = a.tailscale {
        row.connection.tailscale.on = on;
    }
    if let Some(on) = a.lan {
        row.connection.lan.on = on;
    }
    if let Some(prefer) = a.prefer_tailnet {
        row.connection.prefer_tailnet = prefer;
    }
    if let Some(custom) = &a.custom {
        let custom = custom.trim().trim_end_matches('/');
        if custom.is_empty() {
            row.connection.custom = None;
        } else {
            row.connection.custom = Some(hub_address(custom)?);
        }
    }
    if let Some(url) = &a.relay_url {
        let url = url.trim().trim_end_matches('/');
        row.connection.relay.url = if url.is_empty() { None } else { Some(relay_address(url)?) };
    }
    match a.relay {
        Some(true) if !row.connection.relay.available || row.connection.relay.hub_id.is_none() || row.connection.relay.hub_key.is_none() => {
            return invalid("this hub has not said its relay key yet: restart it on a version with the pill.link relay");
        }
        Some(on) => {
            if on && !row.connection.relay.on {
                row.connection.relay.turns_on = row.connection.relay.turns_on.saturating_add(1);
            }
            row.connection.relay.on = on;
        }
        None => {}
    }
    if row.connection == before {
        return skipped("it is that already");
    }
    ctx.put(&mut row)?;
    ctx.emit_shown(EventKind::ConnectionSet, ctx::row_ref(&row), json!({ "connection": row.connection }));
    Ok(Output::Done)
}

/// An address of the owner's own for the hub, checked by a URL parser:
/// `https://` and a host (and a port), nothing after it. Plain `http://`
/// only for this machine (`localhost`, `127.x.x.x`, `[::1]`): anywhere else
/// the device's token would cross the network in the clear. Answered as
/// `<scheme>://<host>[:port]`, lower case.
pub(crate) fn hub_address(custom: &str) -> R<String> {
    clean_origin(
        custom,
        "the hub's address is an https address and nothing after it, such as https://hub.example.com",
        "a plain http address is for this machine alone: use https, so a device's token never crosses the network in the clear",
    )
}

/// A relay of the owner's own, checked as [`hub_address`] checks the hub's:
/// `https://` and a host (and a port), nothing after it (a relay's proof
/// binds its origin alone, so it has no path); plain `http://` only on this
/// machine. Answered as `<scheme>://<host>[:port]`, lower case.
pub(crate) fn relay_address(url: &str) -> R<String> {
    clean_origin(
        url,
        "a relay's address is an https address and nothing after it, such as https://relay.example.com",
        "a plain http relay is for this machine alone: use https",
    )
}

/// The relay's id for the hub: 32 characters of `a-z2-7`.
fn relay_hub_id(id: &str) -> R<()> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)) {
        return invalid("a relay hub id is 32 characters of a-z and 2-7");
    }
    Ok(())
}

/// The hub's Ed25519 public key: 43 characters of unpadded base64url.
fn relay_hub_key(key: &str) -> R<()> {
    if key.len() != 43 || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return invalid("a relay hub key is 43 characters of unpadded base64url");
    }
    Ok(())
}

fn clean_origin(custom: &str, say: &str, plain: &str) -> R<String> {
    let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' | '?' | '#');
    if custom.chars().any(odd) || !custom.is_ascii() {
        return invalid(format!("{say}: it holds a character an address cannot"));
    }
    let Ok(uri) = custom.parse::<http::Uri>() else {
        return invalid(say);
    };
    let scheme = uri.scheme_str().map(str::to_ascii_lowercase);
    let Some(authority) = uri.authority() else {
        return invalid(say);
    };
    if authority.as_str().contains('@') {
        return invalid(format!("{say}: with no name or password in it"));
    }
    let host = authority.host().to_ascii_lowercase();
    if host.is_empty() || host.starts_with('.') {
        return invalid(say);
    }
    if !matches!(uri.path(), "" | "/") {
        return invalid(format!("{say}: a host alone, with no path"));
    }
    let loopback = host == "localhost" || host == "[::1]" || host.strip_prefix("127.").is_some_and(|rest| rest.split('.').count() == 3 && rest.split('.').all(|p| p.parse::<u8>().is_ok()));
    match scheme.as_deref() {
        Some("https") => {}
        Some("http") if loopback => {}
        Some("http") => return invalid(plain),
        _ => return invalid(say),
    }
    let port = authority.port_u16().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!("{}://{host}{port}", scheme.unwrap_or_default()))
}

// ------------------------------------------------------------- tokens

/// Spent tokens are kept a day, so a screen can still say why one was
/// refused, then dropped.
fn prune(row: &mut Workspace, now: Millis) {
    // An Agent-Managed node's token is kept while the node it let in is:
    // it says which server the node is. Revoked with its node
    // (`pairing::revoke`), it goes a day after, as any. A reviewer link is
    // never dropped: one revoked or expired stays so, and its token said
    // again never makes it anew.
    // The token of the last move finished into this record is kept too: a
    // start shown it again (a `move.json` a stop left, or the token left in
    // the service's environment) finds the move done, however long after
    // (TEAR-W8-FU1 P2-1, `upkeep::hub_move_already_done`).
    let last_move = super::upkeep::newest_spent_move(row).map(|e| e.id.clone());
    let kept = |e: &Enrollment| e.review || (e.agent_managed.is_some() && !e.joined.is_empty() && !e.revoked) || last_move.as_ref() == Some(&e.id);
    row.enrollments.retain(|e| kept(e) || !e.spent(now) || now < e.expires_at + ENROLLMENT_KEPT_MS);
}

fn enrollment_output(e: &Enrollment) -> Output {
    Output::Enrollment {
        enrollment: e.id.clone(),
        what: e.kind,
        expires_at: e.expires_at,
        multi: e.multi,
        max_uses: e.max_uses,
        token: None,
        url: None,
        hub_key: None,
        snapshot_folder: None,
        via: e.via,
        install: None,
        join: None,
    }
}

fn make_enrollment(ctx: &mut Ctx, kind: EnrollKind, digest: &str, multi: bool, lasts: Millis, max_uses: Option<u32>, via: Option<Via>) -> R<Enrollment> {
    make_enrollment_for(ctx, kind, digest, multi, lasts, max_uses, via, None)
}

#[allow(clippy::too_many_arguments)]
fn make_enrollment_for(ctx: &mut Ctx, kind: EnrollKind, digest: &str, multi: bool, lasts: Millis, max_uses: Option<u32>, via: Option<Via>, agent_managed: Option<AgentManagedNode>) -> R<Enrollment> {
    a_digest(digest)?;
    let mut row = workspace(ctx)?;
    if row.enrollments.iter().any(|e| e.digest.eq_ignore_ascii_case(digest)) {
        return conflict("a token with this digest was made already");
    }
    let id: EnrollmentId = ctx.id();
    let by = match &ctx.actor {
        Actor::Member { member } => Some(member.clone()),
        _ => None,
    };
    let by_device = super::pairing::sent_from(ctx).filter(|_| kind == EnrollKind::Device);
    let e = Enrollment {
        id,
        kind,
        digest: digest.to_ascii_lowercase(),
        multi,
        made_at: ctx.now,
        expires_at: ctx.now + lasts,
        max_uses,
        uses: 0,
        revoked: false,
        joined: Vec::new(),
        via,
        by,
        by_device,
        agent_managed,
        review: false,
    };
    prune(&mut row, ctx.now);
    row.enrollments.push(e.clone());
    ctx.put(&mut row)?;
    ctx.emit_shown(
        EventKind::EnrollmentMade,
        ctx::row_ref(&row),
        json!({ "enrollment": e.id, "for": kind, "multi": multi, "expires_at": e.expires_at, "max_uses": max_uses, "agent_managed": e.agent_managed.as_ref().map(|m| json!({ "integration_id": m.integration_id, "label": m.label, "project": m.owner_project, "thread": m.owner_thread, "transport": m.transport })) }),
    );
    Ok(e)
}

pub(crate) fn node_join_token(ctx: &mut Ctx, a: &NodeJoinToken) -> R<Output> {
    ctx.owner("node.join_token", "lets a machine join")?;
    let lasts = match (a.multi, a.expires) {
        (false, None | Some(Expiry::Minutes15)) => JOIN_TOKEN_MS,
        (false, Some(_)) => return invalid("a token for one machine lasts 15 minutes; turn on `multi` for one that lasts longer"),
        (true, None | Some(Expiry::Hour1)) => Expiry::Hour1.ms(),
        (true, Some(Expiry::Hours24)) => Expiry::Hours24.ms(),
        (true, Some(Expiry::Minutes15)) => return invalid("a token for several machines lasts 1 hour or 24 hours"),
    };
    let max_uses = match (a.multi, a.max_uses) {
        (false, Some(_)) => return invalid("`max_uses` is for a token for several machines"),
        (_, Some(0)) => return invalid("`max_uses` is at least 1"),
        (_, max) => max,
    };
    let e = make_enrollment(ctx, EnrollKind::Node, &a.digest, a.multi, lasts, max_uses, None)?;
    Ok(enrollment_output(&e))
}

pub(crate) fn device_pair_link(ctx: &mut Ctx, a: &DevicePairLink) -> R<Output> {
    let member = ctx.member("device.pair_link")?;
    let mut row = workspace(ctx)?;
    let via = a.via.unwrap_or_else(|| row.connection.default_via());
    // The local network is plain http: the pairing answer (the device's own
    // token) would cross it in the clear. A device pairs another way, and
    // then uses the local network by itself, checked by the hub's key.
    if via == Via::Lan {
        return invalid("a pairing link never goes over the local network: it is plain http, so the device's token would cross the network in the clear. Pair over the tailnet, an https address, the relay or on the hub's machine; once paired, the device uses the local network by itself");
    }
    if row.connection.base(via).is_none() {
        if let (Via::Tailscale, None, Some(setup)) = (via, &row.connection.tailscale.found, &row.connection.tailscale.setup) {
            return invalid(format!("Tailscale does not serve the hub yet: run `{setup}` on the hub's machine"));
        }
        return invalid(match via {
            Via::Tailscale if row.connection.tailscale.found.is_none() => "Tailscale was not found on the hub's machine",
            Via::Tailscale => "Tailscale is off: turn it on to pair over the tailnet",
            Via::Custom => "no address of your own is set for the hub",
            Via::Local => "the hub has no local address yet",
            Via::Lan => "a pairing link never goes over the local network",
            Via::Relay if !row.connection.relay.on => "the pill.link relay is off: turn it on to pair through it",
            Via::Relay => "this hub has not said its relay key yet",
        });
    }
    // The link this one takes the place of (the screen that showed it asks
    // for the next) is revoked, unless it was used or a screen waits on it.
    // Another screen's link is left alone, so two screens never undo each
    // other's.
    let now = ctx.now;
    prune_requests(ctx, &mut row, now)?;
    if let Some(old) = &a.replaces {
        let held = row.pairing_requests.iter().any(|r| &r.enrollment == old && r.open(now));
        // A reviewer link is never one a screen shows and replaces: only
        // its hub, or an owner, ends it.
        let replaced = row.enrollments.iter_mut().find(|e| &e.id == old && e.kind == EnrollKind::Device && !e.review && e.by.as_ref() == Some(&member));
        if let Some(e) = replaced.filter(|e| e.usable(now).is_ok() && !held) {
            e.revoked = true;
            ctx.put(&mut row)?;
            ctx.emit_shown(EventKind::EnrollmentRevoked, ctx::row_ref(&row), json!({ "enrollment": old, "why": "a new link took its place" }));
        }
    }
    let e = make_enrollment(ctx, EnrollKind::Device, &a.digest, false, JOIN_TOKEN_MS, None, Some(via))?;
    Ok(enrollment_output(&e))
}

pub(crate) fn token_revoke(ctx: &mut Ctx, a: &OnEnrollment) -> R<Output> {
    let member = ctx.member("token.revoke")?;
    let mut row = workspace(ctx)?;
    let Some(at) = row.enrollments.iter().position(|e| e.id == a.enrollment) else {
        return invalid("no such token: it may have expired and been dropped");
    };
    // A token is its maker's to end, or an owner's. A reviewer link is the
    // review hub's, though it names the reviewer it pairs screens as (no
    // owner): the reviewers never end it for one another.
    let e = &row.enrollments[at];
    if !is_owner(ctx, &member)? {
        if e.review {
            return not_allowed("only an owner revokes a reviewer pairing link");
        }
        if e.by.as_ref() != Some(&member) {
            return not_allowed("only an owner, or the member who made it, revokes a token");
        }
    }
    let e = &mut row.enrollments[at];
    if e.revoked {
        return skipped("it is revoked already");
    }
    e.revoked = true;
    let id = e.id.clone();
    let joined = if e.review { e.joined.clone() } else { Vec::new() };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::EnrollmentRevoked, ctx::row_ref(&row), json!({ "enrollment": id }));
    revoke_joined(ctx, &joined)?;
    Ok(Output::Done)
}

/// What a redeemed token says of who made it, and of what joins by it.
struct Redeemed {
    by: Option<MemberId>,
    by_device: Option<DeviceId>,
    managed: Option<AgentManagedNode>,
}

/// Counts one use of the token whose digest was shown, if it lets one more
/// of `kind` in. Answers who made it, and what makes the node it lets in
/// Agent-Managed, when `agent_node.attach` made it.
fn redeem(ctx: &mut Ctx, kind: EnrollKind, digest: &str, joined: &str) -> R<Redeemed> {
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    let Some(e) = row.enrollments.iter_mut().find(|e| e.kind == kind && e.digest.eq_ignore_ascii_case(digest)) else {
        return invalid("this token is not one the hub made, or it was dropped");
    };
    if let Err(why) = e.usable(now) {
        return invalid(why);
    }
    e.uses += 1;
    e.joined.push(joined.to_owned());
    let redeemed = Redeemed { by: e.by.clone(), by_device: e.by_device.clone(), managed: e.agent_managed.clone() };
    ctx.put(&mut row)?;
    Ok(redeemed)
}

pub(crate) fn node_joined(ctx: &mut Ctx, a: &NodeJoined) -> R<Output> {
    named(&a.name, "a node's name")?;
    let id: NodeId = ctx.new_id(RowKind::Node, &a.id)?;
    let Redeemed { by, managed, .. } = redeem(ctx, EnrollKind::Node, &a.digest, id.as_str())?;
    // Its place comes when it first says what it is: a provider's sandbox
    // joins this way too, and is no machine of its own.
    // Its owner: the member who made the token it joined with.
    // One a token of `agent_node.attach` lets in is Agent-Managed, by what
    // the token says: named by its label, never given a place.
    let name = match &managed {
        Some(m) => joined_name(ctx, &m.label, &id)?,
        None => a.name.clone(),
    };
    let mut row = super::pairing::pair_node(ctx, id, &name, &a.public_key, a.os.trim(), false, by)?;
    if let Some(managed) = managed {
        row.agent_managed = Some(managed);
        ctx.put(&mut row)?;
    }
    ctx.emit(
        EventKind::NodeJoined,
        ctx::row_ref(&row),
        json!({ "name": row.name, "os": row.os, "agent_managed": row.agent_managed.as_ref().map(|m| json!({ "integration_id": m.integration_id, "project": m.owner_project, "thread": m.owner_thread, "transport": m.transport })) }),
    );
    Ok(super::created(&row))
}

// ------------------------------------------------------- Agent-Managed nodes

/// The most characters an Agent-Managed node's label, its purpose, its
/// server's id at its provider and its address may hold.
const LABEL_MOST: usize = 80;
const PURPOSE_MOST: usize = 500;
const EXTERNAL_ID_MOST: usize = 128;
const HOST_MOST: usize = 253;

/// Whether `c` is a character a person does not see: one of Unicode's
/// default-ignorable code points (zero-width ones, word joiners, fillers,
/// variation selectors, tag characters, a byte-order mark, ones that turn
/// the text's direction) or a line or paragraph separator. A label holding
/// one passes for another server's or machine's name, and tag characters
/// carry words an agent reads but a person does not see. The joiners
/// (U+200C, U+200D) and the emoji variation selector (U+FE0F) are left:
/// scripts and emoji are written with them ([`label_joiner`]).
fn unseen(c: char) -> bool {
    if label_joiner(c) {
        return false;
    }
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{2029}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// One line of at most `most` characters, none of them a control one nor
/// one a person does not see ([`unseen`]).
fn one_line(text: &str, most: usize, what: &str) -> R<String> {
    let text = text.trim();
    if text.chars().any(char::is_control) {
        return invalid(format!("{what} is one line, with no control character"));
    }
    if text.chars().any(unseen) {
        return invalid(format!("{what} holds a character no one sees (zero-width, or one that turns the text's direction): write it plainly"));
    }
    if text.chars().count() > most {
        return invalid(format!("{what} is at most {most} characters"));
    }
    Ok(text.to_owned())
}

/// A host name or address the hub may dial: letters, digits, `.`, `-`,
/// `_` and `:` (a bare IPv6 address, never in brackets), never one that
/// reads as an option. Which addresses it may reach is the hub's to say,
/// once it has resolved it (`agent_managed_nodes`): never its own loopback,
/// a link-local or a private one.
fn host_ok(host: &str) -> R<String> {
    let host = one_line(host, HOST_MOST, "`ssh.host`")?;
    if host.is_empty() || host.starts_with('-') || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':')) {
        return invalid("`ssh.host` is a host name or an address, such as `203.0.113.7` (an IPv6 one bare, with no brackets)");
    }
    Ok(host)
}

/// A server's host key as `known_hosts` takes it: its type, its key in
/// base64 and an optional comment, nothing before it (no `@cert-authority`
/// or `@revoked` marker, no host pattern). Answered as `<type> <key>`.
pub(crate) fn host_key_ok(text: &str) -> R<String> {
    const TYPES: &[&str] = &[
        "ssh-ed25519",
        "ssh-rsa",
        "ecdsa-sha2-nistp256",
        "ecdsa-sha2-nistp384",
        "ecdsa-sha2-nistp521",
        "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256@openssh.com",
    ];
    let said = "`ssh.host_key` is a server's host key, its type then its key: `ssh-ed25519 AAAA…`";
    let text = one_line(text, 4096, "`ssh.host_key`")?;
    let mut words = text.split_whitespace();
    let (Some(kind), Some(key)) = (words.next(), words.next()) else {
        return invalid(said);
    };
    let base64 = key.len() >= 16 && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if !TYPES.contains(&kind) || !base64 {
        return invalid(said);
    }
    Ok(format!("{kind} {key}"))
}

/// Whether `thread`'s work (every side of it) is given the integration's
/// profile ([`resolve_integration_access`]) where the integration is
/// connected and on: what a thread's attach needs before it runs unasked.
fn profile_given(ctx: &Ctx, thread: &Thread, integration_id: &str, profile: &IntegrationProfileRow) -> R<bool> {
    let key = || rusqlite::types::Value::Text(integration_id.to_owned());
    let connections = ctx.list::<IntegrationConnectionRow>("integration_id = ?", &[key()])?;
    if !connections.iter().any(|c| c.enabled) || !profile.auth_state.usable() {
        return Ok(false);
    }
    let profiles = ctx.list::<IntegrationProfileRow>("integration_id = ?", &[key()])?;
    let policies = ctx.list::<IntegrationAccessPolicy>("integration_id = ?", &[key()])?;
    let reaching = super::reach::reaching(ctx, thread)?;
    let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
    Ok(resolve_integration_access(&view, &IntegrationWork::place(&reaching), integration_id, Some(&profile.id), ctx.now).is_some())
}

/// The joiners (U+200C, U+200D) and the emoji variation selector
/// (U+FE0F): a label may keep them ([`unseen`]), a name clash sees through
/// them ([`same_name`]).
fn label_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}' | '\u{FE0F}')
}

/// Whether two names are the same to a person or a name lookup: case
/// and spaces aside, and the joiners and emoji variation selector a label
/// may keep ([`label_joiner`]) seen through, so `Build<U+200D> box` is
/// `Build box`. The names themselves keep them.
fn same_name(a: &str, b: &str) -> bool {
    fn seen(name: &str) -> String {
        name.chars().filter(|c| !label_joiner(*c)).collect()
    }
    let (a, b) = (seen(a), seen(b));
    a.split_whitespace().map(str::to_lowercase).eq(b.split_whitespace().map(str::to_lowercase))
}

/// Whether `name` is taken: by a machine or server paired now (`but`
/// aside) or a place.
fn name_taken(ctx: &Ctx, name: &str, but: Option<&NodeId>) -> R<Option<&'static str>> {
    if ctx.list::<Node>("1", &[])?.iter().any(|n| !n.revoked && Some(&n.id) != but && same_name(&n.name, name)) {
        return Ok(Some("a machine or server"));
    }
    if ctx.list::<Place>("1", &[])?.iter().any(|p| same_name(&p.name, name)) {
        return Ok(Some("a place"));
    }
    Ok(None)
}

/// Whether `label` is free for a new Agent-Managed server of `project`:
/// the name of no machine paired now, no place and no server of its own
/// project (case and spaces aside). The label becomes the node's name, so
/// one could otherwise pass for a machine or place a person or a name
/// lookup knows by that name. Another project's servers are not asked
/// after: a refusal would tell this one what they are called before any
/// ask. A clash with one, two attaches under the same label at once, or a
/// machine paired by it meanwhile, are told apart as the server joins
/// ([`joined_name`]).
fn label_free(ctx: &Ctx, label: &str, project: &ProjectId) -> R<()> {
    let taken = ctx.list::<Node>("1", &[])?.into_iter().find(|n| {
        let seen = match &n.agent_managed {
            None => true,
            Some(managed) => managed.owner_project.as_ref() == Some(project),
        };
        !n.revoked && seen && same_name(&n.name, label)
    });
    if let Some(node) = taken {
        let what = if node.agent_managed.is_some() { "a server of this project" } else { "a machine" };
        return conflict(format!("{what} is named `{label}` already: give this server a label of its own"));
    }
    if ctx.list::<Place>("1", &[])?.iter().any(|p| same_name(&p.name, label)) {
        return conflict(format!("a place is named `{label}` already: give this server a label of its own"));
    }
    Ok(())
}

/// The name an Agent-Managed server joins by: its label, or, when that is
/// taken by then, its label with the first free number after it
/// (`Staging web (2)`), so it never shares a machine's or place's name.
fn joined_name(ctx: &Ctx, label: &str, id: &NodeId) -> R<String> {
    if name_taken(ctx, label, Some(id))?.is_none() {
        return Ok(label.to_owned());
    }
    for n in 2..1000 {
        let name = format!("{label} ({n})");
        if name_taken(ctx, &name, Some(id))?.is_none() {
            return Ok(name);
        }
    }
    Ok(format!("{label} ({id})"))
}

/// What an attach is, checked as the record would make it: the thread it
/// is for (in a project, no contact's), the integration (connected, on) and
/// its profile, and what the server is said to be. Everything but the
/// digest and who may send it: the same whether the member is asked
/// (`setting::proposal_checked`, before the ask is raised) or it runs.
pub(crate) fn agent_node_checked(ctx: &Ctx, a: &AgentNodeAttach, for_thread: &ThreadId) -> R<(Thread, IntegrationProfileRow, AgentManagedNode)> {
    let thread: Thread = ctx.need(for_thread.as_str())?;
    if thread.contact_conversation() {
        return not_allowed("a contact's conversation attaches no server");
    }
    let Some(project) = thread.project.clone() else {
        return invalid("only a thread of a project attaches a server: an Agent-Managed node is its project's alone");
    };
    let integration_id = one_line(&a.integration_id, 128, "`integration_id`")?;
    if integration_id.is_empty() {
        return invalid("name the integration the server was made through (`integration_id`)");
    }
    let connections = ctx.list::<IntegrationConnectionRow>("integration_id = ?", &[rusqlite::types::Value::Text(integration_id.clone())])?;
    if connections.is_empty() {
        return invalid(format!("{integration_id} is not connected: connect it first"));
    }
    if !connections.iter().any(|c| c.enabled) {
        return invalid(format!("{integration_id} is turned off: turn it on first"));
    }
    let asked = a.profile.trim();
    let Some(profile) = ctx
        .list::<IntegrationProfileRow>("integration_id = ?", &[rusqlite::types::Value::Text(integration_id.clone())])?
        .into_iter()
        .find(|p| p.id.as_str() == asked || p.slug == asked)
    else {
        return invalid(format!("{integration_id} has no profile `{asked}`: name one of its profiles by its slug"));
    };
    let label = one_line(&a.label, LABEL_MOST, "`label`")?;
    named(&label, "the server's label")?;
    label_free(ctx, &label, &project)?;
    one_line(&a.purpose, PURPOSE_MOST, "`purpose`")?;
    let external_id = match a.external_id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => Some(one_line(id, EXTERNAL_ID_MOST, "`external_id`")?),
        None => None,
    };
    let host_display = match (a.transport, &a.ssh) {
        (AgentManagedTransport::SshTunnel, None) => return invalid("an `ssh_tunnel` attach names where the hub dials (`ssh.host`)"),
        (AgentManagedTransport::SshTunnel, Some(ssh)) => {
            let host = host_ok(&ssh.host)?;
            if ssh.port == Some(0) {
                return invalid("`ssh.port` is from 1 to 65535");
            }
            if let Some(user) = &ssh.user {
                let ok = !user.is_empty() && user.len() <= 32 && !user.starts_with('-') && user.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
                if !ok {
                    return invalid("`ssh.user` is a user name, such as `root`");
                }
            }
            if let Some(key) = ssh.host_key.as_deref().filter(|k| !k.trim().is_empty()) {
                host_key_ok(key)?;
            }
            Some(host)
        }
        (AgentManagedTransport::OutboundJoin, _) => match a.host_display.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
            Some(host) => Some(one_line(host, HOST_MOST, "`host_display`")?),
            None => None,
        },
    };
    let integration_name = match one_line(&a.integration_name, 128, "the integration's name")? {
        name if name.is_empty() => integration_id.clone(),
        name => name,
    };
    let managed = AgentManagedNode {
        integration_id,
        integration_name,
        profile_id: profile.id.clone(),
        external_id,
        label,
        owner_project: Some(project),
        owner_thread: Some(for_thread.clone()),
        transport: a.transport,
        persistent: a.persistent,
        host_display,
        created_at: ctx.now,
    };
    Ok((thread, profile, managed))
}

/// `agent_node.attach`: a join token the hub minted (its digest), for a
/// node that joins as an Agent-Managed node of the asking thread's project.
/// A thread's own call is taken only where the integration profile lets its
/// servers attach unasked and its work is given that profile
/// ([`agent_node_unasked`]); `setting::by_thread` asks the member
/// otherwise, and his yes sends it again as his, naming the thread.
pub(crate) fn agent_node_attach(ctx: &mut Ctx, a: &AgentNodeAttach) -> R<Output> {
    let for_thread = match (&ctx.actor, &a.thread) {
        (Actor::Thread { thread }, named) => {
            if named.as_ref().is_some_and(|named| named != thread) {
                return not_allowed("a thread attaches a server for itself alone");
            }
            thread.clone()
        }
        (Actor::Member { .. }, Some(thread)) => thread.clone(),
        (Actor::Member { .. }, None) => return invalid("name the thread it is attached for (`thread`): an Agent-Managed node is that thread's project's"),
        _ => return not_allowed("a member or a thread attaches a server"),
    };
    let (thread, profile, managed) = agent_node_checked(ctx, a, &for_thread)?;
    // The gate: a thread's own call only where the profile says so and its
    // work is given that profile.
    if matches!(ctx.actor, Actor::Thread { .. }) && !(profile.allow_agent_managed_nodes && profile_given(ctx, &thread, &managed.integration_id, &profile)?) {
        return not_allowed(format!("the profile {} does not let this thread's servers attach unasked: the member is asked first", profile.name));
    }
    let e = make_enrollment_for(ctx, EnrollKind::Node, &a.digest, false, JOIN_TOKEN_MS, None, None, Some(managed))?;
    Ok(enrollment_output(&e))
}

/// Whether a thread's `agent_node.attach` runs unasked: its integration
/// profile lets its servers attach so (`allow_agent_managed_nodes`), and
/// the thread's work (every side of it) is given that profile with the
/// integration on. Anything else is asked of the member.
pub(crate) fn agent_node_unasked(ctx: &Ctx, a: &AgentNodeAttach) -> R<bool> {
    let Some(thread) = a.thread.as_ref().map(|t| ctx.get::<Thread>(t.as_str())).transpose()?.flatten() else {
        return Ok(false);
    };
    let asked = a.profile.trim();
    let integration_id = a.integration_id.trim();
    let Some(profile) = ctx
        .list::<IntegrationProfileRow>("integration_id = ?", &[rusqlite::types::Value::Text(integration_id.to_owned())])?
        .into_iter()
        .find(|p| p.id.as_str() == asked || p.slug == asked)
    else {
        return Ok(false);
    };
    Ok(profile.allow_agent_managed_nodes && !thread.contact_conversation() && profile_given(ctx, &thread, integration_id, &profile)?)
}

/// `agent_node.detach` (a thread of its project, a member or the hub) and
/// `node.detach_agent_managed` (the member's): an Agent-Managed node
/// revoked. The hub closes its tunnel. Answered with what is left to do:
/// its server is the integration's to delete.
pub(crate) fn agent_node_detach(ctx: &mut Ctx, a: &AgentNodeDetach) -> R<Output> {
    let row: Node = ctx.need(a.node.as_str())?;
    // To a thread, one that is not its project's is no node at all.
    let unseen = || ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::Node, a.node.as_str()) });
    match ctx.actor.clone() {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread } => {
            let caller: Thread = ctx.need(thread.as_str())?;
            let reaching = super::reach::reaching(ctx, &caller)?;
            let mine = row.agent_managed.as_ref().is_some_and(|m| m.admits(Some(&reaching), &row.name).is_ok());
            if !mine || caller.contact_conversation() {
                return unseen();
            }
        }
        _ => return not_allowed("a member, the hub or a thread of its project detaches an Agent-Managed node"),
    }
    let Some(managed) = row.agent_managed.clone() else {
        return invalid(format!("{} is not an Agent-Managed node: revoke it in Places instead", row.name));
    };
    if row.revoked {
        return skipped("it is detached already");
    }
    let (id, name) = (row.id.clone(), row.name.clone());
    // `node.revoked` tells the hub to end its line and the turns it ran,
    // and to close its tunnel.
    super::pairing::revoke(ctx, row)?;
    let server = match &managed.external_id {
        Some(external) => format!("{name} (server {external} at {})", managed.integration_name),
        None => format!("{name} at {}", managed.integration_name),
    };
    let reminder = format!("{name} is detached and revoked in Pill. Its server, {server}, is still running and may still be billed: delete it with the {} integration's CLI if it is no longer needed.", managed.integration_name);
    Ok(Output::AgentNodeDetached { node: id, reminder })
}

pub(crate) fn device_joined(ctx: &mut Ctx, a: &DeviceJoined) -> R<Output> {
    named(&a.name, "a device's name")?;
    // A reviewer link pairs only through a review hub's pairing request
    // (`hub.pairing_requested` with `review`), never this way.
    if workspace(ctx)?.enrollments.iter().any(|e| e.kind == EnrollKind::Device && e.review && e.digest.eq_ignore_ascii_case(&a.digest)) {
        return invalid(REVIEW_ONLY);
    }
    let id: DeviceId = ctx.new_id(RowKind::Device, &a.id)?;
    let Redeemed { by, by_device, .. } = redeem(ctx, EnrollKind::Device, &a.digest, id.as_str())?;
    let Some(member) = by else {
        return invalid("this pairing link has no member to pair the device to");
    };
    let about = super::pairing::About { os: &a.os, client: &a.client };
    let row = super::pairing::pair_device(ctx, id, &a.name, &a.public_key, member, about, None, by_device)?;
    ctx.emit(EventKind::DeviceJoined, ctx::row_ref(&row), json!({ "name": row.name }));
    super::pairing::tell_of_device(ctx, &row)?;
    Ok(super::created(&row))
}

// ------------------------------------------------------------- pairing approvals

/// Answered and ended requests are kept a few minutes, so the screen that
/// waited can still be told, then dropped. One approved whose device has not
/// connected is kept longer, for the hub to find ([`unclaimed`]).
fn prune_requests(ctx: &Ctx, row: &mut Workspace, now: Millis) -> R<()> {
    let mut kept = Vec::with_capacity(row.pairing_requests.len());
    for r in std::mem::take(&mut row.pairing_requests) {
        let decided = r.expires_at.max(r.decided_at.unwrap_or(0));
        if now < decided + PAIRING_KEPT_MS || (now < decided + PAIRING_UNCLAIMED_KEPT_MS && unclaimed(ctx, &row.enrollments, &r)?.is_some()) {
            kept.push(r);
        }
    }
    row.pairing_requests = kept;
    Ok(())
}

/// The device an approved request made, while it has its access and has
/// never connected: only one the record would know of if it had
/// ([`PairingRequest::claimable`]).
fn unclaimed(ctx: &Ctx, enrollments: &[Enrollment], request: &PairingRequest) -> R<Option<Device>> {
    let Some(device) = request.claimable(enrollments) else { return Ok(None) };
    Ok(ctx.get::<Device>(device.as_str())?.filter(|device| !device.revoked && device.last_seen.is_none()))
}

/// At most this many screens wait for an approval at once.
const PAIRING_WAITING_MOST: usize = 20;

/// A screen showed a pairing link: the hub checked its digest and made the
/// device's token. The link is held for it until a member answers, or the
/// request ends.
pub(crate) fn pairing_requested(ctx: &mut Ctx, a: &PairingRequested) -> R<Output> {
    named(&a.name, "a device's name")?;
    a_digest(&a.digest)?;
    a_digest(&a.public_key)?;
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    prune(&mut row, now);
    prune_requests(ctx, &mut row, now)?;
    if row.pairing_requests.iter().any(|r| r.id == a.request) {
        return conflict("this pairing request was made already");
    }
    let Some(e) = row.enrollments.iter().find(|e| e.kind == EnrollKind::Device && e.digest.eq_ignore_ascii_case(&a.digest)) else {
        return invalid("this token is not one the hub made, or it was dropped");
    };
    if let Err(why) = e.usable(now) {
        return invalid(why);
    }
    if e.by.is_none() {
        return invalid("this pairing link has no member to pair the device to");
    }
    // A reviewer link: let in at once, but only by a hub in review mode.
    // Every other hub refuses it, whatever the record holds.
    if e.review {
        if !a.review {
            return invalid(REVIEW_ONLY);
        }
        let e = e.id.clone();
        return review_approved(ctx, row, e, a);
    }
    if row.pairing_requests.iter().any(|r| r.enrollment == e.id && r.open(now)) {
        return invalid("this pairing link was used already: a screen waits on it");
    }
    if row.pairing_requests.iter().filter(|r| r.open(now)).count() >= PAIRING_WAITING_MOST {
        return conflict("too many screens wait for an approval: answer them first");
    }
    let short = |t: &str| t.trim().chars().take(80).collect::<String>();
    let request = PairingRequest {
        id: a.request.clone(),
        enrollment: e.id.clone(),
        name: short(&a.name),
        os: short(&a.os),
        client: short(&a.client),
        public_key: a.public_key.to_ascii_lowercase(),
        asked_at: now,
        expires_at: now + PAIRING_WAIT_MS,
        state: PairingState::Waiting,
        decided_by: None,
        decided_at: None,
        device: None,
        claim_tracked: false,
    };
    let detail = json!({ "request": request.id, "enrollment": request.enrollment, "name": request.name, "os": request.os, "client": request.client, "expires_at": request.expires_at });
    row.pairing_requests.push(request);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::PairingRequested, ctx::row_ref(&row), detail);
    Ok(Output::Done)
}

fn request_at(row: &Workspace, id: &PairingId) -> R<usize> {
    match row.pairing_requests.iter().position(|r| &r.id == id) {
        Some(at) => Ok(at),
        None => invalid("no such pairing request: it may have ended and been dropped"),
    }
}

/// The member who made the link lets the waiting screen in: it is paired
/// as that member's device, and the link is spent.
pub(crate) fn approve_pairing(ctx: &mut Ctx, a: &OnPairing) -> R<Output> {
    let member = ctx.member("device.approve_pairing")?;
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    let at = request_at(&row, &a.request)?;
    let request = row.pairing_requests[at].clone();
    match request.state {
        PairingState::Waiting => {}
        PairingState::Approved => return skipped("it is approved already"),
        PairingState::Denied => return invalid("this screen was denied: it can scan a new link"),
        PairingState::Ended => return invalid("this request has ended: the screen can scan a new link"),
    }
    if now >= request.expires_at {
        return invalid("this request has expired: the screen can scan a new link");
    }
    let Some(e) = row.enrollments.iter().find(|e| e.id == request.enrollment) else {
        return invalid("its pairing link was dropped");
    };
    // The link was good when the screen showed it: it is held for it, so
    // only a revoke or a use stops it now, not its fifteen minutes.
    if e.revoked {
        return invalid("its pairing link was revoked");
    }
    if e.uses > 0 {
        return invalid("its pairing link was used already");
    }
    match &e.by {
        Some(by) if by == &member => {}
        Some(_) => return not_allowed("only the member who made the pairing link lets the screen in"),
        None => return invalid("this pairing link has no member to pair the device to"),
    }
    // The device that lets it in is the one the yes came from, or else the
    // one that made the link.
    let by_device = super::pairing::sent_from(ctx).or_else(|| e.by_device.clone());
    let id: DeviceId = ctx.new_id(RowKind::Device, &None)?;
    if let Some(e) = row.enrollments.iter_mut().find(|e| e.id == request.enrollment) {
        e.uses += 1;
        e.joined.push(id.to_string());
    }
    let held = &mut row.pairing_requests[at];
    held.state = PairingState::Approved;
    held.decided_by = Some(member.clone());
    held.decided_at = Some(now);
    held.device = Some(id.clone());
    held.claim_tracked = true;
    ctx.put(&mut row)?;
    let about = super::pairing::About { os: &request.os, client: &request.client };
    let device = super::pairing::pair_device(ctx, id, &request.name, &request.public_key, member.clone(), about, None, by_device)?;
    ctx.emit_shown(EventKind::DeviceJoined, ctx::row_ref(&device), json!({ "name": device.name, "request": request.id }));
    ctx.emit_shown(EventKind::PairingApproved, ctx::row_ref(&row), json!({ "request": request.id, "device": device.id, "by": member }));
    super::pairing::tell_of_device(ctx, &device)?;
    Ok(super::created(&device))
}

/// The waiting request is closed as `state`, and its link revoked.
fn close_request(ctx: &mut Ctx, id: &PairingId, state: PairingState, by: Option<MemberId>) -> R<Option<(Workspace, PairingRequest)>> {
    let mut row = workspace(ctx)?;
    let at = request_at(&row, id)?;
    if row.pairing_requests[at].state != PairingState::Waiting {
        return Ok(None);
    }
    let now = ctx.now;
    let request = &mut row.pairing_requests[at];
    request.state = state;
    request.decided_by = by;
    request.decided_at = Some(now);
    let request = request.clone();
    // A reviewer link lets in many screens: one turned away, or gone, never
    // ends it for the rest.
    if let Some(e) = row.enrollments.iter_mut().find(|e| e.id == request.enrollment && !e.review) {
        e.revoked = true;
    }
    ctx.put(&mut row)?;
    Ok(Some((row, request)))
}

/// Any member turns the waiting screen away: it is not paired, and the
/// link is revoked.
pub(crate) fn deny_pairing(ctx: &mut Ctx, a: &OnPairing) -> R<Output> {
    let member = ctx.member("device.deny_pairing")?;
    let row = workspace(ctx)?;
    match row.pairing_requests.get(request_at(&row, &a.request)?).map(|r| r.state) {
        Some(PairingState::Approved) => return invalid("this screen was let in already: revoke its device instead"),
        Some(PairingState::Denied) => return skipped("it is denied already"),
        Some(PairingState::Ended) => return skipped("it has ended"),
        _ => {}
    }
    let Some((row, request)) = close_request(ctx, &a.request, PairingState::Denied, Some(member.clone()))? else {
        return skipped("it was answered already");
    };
    ctx.emit_shown(EventKind::PairingDenied, ctx::row_ref(&row), json!({ "request": request.id, "enrollment": request.enrollment, "by": member }));
    Ok(Output::Done)
}

/// Nobody answered in time, or the screen went away. One approved just before
/// the screen went (`gone`) has its device revoked: nobody holds its token.
pub(crate) fn pairing_ended(ctx: &mut Ctx, a: &PairingEnded) -> R<Output> {
    let Some((row, request)) = close_request(ctx, &a.request, PairingState::Ended, None)? else {
        if a.gone {
            return never_claimed(ctx, a);
        }
        return skipped("it was answered already");
    };
    ctx.emit(EventKind::PairingEnded, ctx::row_ref(&row), json!({ "request": request.id, "enrollment": request.enrollment, "why": a.why }));
    Ok(Output::Done)
}

/// The device of an approved request whose screen never took its token is
/// revoked. Never one that connected, nor the last that stands for the
/// workspace: with that one gone, the hub's local key alone would pair the
/// next (`pairing::revokes_last_device`), which only the member may bring on.
fn never_claimed(ctx: &mut Ctx, a: &PairingEnded) -> R<Output> {
    let row = workspace(ctx)?;
    let request = &row.pairing_requests[request_at(&row, &a.request)?];
    let Some(mut device) = unclaimed(ctx, &row.enrollments, request)? else {
        return skipped("it was answered already");
    };
    let revoke = Command::DeviceRevoke(OnDevice { device: device.id.clone() });
    if super::pairing::revokes_last_device(ctx, std::iter::once(&revoke), device.member.as_ref())? {
        return skipped("its device is the last one paired");
    }
    device.revoked = true;
    ctx.put(&mut device)?;
    ctx.emit(EventKind::DeviceRevoked, ctx::row_ref(&device), json!({ "why": a.why, "request": a.request }));
    super::pairing::new_device_signed_out(ctx, &device)?;
    Ok(Output::Done)
}

// ------------------------------------------------------------- reviewer links

/// Why a hub not in review mode refuses a reviewer link.
const REVIEW_ONLY: &str = "this pairing link works only on a review hub";

/// The devices a reviewer link paired, revoked with it: a link that ends
/// leaves no screen it let in. Each is said `device.revoked`, so the hub
/// cuts its open lines.
fn revoke_joined(ctx: &mut Ctx, joined: &[String]) -> R<()> {
    for id in joined {
        let Some(mut device) = ctx.get::<Device>(id)? else { continue };
        if device.revoked {
            continue;
        }
        device.revoked = true;
        ctx.put(&mut device)?;
        ctx.emit(EventKind::DeviceRevoked, ctx::row_ref(&device), json!({ "why": "its reviewer link was revoked" }));
    }
    Ok(())
}

pub(super) fn is_owner(ctx: &Ctx, member: &MemberId) -> R<bool> {
    Ok(ctx.get::<Member>(member.as_str())?.is_some_and(|m| m.role == MemberRole::Owner && !m.revoked))
}

/// A reviewer link's screen, let in at once as the link's member by a hub
/// in review mode: the request is recorded approved, the link counts one
/// use, and the device is paired.
fn review_approved(ctx: &mut Ctx, mut row: Workspace, enrollment: EnrollmentId, a: &PairingRequested) -> R<Output> {
    let now = ctx.now;
    let Some(at) = row.enrollments.iter().position(|e| e.id == enrollment) else {
        return invalid("this token is not one the hub made, or it was dropped");
    };
    let Some(member) = row.enrollments[at].by.clone() else {
        return invalid("this pairing link has no member to pair the device to");
    };
    // Its member is the review hub's reviewer, never an owner, and still in.
    match ctx.get::<Member>(member.as_str())? {
        Some(m) if !m.revoked && m.role != MemberRole::Owner => {}
        _ => return invalid("this reviewer link's member is no longer let in"),
    }
    let id: DeviceId = ctx.new_id(RowKind::Device, &None)?;
    let e = &mut row.enrollments[at];
    e.uses += 1;
    e.joined.push(id.to_string());
    let short = |t: &str| t.trim().chars().take(80).collect::<String>();
    let request = PairingRequest {
        id: a.request.clone(),
        enrollment: enrollment.clone(),
        name: short(&a.name),
        os: short(&a.os),
        client: short(&a.client),
        public_key: a.public_key.to_ascii_lowercase(),
        asked_at: now,
        expires_at: now + PAIRING_WAIT_MS,
        state: PairingState::Approved,
        decided_by: Some(member.clone()),
        decided_at: Some(now),
        device: Some(id.clone()),
        claim_tracked: false,
    };
    row.pairing_requests.push(request.clone());
    ctx.put(&mut row)?;
    let about = super::pairing::About { os: &request.os, client: &request.client };
    let device = super::pairing::pair_device(ctx, id, &request.name, &request.public_key, member.clone(), about, None, None)?;
    ctx.emit(EventKind::PairingRequested, ctx::row_ref(&row), json!({ "request": request.id, "enrollment": enrollment, "name": request.name, "os": request.os, "client": request.client, "expires_at": request.expires_at, "review": true }));
    ctx.emit(EventKind::DeviceJoined, ctx::row_ref(&device), json!({ "name": device.name, "request": request.id, "review": true }));
    ctx.emit(EventKind::PairingApproved, ctx::row_ref(&row), json!({ "request": request.id, "device": device.id, "by": member, "review": true }));
    Ok(Output::Done)
}

/// The reviewer member: the one of that name who is no owner, made if
/// there is none. A name only an owner has is refused.
fn reviewer(ctx: &mut Ctx, name: &str) -> R<MemberId> {
    let members = ctx.list::<Member>("revoked = 0", &[])?;
    if let Some(m) = members.iter().find(|m| !m.revoked && m.role == MemberRole::Member && m.name == name) {
        return Ok(m.id.clone());
    }
    if members.iter().any(|m| !m.revoked && m.name == name) {
        return invalid("a reviewer link pairs screens as a member who is no owner: name another");
    }
    let mut member = Member {
        id: ctx.id(),
        name: name.to_owned(),
        role: MemberRole::Member,
        revoked: false,
        whats_new_seen: None,
        ui_prefs: None,
        notification_prefs: None,
        in_app_read_at: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut member)?;
    ctx.emit(EventKind::MemberPaired, ctx::row_ref(&member), json!({ "review": true }));
    Ok(member.id)
}

/// A review hub's reviewer link, said at its start: made, or kept as it
/// is when it was made before with the same token; any other reviewer link
/// is revoked. With no digest, every reviewer link is revoked.
pub(crate) fn review_pairing(ctx: &mut Ctx, a: &ReviewPairing) -> R<Output> {
    let name = a.member.trim();
    let name = if name.is_empty() { REVIEW_MEMBER_NAME } else { name };
    if let Some(digest) = &a.digest {
        a_digest(digest)?;
        named(name, "the reviewer's name")?;
        if !(1..=REVIEW_LINK_MOST_DAYS).contains(&a.days) {
            return invalid(format!("a reviewer link lasts 1 to {REVIEW_LINK_MOST_DAYS} days"));
        }
        if !(1..=REVIEW_LINK_MOST_USES).contains(&a.max_uses) {
            return invalid(format!("a reviewer link lets in 1 to {REVIEW_LINK_MOST_USES} screens"));
        }
    }
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    prune(&mut row, now);
    let keep = a.digest.as_deref().map(str::to_ascii_lowercase);
    let mut revoked = Vec::new();
    let mut joined = Vec::new();
    for e in row.enrollments.iter_mut().filter(|e| e.review && !e.revoked && Some(&e.digest) != keep.as_ref()) {
        e.revoked = true;
        revoked.push(e.id.clone());
        joined.extend(e.joined.iter().cloned());
    }
    let Some(digest) = keep else {
        if revoked.is_empty() {
            return skipped("there is no reviewer link");
        }
        ctx.put(&mut row)?;
        for id in revoked {
            ctx.emit(EventKind::EnrollmentRevoked, ctx::row_ref(&row), json!({ "enrollment": id, "why": "the hub is not in review mode" }));
        }
        revoke_joined(ctx, &joined)?;
        return Ok(Output::Done);
    };
    // The same token said again (each start): kept as it is, its days
    // counted from when it was made. One revoked stays revoked: a new
    // token takes its place.
    if let Some(e) = row.enrollments.iter().find(|e| e.digest.eq_ignore_ascii_case(&digest)) {
        if !e.review || e.kind != EnrollKind::Device {
            return conflict("a token with this digest was made already");
        }
        let output = enrollment_output(e);
        if !revoked.is_empty() {
            ctx.put(&mut row)?;
            for id in revoked {
                ctx.emit(EventKind::EnrollmentRevoked, ctx::row_ref(&row), json!({ "enrollment": id, "why": "another reviewer link took its place" }));
            }
            revoke_joined(ctx, &joined)?;
        }
        return Ok(output);
    }
    let member = reviewer(ctx, name)?;
    let e = Enrollment {
        id: ctx.id(),
        kind: EnrollKind::Device,
        digest,
        multi: true,
        made_at: now,
        expires_at: now + Millis::from(a.days) * DAY_MS,
        max_uses: Some(a.max_uses),
        uses: 0,
        revoked: false,
        joined: Vec::new(),
        via: None,
        by: Some(member),
        by_device: None,
        agent_managed: None,
        review: true,
    };
    row.enrollments.push(e.clone());
    ctx.put(&mut row)?;
    for id in revoked {
        ctx.emit(EventKind::EnrollmentRevoked, ctx::row_ref(&row), json!({ "enrollment": id, "why": "another reviewer link took its place" }));
    }
    revoke_joined(ctx, &joined)?;
    ctx.emit(EventKind::EnrollmentMade, ctx::row_ref(&row), json!({ "enrollment": e.id, "for": e.kind, "multi": true, "expires_at": e.expires_at, "max_uses": e.max_uses, "review": true }));
    Ok(enrollment_output(&e))
}

pub(crate) fn node_reported(ctx: &mut Ctx, a: &NodeReported) -> R<Output> {
    let mut row: Node = ctx.need(a.node.as_str())?;
    let os = a.os.trim();
    // A node a sandbox provider started says so: only a provider the
    // workspace has is taken.
    let sandbox = match &a.sandbox {
        // An Agent-Managed server is never taken for a provider's sandbox,
        // whatever it says: it would join that provider's pool.
        Some(provider) if row.agent_managed.is_none() && workspace(ctx)?.sandbox_providers.iter().any(|p| &p.id == provider) => Some(provider.clone()),
        _ => row.sandbox.clone(),
    };
    let capacity = a.capacity.filter(|c| c.total_ram_mb > 0 && c.total_cpus > 0).or(row.capacity);
    // Its VM's caps left at their defaults are fitted to the machine it
    // said it is (a 4-CPU machine runs one VM of 2 CPUs, not two; one with
    // under 6 GB gives it 1 GB); caps the member set are kept as set, and
    // `node.capacity` warns of them.
    let vm = match &capacity {
        Some(host) => {
            let (max_vms, memory, cpus) = (pill_proto::vm::VM_MAX_VMS, pill_proto::vm::VM_MEMORY_MB, pill_proto::vm::VM_CPUS);
            row.vm.fitted_to(host, row.vm.max_vms != max_vms, row.vm.memory_mb != memory, row.vm.cpus != cpus)
        }
        None => row.vm,
    };
    // Where its threads' own folders are, as it says now: one it no longer
    // says, or one not taken, is none.
    let threads_dir = a.threads_dir.as_deref().and_then(pill_proto::threads_dir_ok);
    // Its home folder, the same way.
    let home = a.home.as_deref().and_then(pill_proto::home_ok);
    // A machine that joined by a token is given its place once it has said
    // it is no provider's sandbox, unless it is the hub's own machine.
    let local = workspace(ctx)?.local_node;
    let place_now = !row.placed && !row.revoked && sandbox.is_none() && row.agent_managed.is_none() && local.as_ref() != Some(&row.id);
    if (os.is_empty() || row.os == os) && sandbox == row.sandbox && capacity == row.capacity && vm == row.vm && threads_dir == row.threads_dir && home == row.home && !place_now {
        return skipped("it is that already");
    }
    row.threads_dir = threads_dir;
    row.home = home;
    let fitted = vm != row.vm;
    row.vm = vm;
    if !os.is_empty() {
        row.os = os.to_owned();
    }
    let became_sandbox = row.sandbox.is_none() && sandbox.is_some();
    row.sandbox = sandbox;
    // What its place ran at once for the machine it said it was before.
    let refit = (capacity != row.capacity).then(|| super::pairing::node_place_at_once(&row));
    row.capacity = capacity;
    if place_now {
        row.placed = true;
    }
    ctx.put(&mut row)?;
    if place_now {
        super::pairing::place_for_node(ctx, &row)?;
    }
    // Another number of CPUs: its place runs one thread for each.
    if let Some(was) = refit {
        super::pairing::fit_node_place(ctx, &row, was)?;
    }
    // A provider's sandbox is no machine of its own: no place of its own.
    // One still in use is switched off and let go of the sandbox. No device
    // runs on it either: one linked before it said so stands alone again.
    if became_sandbox {
        super::pairing::each_linked_device(ctx, &row.id, |device| device.node = None)?;
        let standing = super::pairing::drop_node_place(ctx, &row.id, None)?;
        super::pairing::switch_off_places(ctx, standing, true)?;
    }
    // Caps fitted to its machine reach the node in its settings: the hub
    // sends them again on this.
    if fitted {
        ctx.emit(
            EventKind::NodeVmSet,
            ctx::row_ref(&row),
            json!({ "enabled": vm.enabled, "idle_sleep_ms": vm.idle_sleep_ms, "memory_mb": vm.memory_mb, "max_vms": vm.max_vms, "cpus": vm.cpus, "stopping": [], "fitted": true }),
        );
    }
    Ok(Output::Done)
}

// ------------------------------------------------------------- sandboxes

/// A provider's name as it may be kept: not empty, and plain text on one
/// line (`check_sandbox_provider_name`), since it is said in job and
/// status lines.
pub(crate) fn provider_named(name: &str) -> R<()> {
    named(name, "the provider's name")?;
    pill_proto::places::check_sandbox_provider_name(name.trim()).or_else(invalid)
}

/// What a thread is told where a provider it may rename cannot have the name
/// asked because one its work does not reach has it: never that one is there.
/// The member is told whose it is.
pub(crate) const NAME_UNTOLD: &str = "it was not done: the provider cannot be given this name, and this thread is not told why. The member is told why in Settings";

/// Whether none of `providers` but `provider` itself has `name`, case aside.
fn provider_name_free<'a>(providers: impl IntoIterator<Item = &'a SandboxProvider>, provider: &SandboxProviderId, name: &str) -> R<()> {
    if providers.into_iter().any(|p| &p.id != provider && p.name.eq_ignore_ascii_case(name)) {
        return no(provider_name_taken(name));
    }
    Ok(())
}

/// The refusal of a provider's new `name` that another has.
fn provider_name_taken(name: &str) -> Rejected {
    Rejected::conflict(format!("a provider is named {name} already"))
}

/// A provider's new name a thread proposes, checked as the member's yes would
/// check it, before he is asked (`setting::proposal_checked`): a provider's
/// name, and no other's. Another's only of the providers the thread's work
/// reaches (`mine`): a name taken by one it does not is asked about, so no
/// refusal tells it that provider is there.
pub(crate) fn provider_rename_checked(ctx: &Ctx, mine: &Reaching, a: &SandboxProviderUpdate) -> R<()> {
    let Some(name) = a.name.as_deref().map(str::trim) else { return Ok(()) };
    provider_named(name)?;
    let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    provider_name_free(providers.iter().filter(|p| pill_proto::targets::provider_covers(Some(mine), p)), &a.provider, name)
}

pub(crate) fn sandbox_provider_add(ctx: &mut Ctx, a: &SandboxProviderAdd) -> R<Output> {
    ctx.owner("sandbox_provider.add", "adds a sandbox provider")?;
    let plugin = a.plugin.trim();
    named(plugin, "the provider's plugin")?;
    let (name, fields) = match a.kind {
        SandboxKind::Integrated => {
            let Some((_, name, fields)) = integrated_providers().into_iter().find(|(id, _, _)| *id == plugin) else {
                let known: Vec<&str> = integrated_providers().iter().map(|(id, _, _)| *id).collect();
                return invalid(format!("`{plugin}` is not an integrated provider; these are: {}", known.join(", ")));
            };
            (a.name.clone().unwrap_or_else(|| name.to_owned()), fields)
        }
        SandboxKind::Custom => {
            let Some(fields) = a.fields else {
                return invalid("a custom provider is checked by the hub first: send this command through the hub");
            };
            let Some(name) = a.name.clone() else {
                return invalid("name the provider");
            };
            (name, fields)
        }
    };
    provider_named(&name)?;
    let mut row = workspace(ctx)?;
    if row.sandbox_providers.iter().any(|p| p.plugin == plugin) {
        return conflict(format!("`{plugin}` is added already"));
    }
    if row.sandbox_providers.iter().any(|p| p.name.eq_ignore_ascii_case(name.trim())) {
        return conflict(format!("a provider is named {} already", name.trim()));
    }
    let id: SandboxProviderId = ctx.id();
    let provider = SandboxProvider {
        reach: Default::default(),
        id: id.clone(),
        name: name.trim().to_owned(),
        kind: a.kind,
        plugin: plugin.to_owned(),
        credential: a.credential.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned),
        fields,
        count: None,
        checked_at: None,
        added_at: ctx.now,
        use_for_heavy_jobs: a.use_for_heavy_jobs,
        package: None,
        // An integrated provider's page is its own; a plugin's, what it
        // said, where it is an https:// page.
        setup_url: match a.kind {
            SandboxKind::Integrated => pill_proto::places::integrated_setup_url(plugin).map(str::to_owned),
            SandboxKind::Custom => a.setup_url.as_deref().map(str::trim).filter(|u| pill_proto::places::check_setup_url(u).is_ok()).map(str::to_owned),
        },
        // A plan is a custom plugin's own word; an integrated provider's is
        // never taken from a client.
        tier: match a.kind {
            SandboxKind::Integrated => None,
            SandboxKind::Custom => a.tier.clone(),
        },
        // What a custom plugin said its sandboxes can do. An integrated
        // provider's start empty and `hub.sandbox_described` fills them
        // from its `describe`; what its sandboxes can do is still
        // pill.dev's own (`effective_capabilities`).
        capabilities: match a.kind {
            SandboxKind::Integrated => Default::default(),
            SandboxKind::Custom => a.capabilities.clone().unwrap_or_default(),
        },
        // Its sizes as its plugin says them (`hub.sandbox_described`); an
        // integrated provider's own table until then.
        resources: Default::default(),
        sizing: Default::default(),
        default_image: None,
    };
    row.sandbox_providers.push(provider);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::SandboxProviderAdded, ctx::row_ref(&row), json!({ "provider": id, "name": name.trim(), "kind": a.kind }));
    Ok(Output::Done)
}

/// The refusal of a change to a sandbox provider that is not there.
const NO_SUCH_PROVIDER: &str = "no such sandbox provider";

/// Changes a provider in place: its name, its kept secret and whether
/// heavy jobs go to it. Its id stays, so every target that names it still
/// does.
pub(crate) fn sandbox_provider_update(ctx: &mut Ctx, a: &SandboxProviderUpdate) -> R<Output> {
    ctx.owner("sandbox_provider.update", "changes a sandbox provider")?;
    if a.key.is_some() {
        return invalid("a pasted key is kept by the hub, from Settings");
    }
    let mut row = workspace(ctx)?;
    let Some(at) = row.sandbox_providers.iter().position(|p| p.id == a.provider) else {
        return invalid(NO_SUCH_PROVIDER);
    };
    let mut changed = Vec::new();
    if let Some(name) = a.name.as_deref().map(str::trim) {
        provider_named(name)?;
        provider_name_free(&row.sandbox_providers, &a.provider, name)?;
        if row.sandbox_providers[at].name != name {
            row.sandbox_providers[at].name = name.to_owned();
            changed.push("name");
        }
    }
    if let Some(credential) = a.credential.as_deref().map(str::trim) {
        let credential = (!credential.is_empty()).then(|| credential.to_owned());
        if row.sandbox_providers[at].credential != credential {
            row.sandbox_providers[at].credential = credential;
            // Another key may be another account: its plan is not known.
            row.sandbox_providers[at].tier = None;
            changed.push("credential");
        }
    }
    if let Some(heavy) = a.use_for_heavy_jobs {
        if row.sandbox_providers[at].use_for_heavy_jobs != heavy {
            row.sandbox_providers[at].use_for_heavy_jobs = heavy;
            changed.push("use_for_heavy_jobs");
        }
    }
    let heavy = row.sandbox_providers[at].use_for_heavy_jobs;
    let limits_changed = provider_job_limits(&mut row.sandbox_jobs, &a.provider, a, heavy, ctx.now)?;
    changed.extend(limits_changed);
    changed.extend(provider_sizing(&mut row.sandbox_providers[at], a)?);
    changed.extend(provider_default_image(&mut row.sandbox_providers[at], a)?);
    if changed.is_empty() {
        return skipped("it is set that way already");
    }
    let provider = row.sandbox_providers[at].clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SandboxProviderUpdated,
        ctx::row_ref(&row),
        json!({ "provider": provider.id, "name": provider.name, "changed": changed, "use_for_heavy_jobs": provider.use_for_heavy_jobs, "jobs": row.sandbox_jobs.providers.get(&provider.id), "sizing": provider.sizing, "default_image": provider.default_image }),
    );
    Ok(Output::Done)
}

/// A limit set as asked (left out: as it is). 0 is the default again: never
/// kept as a limit of its own. Whether it changed.
fn set_cap(kept: &mut Option<pill_proto::places::JobCap>, to: Option<pill_proto::places::JobCap>) -> bool {
    let Some(to) = to else { return false };
    let to = (to != pill_proto::places::JobCap::Count(0)).then_some(to);
    std::mem::replace(kept, to) != to
}

/// A provider's job limits changed as `a` asks: each one named, in range,
/// or the default again (a budget of 0 is none). The names of those that
/// changed; a provider whose limits are all defaults again is dropped.
/// `heavy`: whether it takes heavy jobs once `a` is made; `now`: when it is.
fn provider_job_limits(all: &mut SandboxJobLimits, provider: &SandboxProviderId, a: &SandboxProviderUpdate, heavy: bool, now: Millis) -> R<Vec<&'static str>> {
    use pill_proto::places::{JobCap, MINUTE_BUDGET_MOST, OVERFLOW_WAIT_MOST_S, SANDBOX_JOBS_MOST};
    for (cap, name, of) in [(a.max_sandboxes, "max_sandboxes", "sandboxes"), (a.max_threads, "max_threads", "threads"), (a.max_jobs, "max_jobs", "jobs")] {
        if cap.and_then(JobCap::count).is_some_and(|n| n > SANDBOX_JOBS_MOST) {
            return invalid(format!("a provider runs 1 to {SANDBOX_JOBS_MOST} {of} at once, or \"unlimited\" (`{name}`); 0 is the default"));
        }
    }
    if a.overflow_wait_s.is_some_and(|s| s > OVERFLOW_WAIT_MOST_S) {
        return invalid(format!("a provider waits at most {OVERFLOW_WAIT_MOST_S} seconds before it takes overflow (`overflow_wait_s`)"));
    }
    for (budget, name) in [(a.daily_minutes, "daily_minutes"), (a.monthly_minutes, "monthly_minutes")] {
        if budget.is_some_and(|m| m > MINUTE_BUDGET_MOST) {
            return invalid(format!("a minute budget is at most {MINUTE_BUDGET_MOST} (`{name}`); 0 clears it"));
        }
    }
    let mut limits = all.of(provider);
    let mut changed = Vec::new();
    for (kept, to, name) in [(&mut limits.max_sandboxes, a.max_sandboxes, "max_sandboxes"), (&mut limits.max_threads, a.max_threads, "max_threads"), (&mut limits.max_jobs, a.max_jobs, "max_jobs")] {
        if set_cap(kept, to) {
            changed.push(name);
        }
    }
    let mut set = |field: &mut Option<u32>, to: Option<u32>, name: &'static str| {
        if let Some(to) = to {
            let to = (to > 0).then_some(to);
            if *field != to {
                *field = to;
                changed.push(name);
            }
        }
    };
    set(&mut limits.daily_minutes, a.daily_minutes, "daily_minutes");
    set(&mut limits.monthly_minutes, a.monthly_minutes, "monthly_minutes");
    if let Some(wait) = a.overflow_wait_s {
        if limits.overflow_wait_s != Some(wait) {
            limits.overflow_wait_s = Some(wait);
            changed.push("overflow_wait_s");
        }
    }
    if let Some(policy) = a.overflow {
        if limits.overflow != Some(policy) {
            limits.overflow = Some(policy);
            changed.push("overflow");
        }
    }
    changed.extend(provider_routing(&mut limits, a, heavy, now)?);
    keep_limits(all, provider, limits);
    Ok(changed)
}

/// A provider's limits kept; none where all are defaults.
fn keep_limits(all: &mut SandboxJobLimits, provider: &SandboxProviderId, limits: ProviderJobLimits) {
    if limits.is_empty() {
        all.providers.remove(provider);
    } else {
        all.providers.insert(provider.clone(), limits);
    }
}

/// What `a` asks of a provider's routing that no provider could be given,
/// whatever it is now: refused as it is asked, and as it is made.
pub(crate) fn routing_asked(a: &SandboxProviderUpdate) -> R<()> {
    use pill_proto::places::{ProviderJobRouting, PINNED_FOR_MOST_S};
    if a.pinned_for_s.is_some_and(|s| s > PINNED_FOR_MOST_S) {
        return invalid(format!("a provider is pinned-only for at most {PINNED_FOR_MOST_S} seconds (`pinned_for_s`); 0 is until it is turned off"));
    }
    if a.routing == Some(ProviderJobRouting::Normal) && a.pinned_for_s.is_some_and(|s| s > 0) {
        return invalid("`pinned_for_s` is how long `routing: \"pinned_only\"` lasts: leave it out with `normal`");
    }
    Ok(())
}

/// A provider's routing changed as `a` asks, at `now`. One that takes no
/// heavy jobs has none; normal is never kept. The names of those that
/// changed.
fn provider_routing(limits: &mut ProviderJobLimits, a: &SandboxProviderUpdate, heavy: bool, now: Millis) -> R<Vec<&'static str>> {
    use pill_proto::places::ProviderJobRouting::{Normal, PinnedOnly};
    routing_asked(a)?;
    let was = (limits.routing, limits.pinned_until);
    let pinned = limits.is_pinned_only(now);
    // Counted from when it is made, never from when it was asked.
    let until = |s: u32| (s > 0).then(|| now.saturating_add(Millis::from(s) * 1000));
    if !heavy && (a.routing == Some(PinnedOnly) || a.pinned_for_s.is_some_and(|s| s > 0)) {
        return invalid("only a provider that takes heavy jobs is pinned-only (`use_for_heavy_jobs`)");
    }
    if a.routing.is_none() && a.pinned_for_s.is_some() && !pinned {
        return invalid("`pinned_for_s` is how long a pinned-only provider stays so: send `routing: \"pinned_only\"` with it");
    }
    (limits.routing, limits.pinned_until) = match (a.routing, a.pinned_for_s) {
        _ if !heavy => (None, None),
        (Some(Normal), _) => (None, None),
        (Some(PinnedOnly), Some(s)) => (Some(PinnedOnly), until(s)),
        // Asked again with no time: the time it has left, never one over.
        (Some(PinnedOnly), None) => (Some(PinnedOnly), limits.pinned_until.filter(|_| pinned)),
        (None, Some(s)) => (limits.routing, until(s)),
        (None, None) => was,
    };
    let mut changed = Vec::new();
    if limits.routing != was.0 {
        changed.push("routing");
    }
    if limits.pinned_until != was.1 {
        changed.push("pinned_until");
    }
    Ok(changed)
}

/// A pinned-only provider's time is up: normal again. Nothing changes where
/// it was given more time (or none) since the hub looked.
pub(crate) fn sandbox_routing_expire(ctx: &mut Ctx, a: &SandboxRoutingExpire) -> R<Output> {
    let mut row = workspace(ctx)?;
    let Some(provider) = row.sandbox_providers.iter().find(|p| p.id == a.provider).cloned() else {
        return skipped("no such sandbox provider");
    };
    let mut limits = row.sandbox_jobs.of(&a.provider);
    if limits.pinned_ran_out(ctx.now).is_none() {
        return skipped("not expired");
    }
    (limits.routing, limits.pinned_until) = (None, None);
    keep_limits(&mut row.sandbox_jobs, &a.provider, limits);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SandboxProviderUpdated,
        ctx::row_ref(&row),
        json!({ "provider": provider.id, "name": provider.name, "changed": ["routing", "pinned_until"], "use_for_heavy_jobs": provider.use_for_heavy_jobs, "jobs": row.sandbox_jobs.providers.get(&provider.id) }),
    );
    Ok(Output::Done)
}

/// `p`'s sizing with the Linux ceilings `a` asks for (its max size, vCPUs
/// and RAM), each checked against what `p` has; nothing else of it changed.
/// What the reducer applies, a thread's proposal is checked by, and an ask
/// says the outcome of (`plain::job_ceiling_after`).
pub(crate) fn linux_sizing(p: &SandboxProvider, a: &SandboxProviderUpdate) -> R<SandboxJobSizing> {
    let res = p.effective_resources();
    let name = &p.name;
    let mut to = p.sizing.clone();
    if let Some(size) = a.max_size.as_deref().map(str::trim) {
        to.max_size = match size {
            "" => None,
            size => match res.size(size) {
                Some(tier) => Some(tier.name.clone()),
                None if res.sizes.is_empty() => return invalid(format!("{name} names no sizes (`max_size`)")),
                None => return invalid(format!("{name} has no size `{size}` (`max_size`): one of {}", res.size_names().join(", "))),
            },
        };
    }
    for (asked, kept, most, word) in [(a.max_vcpu, &mut to.max_vcpu, res.max_vcpu, "max_vcpu"), (a.max_ram_gb, &mut to.max_ram_gb, res.max_ram_gb, "max_ram_gb")] {
        match asked {
            Some(0) => *kept = None,
            Some(_) if most.is_none() => return invalid(format!("{name} takes no `{word}`: its Max job size is set by name (0 clears)")),
            Some(n) if most.is_some_and(|m| n > m) => return invalid(format!("{name} gives a sandbox at most {} (`{word}`); 0 is its default", most.unwrap_or_default())),
            Some(n) => *kept = Some(n),
            None => {}
        }
    }
    Ok(to)
}

/// The Linux ceilings a thread proposes for a provider, checked as the
/// member's yes would check them, before he is asked
/// (`setting::proposal_checked`). Only for a provider the thread's work
/// reaches (`mine`): one it does not, or one not there, is asked about
/// alike with nothing said of it, so no refusal tells it the provider
/// exists, its name or its sizes.
pub(crate) fn linux_sizing_checked(ctx: &Ctx, mine: &Reaching, a: &SandboxProviderUpdate) -> R<()> {
    if !a.sets_linux_sizing() {
        return Ok(());
    }
    match reached_provider(ctx, mine, &a.provider)? {
        Some(p) => linux_sizing(&p, a).map(|_| ()),
        None => Ok(()),
    }
}

/// The default template a thread proposes for a provider, checked as the
/// member's yes would check it, before he is asked
/// (`setting::proposal_checked`). What no provider could be given is refused
/// first, naming none. What this one does not offer is refused, saying what
/// it does, only where the thread's work reaches it (`mine`): one it does
/// not, or one not there, is asked about alike, so no refusal tells it the
/// provider's name, templates or sizes.
pub(crate) fn default_image_checked(ctx: &Ctx, mine: &Reaching, a: &SandboxProviderUpdate) -> R<()> {
    let Some(asked) = a.default_image.as_deref() else { return Ok(()) };
    named_image(asked, "default_image")?;
    if let Some(mut p) = reached_provider(ctx, mine, &a.provider)? {
        provider_default_image(&mut p, a)?;
    }
    Ok(())
}

/// A refusal (`why`) of a sandbox provider's change applied at once for a
/// thread, as that thread is told it: in its own words only of a provider
/// its work reaches (`mine`). Of any other it is the one for a provider not
/// there, so it never tells the provider's name, templates or sizes. A new
/// name refused because a provider its work does not reach has it is
/// [`NAME_UNTOLD`]: the refusal's own words would say that one is there.
pub(crate) fn update_refusal_told(ctx: &Ctx, mine: &Reaching, a: &SandboxProviderUpdate, why: Rejected) -> R<Rejected> {
    if reached_provider(ctx, mine, &a.provider)?.is_none() {
        return Ok(Rejected::Invalid { reason: NO_SUCH_PROVIDER.into() });
    }
    if a.name.as_deref().is_some_and(|name| why == provider_name_taken(name.trim())) {
        // Refused in those same words where one it reaches has the name.
        provider_rename_checked(ctx, mine, a)?;
        return Ok(Rejected::conflict(NAME_UNTOLD));
    }
    Ok(why)
}

/// Whether a thread's proposal sets a provider's Linux ceilings alone, each
/// as it is already: skipped, never asked (`setting::by_thread`). Weighed on
/// the ceilings kept, not on the most they come to: one held under a smaller
/// size changes no job now, but would once that size is cleared. Never said
/// of a provider the thread's work does not reach (`mine`), which reads as
/// one not there and is asked about, so a proposal never tells what its
/// ceilings are.
pub(crate) fn linux_sizing_is_so(ctx: &Ctx, mine: &Reaching, a: &SandboxProviderUpdate) -> R<bool> {
    // Every field named, so one added later is weighed here too.
    let SandboxProviderUpdate {
        provider,
        name,
        credential,
        key,
        use_for_heavy_jobs,
        max_sandboxes,
        max_threads,
        max_jobs,
        overflow,
        overflow_wait_s,
        daily_minutes,
        monthly_minutes,
        routing,
        pinned_for_s,
        max_size: _,
        max_vcpu: _,
        max_ram_gb: _,
        allow_gpu,
        max_gpu,
        allow_macos,
        allow_windows,
        default_image,
    } = a;
    let more = name.is_some()
        || credential.is_some()
        || key.is_some()
        || use_for_heavy_jobs.is_some()
        || max_sandboxes.is_some()
        || max_threads.is_some()
        || max_jobs.is_some()
        || overflow.is_some()
        || overflow_wait_s.is_some()
        || daily_minutes.is_some()
        || monthly_minutes.is_some()
        || routing.is_some()
        || pinned_for_s.is_some()
        || allow_gpu.is_some()
        || max_gpu.is_some()
        || allow_macos.is_some()
        || allow_windows.is_some()
        || default_image.is_some();
    if more || !a.sets_linux_sizing() {
        return Ok(false);
    }
    Ok(match reached_provider(ctx, mine, provider)? {
        Some(p) => linux_sizing(&p, a)? == p.sizing,
        None => false,
    })
}

/// The sandbox provider by its id, where a thread's work reaches it
/// (`mine`): one it does not reach and one not there are both none.
fn reached_provider(ctx: &Ctx, mine: &Reaching, provider: &SandboxProviderId) -> R<Option<SandboxProvider>> {
    let found = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.sandbox_providers.into_iter().find(|p| &p.id == provider));
    Ok(found.filter(|p| pill_proto::targets::provider_covers(Some(mine), p)))
}

/// A provider's max job size, GPUs, macOS and Windows changed as `a` asks,
/// each checked against what it has: a size or GPU it names, numbers within
/// its own ceilings, GPUs, macOS and Windows only where it has them. An empty name or 0 is its
/// default again. The names of those that changed.
fn provider_sizing(p: &mut SandboxProvider, a: &SandboxProviderUpdate) -> R<Vec<&'static str>> {
    let res = p.effective_resources();
    let name = p.name.clone();
    let mut to = linux_sizing(p, a)?;
    if let Some(allow) = a.allow_gpu {
        if allow && res.gpus.is_empty() {
            return invalid(format!("{name} has no GPUs (`allow_gpu`)"));
        }
        to.allow_gpu = allow;
    }
    if let Some(allow) = a.allow_macos {
        if allow && !res.supports_macos() {
            return invalid(format!("{name} has no macOS sandboxes (`allow_macos`)"));
        }
        to.allow_macos = allow;
    }
    if let Some(allow) = a.allow_windows {
        if allow && !res.supports_windows() {
            return invalid(format!("{name} has no Windows sandboxes (`allow_windows`)"));
        }
        to.allow_windows = allow;
    }
    if let Some(gpu) = a.max_gpu.as_deref().map(str::trim) {
        to.max_gpu = match gpu {
            "" => None,
            gpu => match res.gpu_at(gpu) {
                Some(at) => Some(res.gpus[at].clone()),
                None if res.gpus.is_empty() => return invalid(format!("{name} has no GPUs (`max_gpu`)")),
                None => return invalid(format!("{name} has no GPU `{gpu}` (`max_gpu`): one of {}", res.gpus.join(", "))),
            },
        };
    }
    let mut changed = Vec::new();
    for (word, differs) in [
        ("max_size", to.max_size != p.sizing.max_size),
        ("max_vcpu", to.max_vcpu != p.sizing.max_vcpu),
        ("max_ram_gb", to.max_ram_gb != p.sizing.max_ram_gb),
        ("allow_gpu", to.allow_gpu != p.sizing.allow_gpu),
        ("max_gpu", to.max_gpu != p.sizing.max_gpu),
        ("allow_macos", to.allow_macos != p.sizing.allow_macos),
        ("allow_windows", to.allow_windows != p.sizing.allow_windows),
    ] {
        if differs {
            changed.push(word);
        }
    }
    p.sizing = to;
    Ok(changed)
}

/// The template a provider's Linux sandboxes start from when none is asked
/// for, changed as `a` asks: one it offers, where it lists any, else any
/// base's name ([`pill_proto::places::check_kept_image`]), never one of its
/// sizes'. Blank, or
/// `default`, is the provider's own again. Its field's name if it changed.
fn provider_default_image(p: &mut SandboxProvider, a: &SandboxProviderUpdate) -> R<Option<&'static str>> {
    let Some(asked) = a.default_image.as_deref() else { return Ok(None) };
    let to = match named_image(asked, "default_image")? {
        Some(image) => {
            if p.names_size(&image) {
                return invalid(format!("{} (`default_image`)", pill_proto::places::size_not_a_base(&image)));
            }
            let templates = p.effective_resources().templates;
            if !templates.is_empty() && !p.has_template(&image) {
                return invalid(format!("{} has no template `{image}` (`default_image`): one of {}", p.name, templates.join(", ")));
            }
            Some(image)
        }
        None => None,
    };
    Ok((std::mem::replace(&mut p.default_image, to.clone()) != to).then_some("default_image"))
}

/// The base a sandbox is asked to start from in `field`, held to what a
/// base kept may be, never a size. None where it is blank or `default`: the provider's own.
pub(crate) fn named_image(asked: &str, field: &str) -> R<Option<String>> {
    let asked = asked.trim();
    if asked.is_empty() || asked.eq_ignore_ascii_case(pill_proto::sandbox_jobs::SANDBOX_IMAGE_DEFAULT) {
        return Ok(None);
    }
    pill_proto::places::check_kept_image(asked).map(Some).or_else(|why| invalid(format!("{why} (`{field}`)")))
}

/// Puts the providers in a new order, the order a heavy job with no
/// provider named tries them in. Every provider is named once: none is
/// dropped or added here, and each keeps all it is (its name, key, fields,
/// plan and whether it takes heavy jobs).
pub(crate) fn sandbox_provider_reorder(ctx: &mut Ctx, a: &SandboxProviderReorder) -> R<Output> {
    ctx.owner("sandbox_provider.reorder", "reorders the sandbox providers")?;
    let mut row = workspace(ctx)?;
    // How many sandboxes, threads' and jobs', run at once across every
    // provider: limits alone, the order stays as it is.
    let mut limits_changed = false;
    let most = pill_proto::places::SANDBOX_JOBS_MOST;
    for (kept, to, name, of) in [
        (&mut row.sandbox_jobs.sandboxes_at_once, a.sandboxes_at_once, "sandboxes_at_once", "sandboxes"),
        (&mut row.sandbox_jobs.threads_at_once, a.threads_at_once, "threads_at_once", "threads' sandboxes"),
        (&mut row.sandbox_jobs.at_once, a.jobs_at_once, "jobs_at_once", "sandbox jobs"),
    ] {
        if to.and_then(pill_proto::places::JobCap::count).is_some_and(|n| n > most) {
            return invalid(format!("the workspace runs 1 to {most} {of} at once, or \"unlimited\" (`{name}`); 0 is the default"));
        }
        limits_changed |= set_cap(kept, to);
    }
    let said = |row: &Workspace, order: bool| {
        let of = &row.sandbox_jobs;
        let mut said = json!({ "jobs_at_once": of.at_once });
        for (name, cap) in [("sandboxes_at_once", of.sandboxes_at_once), ("threads_at_once", of.threads_at_once)] {
            if let Some(cap) = cap {
                said[name] = json!(cap);
            }
        }
        if order {
            said["providers"] = json!(a.providers);
        }
        said
    };
    if a.providers.is_empty() && (a.sandboxes_at_once.is_some() || a.threads_at_once.is_some() || a.jobs_at_once.is_some()) {
        if !limits_changed {
            return skipped("it is set that way already");
        }
        ctx.put(&mut row)?;
        ctx.emit(EventKind::SandboxProviderReordered, ctx::row_ref(&row), said(&row, false));
        return Ok(Output::Done);
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in &a.providers {
        if !seen.insert(id) {
            return invalid(format!("`{id}` is named twice: name each provider once"));
        }
        if !row.sandbox_providers.iter().any(|p| &p.id == id) {
            return invalid(format!("no such sandbox provider `{id}`"));
        }
    }
    let missing: Vec<String> = row.sandbox_providers.iter().filter(|p| !seen.contains(&p.id)).map(|p| format!("`{}`", p.id)).collect();
    if !missing.is_empty() {
        return invalid(format!("name every sandbox provider once; left out: {}", missing.join(", ")));
    }
    if row.sandbox_providers.iter().map(|p| &p.id).eq(a.providers.iter()) {
        if limits_changed {
            ctx.put(&mut row)?;
            ctx.emit(EventKind::SandboxProviderReordered, ctx::row_ref(&row), said(&row, true));
            return Ok(Output::Done);
        }
        return skipped("it is in that order already");
    }
    let mut before = std::mem::take(&mut row.sandbox_providers);
    for id in &a.providers {
        let at = before.iter().position(|p| &p.id == id).expect("checked above");
        row.sandbox_providers.push(before.swap_remove(at));
    }
    // Kept in the providers' order, so the hub saying the same set again still writes nothing.
    row.sandbox_paused.sort_by_key(|paused| a.providers.iter().position(|p| p == paused));
    ctx.put(&mut row)?;
    ctx.emit(EventKind::SandboxProviderReordered, ctx::row_ref(&row), said(&row, true));
    Ok(Output::Done)
}

/// A plugin the member built, attached once the hub checked it whole: a
/// cloud sandbox provider, or an installed channel plugin.
pub(crate) fn plugin_attach(ctx: &mut Ctx, a: &PluginAttach) -> R<Output> {
    // A sandbox plugin attached is a sandbox provider added, and either kind
    // is a program the hub runs: the owner's, as `sandbox_provider.add` is.
    ctx.owner("plugin.attach", "attaches a plugin")?;
    if a.key.is_some() {
        return invalid("a pasted key is kept by the hub, from Settings");
    }
    named(a.path.trim(), "the plugin's folder")?;
    let Some(checked) = &a.checked else {
        return invalid("a plugin is checked by the hub first: send this command through the hub");
    };
    match (a.kind, checked) {
        (PluginAttachKind::Sandbox, PluginChecked::Sandbox { program, name, fields, capabilities, setup_url, tier }) => {
            let name = a.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| name.clone());
            provider_named(&name)?;
            named(program, "the plugin's program")?;
            let mut row = workspace(ctx)?;
            if row.sandbox_providers.iter().any(|p| &p.plugin == program) {
                return conflict(format!("`{program}` is attached already"));
            }
            if row.sandbox_providers.iter().any(|p| p.name.eq_ignore_ascii_case(name.trim())) {
                return conflict(format!("a provider is named {} already", name.trim()));
            }
            let id: SandboxProviderId = ctx.id();
            row.sandbox_providers.push(SandboxProvider {
                reach: Default::default(),
                id: id.clone(),
                name: name.trim().to_owned(),
                kind: SandboxKind::Custom,
                plugin: program.clone(),
                credential: a.credential.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned),
                fields: *fields,
                count: None,
                checked_at: None,
                added_at: ctx.now,
                use_for_heavy_jobs: a.use_for_heavy_jobs,
                package: Some(a.path.trim().to_owned()),
                setup_url: setup_url.as_deref().map(str::trim).filter(|u| pill_proto::places::check_setup_url(u).is_ok()).map(str::to_owned),
                tier: tier.as_deref().cloned(),
                capabilities: capabilities.clone(),
                // What `describe` says of its sizes, taken as the hub reads it next.
                resources: Default::default(),
                sizing: Default::default(),
                default_image: None,
            });
            ctx.put(&mut row)?;
            ctx.emit(EventKind::SandboxProviderAdded, ctx::row_ref(&row), json!({ "provider": id, "name": name.trim(), "kind": SandboxKind::Custom, "attached": a.path.trim() }));
            Ok(Output::Done)
        }
        (PluginAttachKind::Channel, PluginChecked::Channel { install }) => {
            let mut install = (**install).clone();
            // The one given wins over its own, and whichever it is kept
            // under is checked as it is installed (`channel::plugin_name_plain`).
            if let Some(name) = a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                install.name = name.to_owned();
            }
            super::channel::plugin_install(ctx, &install)
        }
        _ => invalid(format!("the hub checked it as another kind of plugin than a {}'s", a.kind.as_str())),
    }
}

pub(crate) fn sandbox_provider_remove(ctx: &mut Ctx, a: &OnSandboxProvider) -> R<Output> {
    ctx.owner("sandbox_provider.remove", "removes a sandbox provider")?;
    let mut row = workspace(ctx)?;
    let before = row.sandbox_providers.len();
    row.sandbox_providers.retain(|p| p.id != a.provider);
    if row.sandbox_providers.len() == before {
        return invalid("no such sandbox provider");
    }
    row.sandbox_jobs.providers.remove(&a.provider);
    row.sandbox_paused.retain(|p| p != &a.provider);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::SandboxProviderRemoved, ctx::row_ref(&row), json!({ "provider": a.provider }));
    super::targets::sandbox_provider_gone(ctx, &a.provider, "its sandbox provider was removed")?;
    Ok(Output::Done)
}

pub(crate) fn sandbox_stop(ctx: &mut Ctx, a: &SandboxStop) -> R<Output> {
    ctx.member("sandbox.stop")?;
    let row = workspace(ctx)?;
    let Some(provider) = row.sandbox_providers.iter().find(|p| p.id == a.provider) else {
        return invalid("no such sandbox provider");
    };
    if !provider.fields.stop_action {
        return invalid(format!("{} does not offer stopping a sandbox", provider.name));
    }
    named(&a.sandbox, "the sandbox")?;
    ctx.emit(EventKind::SandboxStopped, ctx::row_ref(&row), json!({ "provider": a.provider, "sandbox": a.sandbox.trim(), "kill": a.kill, "said": a.said }));
    Ok(Output::Done)
}

pub(crate) fn sandbox_wake(ctx: &mut Ctx, a: &SandboxWake) -> R<Output> {
    ctx.member("sandbox.wake")?;
    let row = workspace(ctx)?;
    let Some(provider) = row.sandbox_providers.iter().find(|p| p.id == a.provider) else {
        return invalid("no such sandbox provider");
    };
    if !provider.effective_capabilities().resume {
        return invalid(format!("{} cannot wake a stopped sandbox", provider.name));
    }
    named(&a.sandbox, "the sandbox")?;
    ctx.emit(EventKind::SandboxWoken, ctx::row_ref(&row), json!({ "provider": a.provider, "sandbox": a.sandbox.trim(), "said": a.said }));
    Ok(Output::Done)
}

pub(crate) fn sandbox_counted(ctx: &mut Ctx, a: &SandboxCounted) -> R<Output> {
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    let Some(provider) = row.sandbox_providers.iter_mut().find(|p| p.id == a.provider) else {
        return skipped("no such sandbox provider");
    };
    if provider.count == Some(a.count) {
        return skipped("it is that already");
    }
    provider.count = Some(a.count);
    provider.checked_at = Some(now);
    ctx.put(&mut row)?;
    // Not `SandboxProviderUpdated`, which is a provider's settings or what it
    // can do: waiting turns and jobs are weighed again at each of those.
    ctx.emit(EventKind::SandboxProviderCounted, ctx::row_ref(&row), json!({ "provider": a.provider, "count": a.count }));
    Ok(Output::Done)
}

/// The providers the hub takes as paused by their operator now, kept for the
/// screens alone (`Workspace::sandbox_paused`): nothing here is held back by
/// it. Told to no one as an event: it passes by itself.
pub(crate) fn sandbox_paused(ctx: &mut Ctx, a: &SandboxPaused) -> R<Output> {
    let mut row = workspace(ctx)?;
    let paused: Vec<SandboxProviderId> = row.sandbox_providers.iter().map(|p| &p.id).filter(|id| a.providers.contains(id)).cloned().collect();
    if row.sandbox_paused == paused {
        return skipped("it is that already");
    }
    row.sandbox_paused = paused;
    ctx.put(&mut row)?;
    Ok(Output::Done)
}

/// What a provider's plugin says of itself now: its fields and what its
/// sandboxes can do, taken where they changed. Its setup page (a
/// manifest's wins) and its plan (its key's) are left as they are.
pub(crate) fn sandbox_described(ctx: &mut Ctx, a: &SandboxDescribed) -> R<Output> {
    let mut row = workspace(ctx)?;
    let Some(provider) = row.sandbox_providers.iter_mut().find(|p| p.id == a.provider) else {
        return skipped("no such sandbox provider");
    };
    // Whether it offered its default template until now.
    let offered = provider.default_image.as_deref().is_some_and(|image| provider.has_template(image));
    let mut capabilities = a.capabilities.clone();
    // Never an inbound mode a plugin could not be given.
    if capabilities.closed_inbound.as_deref().is_some_and(|mode| pill_proto::places::check_inbound_mode(mode).is_err()) {
        capabilities.closed_inbound = None;
    }
    let mut changed = Vec::new();
    let isolated = provider.supports_isolated_threads();
    if provider.fields != a.fields {
        provider.fields = a.fields;
        changed.push("fields");
    }
    if provider.capabilities != capabilities {
        provider.capabilities = capabilities;
        changed.push("capabilities");
    }
    let resources = a.resources.clone().sanitized();
    if provider.resources != resources {
        provider.resources = resources;
        changed.push("resources");
    }
    // A ceiling it no longer has is dropped, never left to open (or close)
    // jobs on a name it does not say: its size, its GPU, GPUs at all.
    let res = provider.effective_resources();
    let mut sizing = provider.sizing.clone();
    if sizing.max_size.as_deref().is_some_and(|n| res.size(n).is_none()) {
        sizing.max_size = None;
    }
    // A number it no longer takes is dropped; one past its new most, held
    // to it (as `provider_sizing` would take them now).
    for (kept, most) in [(&mut sizing.max_vcpu, res.max_vcpu), (&mut sizing.max_ram_gb, res.max_ram_gb)] {
        // A most of 0 is none: dropped, never held to nothing; a kept 0
        // (from before) is healed to none alike.
        *kept = kept.filter(|n| *n > 0).zip(most.filter(|m| *m > 0)).map(|(n, m)| n.min(m));
    }
    // A Max GPU it no longer has: GPUs off until the member chooses again,
    // never every GPU it has now.
    if sizing.max_gpu.as_deref().is_some_and(|g| res.gpu_at(g).is_none()) {
        (sizing.allow_gpu, sizing.max_gpu) = (false, None);
    }
    if res.gpus.is_empty() {
        (sizing.allow_gpu, sizing.max_gpu) = (false, None);
    }
    // macOS or Windows sandboxes it no longer says it has: off, fail
    // closed, until it says them again and the member turns them on again.
    if !res.supports_macos() {
        sizing.allow_macos = false;
    }
    if !res.supports_windows() {
        sizing.allow_windows = false;
    }
    if provider.sizing != sizing {
        provider.sizing = sizing;
        changed.push("sizing");
    }
    // A default template it no longer offers (it lists others, or none any
    // more), or that is one of its sizes now: its own default again, never
    // one every sandbox made there would be refused for. One set where it
    // never listed any stays.
    if provider.default_image.as_deref().is_some_and(|image| provider.names_size(image) || (!provider.has_template(image) && (offered || !res.templates.is_empty()))) {
        provider.default_image = None;
        changed.push("default_image");
    }
    if changed.is_empty() {
        return skipped("it is that already");
    }
    let provider = provider.clone();
    ctx.put(&mut row)?;
    // Its sandboxes are kept isolated no more: the contacts that run only
    // isolated have what runs there stopped.
    if isolated && !provider.supports_isolated_threads() {
        super::assistant::sandbox_exposed(ctx, &provider.id)?;
    }
    ctx.emit(
        EventKind::SandboxProviderUpdated,
        ctx::row_ref(&row),
        json!({ "provider": provider.id, "name": provider.name, "changed": changed, "use_for_heavy_jobs": provider.use_for_heavy_jobs, "fields": provider.fields, "capabilities": provider.capabilities, "resources": provider.resources, "sizing": provider.sizing, "default_image": provider.default_image }),
    );
    Ok(Output::Done)
}

// ------------------------------------------------------------- moving

/// A move makes a token the machine it goes to takes the hub over with.
/// It lasts a day: the snapshot may be carried there by hand.
pub(crate) fn move_token(ctx: &mut Ctx, digest: &str) -> R<Enrollment> {
    make_enrollment(ctx, EnrollKind::HubMove, digest, false, MOVE_TOKEN_MS, None, None)
}

/// How long a move's token lets the hub be taken over.
pub const MOVE_TOKEN_MS: Millis = 24 * 60 * 60_000;

/// The move's token, revoked: a move called off takes nobody in.
pub(crate) fn revoke_move_token(row: &mut Workspace, token: Option<&EnrollmentId>) {
    if let Some(e) = token.and_then(|t| row.enrollments.iter_mut().find(|e| &e.id == t)) {
        e.revoked = true;
    }
}

/// The snapshot a move goes with was made: this copy of the record is the
/// hub no longer. It names where the hub went and is paused, in one step,
/// so nothing starts here again.
pub(crate) fn hub_demoted(ctx: &mut Ctx, a: &HubDemoted) -> R<Output> {
    let mut row = workspace(ctx)?;
    let to = a.to.trim();
    if to.is_empty() {
        return invalid("name where the hub moved to");
    }
    if row.hub_move.is_none() {
        return invalid("no move is under way");
    }
    if row.moved_to.as_deref() == Some(to) {
        return skipped("it is that already");
    }
    row.moved_to = Some(to.to_owned());
    let paused = row.hub_state == HubState::Running;
    if paused {
        row.hub_state = HubState::Paused;
    }
    ctx.put(&mut row)?;
    ctx.emit(EventKind::HubDemoted, ctx::row_ref(&row), json!({ "to": to, "export_id": a.export_id }));
    if paused {
        ctx.emit(EventKind::HubStateSet, ctx::row_ref(&row), json!({ "state": HubState::Paused, "nodes": [] }));
    }
    Ok(Output::Done)
}

