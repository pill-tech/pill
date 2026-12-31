//! A node's first-party computer use (`pill_proto::cua`): the member's
//! settings on its row, what the node says of its driver, and the member's
//! restart, release and stop, which the hub passes on to the node.

use pill_proto::command::*;
use pill_proto::cua::{ComputerUseStatus, CuaControl, CuaLeaseSummary, CuaPermission, CuaPermissions};
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, invalid, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

fn machine(ctx: &Ctx, node: &NodeId) -> R<Node> {
    let row: Node = ctx.need(node.as_str())?;
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    Ok(row)
}

pub(crate) fn node_cua_configure(ctx: &mut Ctx, a: &NodeCuaConfigure) -> R<Output> {
    ctx.owner("node.cua_configure", "changes computer use on a machine")?;
    let mut row = machine(ctx, &a.node)?;
    let want = a.applied_to(row.cua);
    if let Err(why) = want.check() {
        return invalid(why);
    }
    if want == row.cua {
        return skipped("it is set that way already");
    }
    row.cua = want;
    ctx.put(&mut row)?;
    // The hub sends the node its settings again on this.
    ctx.emit(
        EventKind::NodeCuaSet,
        ctx::row_ref(&row),
        json!({
            "enabled": want.enabled,
            "pip_enabled": want.pip_enabled,
            "pip_fps": want.pip_fps,
            "cursor_highlight": want.cursor_highlight,
            "auto_minimize_pip_on_idle": want.auto_minimize_pip_on_idle,
            "remote_enabled": want.remote_enabled,
        }),
    );
    // Turned on where every permission was granted already: its asks are
    // answered now (the driver starts on first use).
    if want.enabled {
        super::ask::computer_use_ready(ctx, &row)?;
    }
    Ok(Output::Done)
}

/// A node whose computer use can be asked something now: it said it runs
/// it, and the member has it on.
fn driving(ctx: &Ctx, node: &NodeId) -> R<Node> {
    let row = machine(ctx, node)?;
    let Some(status) = row.computer_use.as_ref() else {
        return invalid(format!("{} has not said it runs computer use: it may run a version of pill without it", row.name));
    };
    if !status.available {
        let why = status.last_error.clone().unwrap_or_else(|| "its machine has no computer-use driver".into());
        return invalid(format!("{} cannot use its desktop: {why}", row.name));
    }
    if !row.cua.enabled {
        return invalid(format!("Computer use is off on {}", row.name));
    }
    Ok(row)
}

/// The order is told to the node by the hub (`NodeCuaAsked`). The answer
/// says whether the node is away and the order waits for it: the record
/// does not know, so it says no, and the hub, which does, says it in its
/// answer (`places::after`).
fn asked(ctx: &mut Ctx, row: &Node, control: CuaControl, thread: Option<&ThreadId>) -> R<Output> {
    ctx.emit(EventKind::NodeCuaAsked, ctx::row_ref(row), json!({ "control": control, "thread": thread }));
    Ok(Output::CuaAsked { node: row.id.clone(), queued_offline: false })
}

/// A node that can be asked about its OS permissions: it said it speaks
/// computer use. Whether computer use is on, or its machine has a driver,
/// does not matter: access can be granted before it is turned on.
fn reporting(ctx: &Ctx, node: &NodeId) -> R<Node> {
    let row = machine(ctx, node)?;
    if row.computer_use.is_none() {
        return invalid(format!("{} has not said it runs computer use: it may run a version of pill without it", row.name));
    }
    Ok(row)
}

/// A node's permission, as it last reported it: one it knows, with the
/// press asked of it (`open`: its settings pane; else the system's own
/// question). A node from before these presses reports neither, so it is
/// never sent an order it cannot read.
fn reported_permission<'a>(row: &'a Node, permission: &str, open: bool) -> R<&'a CuaPermission> {
    let permission = permission.trim();
    if !pill_proto::cua::permission::known(permission) {
        return invalid(format!("`{permission}` is no OS permission computer use knows: {}", pill_proto::cua::permission::ALL.join(", ")));
    }
    let Some(item) = row.computer_use.as_ref().and_then(|status| status.permissions.get(permission)) else {
        return invalid(format!("{} has not reported `{permission}`", row.name));
    };
    match (open, item.can_open_settings, item.can_request) {
        (true, true, _) | (false, _, true) => Ok(item),
        (true, false, _) => invalid(format!("{} has no settings pane to open for `{permission}`", row.name)),
        (false, _, false) => invalid(format!("{} has no question to ask for `{permission}` now", row.name)),
    }
}

/// Asks a node for a fresh report of its computer use and OS permissions.
pub(crate) fn node_cua_refresh(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.member("node.cua_refresh")?;
    let row = reporting(ctx, &a.node)?;
    let out = asked(ctx, &row, CuaControl::Refresh, None)?;
    // The member looks again: an ask raised while the machine was ready
    // already is answered now. The node sends no report when its fresh look
    // finds nothing new, so it is answered here, on what the record holds.
    super::ask::computer_use_ready(ctx, &row)?;
    Ok(out)
}

/// Opens one permission's pane of the system's settings on a node.
pub(crate) fn node_cua_permission_open(ctx: &mut Ctx, a: &NodeCuaPermission) -> R<Output> {
    ctx.member("node.cua_permission_open")?;
    let row = reporting(ctx, &a.node)?;
    let permission = reported_permission(&row, &a.permission, true)?.name.clone();
    asked(ctx, &row, CuaControl::OpenPermissionSettings { permission }, None)
}

/// Raises the system's own question for one permission on a node.
pub(crate) fn node_cua_permission_request(ctx: &mut Ctx, a: &NodeCuaPermission) -> R<Output> {
    ctx.member("node.cua_permission_request")?;
    let row = reporting(ctx, &a.node)?;
    let permission = reported_permission(&row, &a.permission, false)?.name.clone();
    asked(ctx, &row, CuaControl::RequestPermission { permission }, None)
}

pub(crate) fn node_cua_restart(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.member("node.cua_restart")?;
    let row = driving(ctx, &a.node)?;
    asked(ctx, &row, CuaControl::Restart, None)
}

pub(crate) fn node_cua_release_lease(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.member("node.cua_release_lease")?;
    let row = driving(ctx, &a.node)?;
    asked(ctx, &row, CuaControl::ReleaseLease, None)
}

/// Stops a thread's computer use on the machine it drives: the one named;
/// else on every machine it may drive now, each asked once (those the hub
/// passed its calls to this turn, `resolved_nodes`; those whose desktop it
/// holds or waits for, as they last said; the one it runs on), so a stop
/// never misses the machine whose lease report has not come yet, or that
/// let go of an idle lease mid-turn. The answer names the first asked.
pub(crate) fn thread_cua_stop(ctx: &mut Ctx, a: &ThreadCuaStop) -> R<Output> {
    ctx.member("thread.cua_stop")?;
    let thread: Thread = ctx.need(a.thread.as_str())?;
    if let Some(node) = &a.node {
        let row = driving(ctx, node)?;
        return asked(ctx, &row, CuaControl::StopThread { thread: thread.id.clone() }, Some(&thread.id));
    }
    let mut candidates: Vec<NodeId> = Vec::new();
    for node in a.resolved_nodes.iter().cloned().chain(leased_on(ctx, &thread.id)?).chain(thread.node.clone()) {
        if !candidates.contains(&node) {
            candidates.push(node);
        }
    }
    let Some(first) = candidates.first().cloned() else {
        return invalid(format!("{} runs on no machine now", thread.title));
    };
    let mut primary: Option<Output> = None;
    for node in &candidates {
        // A machine that is gone, or cannot drive a desktop now, has
        // nothing of the thread's to stop.
        let Ok(row) = driving(ctx, node) else { continue };
        let out = asked(ctx, &row, CuaControl::StopThread { thread: thread.id.clone() }, Some(&thread.id))?;
        primary.get_or_insert(out);
    }
    match primary {
        Some(out) => Ok(out),
        // None could: why the first could not.
        None => driving(ctx, &first).map(|_| Output::Done),
    }
}

/// The machines whose desktop `thread` holds or waits for, as they last
/// said: those not revoked, by id.
fn leased_on(ctx: &Ctx, thread: &ThreadId) -> R<Vec<NodeId>> {
    let mut nodes: Vec<Node> = ctx.list::<Node>("1", &[])?;
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(nodes
        .into_iter()
        .filter(|n| !n.revoked)
        .filter(|n| n.computer_use.as_ref().is_some_and(|cua| cua.lease.holder.as_ref() == Some(thread) || cua.lease.queued.contains(thread)))
        .map(|n| n.id)
        .collect())
}

/// The most of one text a report is kept to.
const TEXT_MOST: usize = 300;
/// The most permissions, and threads waiting, one report keeps.
const LIST_MOST: usize = 64;

fn short(text: &str) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(TEXT_MOST).collect()
}

fn kept_text(text: &Option<String>) -> Option<String> {
    text.as_deref().map(short).filter(|t| !t.is_empty())
}

/// What the node said, kept to what a row may hold.
fn kept(report: &ComputerUseStatus) -> ComputerUseStatus {
    let items = report
        .permissions
        .items
        .iter()
        .take(LIST_MOST)
        .map(|p| CuaPermission {
            name: short(&p.name),
            state: p.state,
            detail: kept_text(&p.detail),
            required: p.required,
            asked: p.asked,
            can_request: p.can_request,
            can_open_settings: p.can_open_settings,
            found: kept_text(&p.found),
        })
        .filter(|p| !p.name.is_empty())
        .collect();
    // Only a little of what a probe found besides is kept.
    let extra = match serde_json::to_vec(&report.permissions.extra) {
        Ok(bytes) if bytes.len() <= 4096 => report.permissions.extra.clone(),
        _ => serde_json::Value::Null,
    };
    ComputerUseStatus {
        available: report.available,
        running: report.running,
        binary: kept_text(&report.binary),
        driver_version: kept_text(&report.driver_version),
        bundle_identity: kept_text(&report.bundle_identity),
        host_bundle_id: kept_text(&report.host_bundle_id),
        attribution: kept_text(&report.attribution),
        host_app_name: kept_text(&report.host_app_name),
        generation: report.generation,
        last_error: kept_text(&report.last_error),
        lease: CuaLeaseSummary { holder: report.lease.holder.clone(), since: report.lease.since, queued: report.lease.queued.iter().take(LIST_MOST).cloned().collect(), controller: report.lease.controller, human_since: report.lease.human_since },
        permissions: CuaPermissions { items, source: kept_text(&report.permissions.source), checked_at: report.permissions.checked_at, extra },
        settings: report.settings,
        takeover_supported: report.takeover_supported,
    }
}

pub(crate) fn node_cua_reported(ctx: &mut Ctx, a: &NodeCuaReported) -> R<Output> {
    let mut row: Node = ctx.need(a.node.as_str())?;
    if row.revoked {
        return skipped("it is revoked");
    }
    let report = kept(&a.report);
    // A report that differs only in when it was checked is not kept: a
    // node's fresh looks that found nothing new write nothing.
    if row.computer_use.as_ref().is_some_and(|had| had.same_but_when(&report)) {
        // Said again as it was (a node says its status whole when it
        // connects again): an ask raised since, while it was ready already,
        // is answered.
        if super::ask::computer_use_ready(ctx, &row)? {
            return Ok(Output::Done);
        }
        return skipped("it said that already");
    }
    let (available, running, generation) = (report.available, report.running, report.generation);
    row.computer_use = Some(report);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::NodeCuaReported, ctx::row_ref(&row), json!({ "available": available, "running": running, "generation": generation }));
    // Ready now: the asks to set it up there are answered, and their
    // threads told.
    super::ask::computer_use_ready(ctx, &row)?;
    Ok(Output::Done)
}

// ------------------------------------------------- asks to set it up

/// What a `computer_use` part answered by itself says it came through: the
/// machine's own report, never a person.
pub(crate) const CUA_READY_THROUGH: &str = "computer_use_ready";

/// The machine a `computer_use` part asks about: the one it names, else
/// the one the asking thread runs on. Refused when there is none, when it
/// is revoked, or when the asking thread does not reach it (it runs there,
/// or the machine's place, or with none everywhere outside a sealed wall,
/// is one its work reaches: `targets::node_reach`). A provider's sandbox or
/// an Agent-Managed server is never one, but for the thread that runs on it.
/// A member asks about any machine, and so does the hub on no thread. One
/// not there and one not reached read the same, so the refusal tells
/// nothing of which machines are.
pub(crate) fn asked_machine(ctx: &Ctx, node: Option<&NodeId>, thread: Option<&ThreadId>) -> R<NodeId> {
    let asker = match thread {
        Some(thread) => ctx.get::<Thread>(thread.as_str())?,
        None => None,
    };
    let Some(node) = node.cloned().or_else(|| asker.as_ref().and_then(|row| row.node.clone())) else {
        return invalid("name the machine in `node`: the asking thread runs on none now");
    };
    let unknown = || invalid(format!("no machine `{node}` this ask may name: name the machine the thread runs on, or leave `node` out"));
    let Some(row) = ctx.get::<Node>(node.as_str())? else {
        return unknown();
    };
    let reached = match (&ctx.actor, &asker) {
        (Actor::Member { .. }, _) => true,
        // The hub's own ask on no thread: a machine says it lacks an OS
        // permission (`hub::os_permission_asks`), and asks about itself.
        (Actor::Hub, None) => true,
        (_, Some(asker)) if asker.node.as_ref() == Some(&node) => true,
        // Where the thread's work may run: what placement holds to, never
        // only what it is told of. A machine at no place is everyone's
        // outside a sealed wall, as the hub drives it (`node_reach`, R4). A
        // provider's sandbox and an Agent-Managed server have no place
        // either, and the hub drives neither: read as one not there.
        (_, Some(_)) if row.sandbox.is_some() || row.agent_managed.is_some() => false,
        (_, Some(asker)) => {
            let places = ctx.list::<Place>("1", &[])?;
            super::reach::reaching(ctx, asker)?.covers(&pill_proto::targets::node_reach(&places, &node))
        }
        (_, None) => false,
    };
    if !reached {
        return unknown();
    }
    if row.revoked {
        return invalid(format!("{} is revoked", row.name));
    }
    Ok(node)
}

/// A `computer_use` part's permissions as kept: each trimmed, each once,
/// in the order asked (each one known, `PartSpec::missing`).
pub(crate) fn asked_permissions(permissions: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(permissions.len());
    for name in permissions {
        let name = name.trim();
        if !name.is_empty() && !kept.iter().any(|k| k == name) {
            kept.push(name.to_owned());
        }
    }
    kept
}

/// The permissions a machine of its system always reports when its probe
/// knows them: one of these it left out is not yet known, not one its
/// system lacks. Any other it leaves out (Linux's `screen_and_input` on
/// X11, a macOS permission off macOS) does not apply there. Its system is
/// read from what it reports (macOS's own permissions, Windows'
/// administrator apps), else from its `os` (`macOS 26`, `Windows 11`; a
/// Linux names its distribution, `Ubuntu 24.04`, so any other system that
/// says its name, or reports a desktop session, is taken for one).
fn reported_on(row: &Node, permissions: &CuaPermissions) -> &'static [&'static str] {
    use pill_proto::cua::permission::*;
    let os = row.os.to_ascii_lowercase();
    let has = |name: &str| permissions.get(name).is_some();
    if os.contains("mac") || os.contains("darwin") || has(ACCESSIBILITY) || has(SCREEN_RECORDING) {
        &[ACCESSIBILITY, SCREEN_RECORDING, AUTOMATION, FULL_DISK_ACCESS]
    } else if os.contains("windows") || has(ADMIN_APPS) {
        &[DESKTOP_SESSION, ADMIN_APPS]
    } else if !os.trim().is_empty() || has(DESKTOP_SESSION) || has(SCREEN_AND_INPUT) {
        &[DESKTOP_SESSION]
    } else {
        &[]
    }
}

/// Whether computer use is ready on a machine for an ask that needs
/// `extra` permissions too: the member has it on, its machine has the
/// driver and said no error, no permission waits for the driver to start
/// again, every permission it requires is usable, and so is each of
/// `extra` (one its system does not have counts as granted). Never needs
/// the driver running: it starts on first use.
pub(crate) fn cua_ready_for(row: &Node, extra: &[String]) -> bool {
    if row.revoked || !row.cua.enabled {
        return false;
    }
    let Some(status) = row.computer_use.as_ref() else {
        return false;
    };
    if !status.available || status.last_error.is_some() {
        return false;
    }
    let permissions = &status.permissions;
    if !permissions.all_required_granted() || permissions.restart_required() {
        return false;
    }
    let known_here = reported_on(row, permissions);
    extra.iter().all(|name| match permissions.get(name.trim()) {
        Some(item) => item.state.usable(),
        None => !known_here.contains(&name.trim()),
    })
}
