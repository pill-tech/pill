//! Nodes and devices: paired by a member, renamed, revoked. A pairing names
//! the digest of the node's key or the device's token; the hub holds the
//! key itself and lets in only what the record has paired and not revoked.

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use super::{created, named};
use crate::ctx::{self, conflict, invalid, not_allowed, Ctx, R};

/// `sha256:` and 64 hex digits.
fn digest(public_key: &str, of: &str) -> R<()> {
    let hex = public_key.strip_prefix("sha256:").unwrap_or("");
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return invalid(format!(
            "`public_key` is `sha256:` and the digest of the {of}, in hex"
        ));
    }
    Ok(())
}

/// No two pairings, of nodes or of devices, share a key.
fn key_free(ctx: &Ctx, public_key: &str) -> R<()> {
    let key = public_key.to_ascii_lowercase();
    let taken = ctx
        .list::<Node>("1", &[])?
        .iter()
        .any(|n| n.public_key.to_ascii_lowercase() == key)
        || ctx
            .list::<Device>("1", &[])?
            .iter()
            .any(|d| d.public_key.to_ascii_lowercase() == key);
    if taken {
        return conflict("another node or device was paired with this key");
    }
    Ok(())
}

pub(crate) fn node_pair(ctx: &mut Ctx, a: &NodePair) -> R<Output> {
    ctx.member("node.pair")?;
    named(&a.name, "a node's name")?;
    digest(&a.public_key, "node's key")?;
    let id: NodeId = ctx.new_id(RowKind::Node, &a.id)?;
    // Its owner: the member who paired it.
    let by = ctx.actor.member().cloned();
    let row = pair_node(ctx, id, &a.name, &a.public_key, "", true, by)?;
    ctx.emit(
        EventKind::NodePaired,
        ctx::row_ref(&row),
        json!({ "name": row.name }),
    );
    Ok(created(&row))
}

/// A node row, paired with the digest of its key: by a member, or by a
/// token the hub checked. `place`: given its place now. A machine that
/// joins by a token is given its place when it first says what it is
/// (`node.report`), since a provider's sandbox joins that way too and is
/// no machine of its own.
pub(crate) fn pair_node(ctx: &mut Ctx, id: NodeId, name: &str, public_key: &str, os: &str, place: bool, paired_by: Option<MemberId>) -> R<Node> {
    digest(public_key, "node's key")?;
    key_free(ctx, public_key)?;
    let mut row = Node {
        vm_reach: None,
        id,
        name: name.trim().to_owned(),
        public_key: public_key.to_owned(),
        last_seen: None,
        revoked: false,
        carries: Carries::default(),
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        state: NodeState::Running,
        os: os.to_owned(),
        capacity: None,
        vm: pill_proto::VmSettings::default(),
        microvm: None,
        cua: Default::default(),
        computer_use: None,
        sandbox: None,
        placed: place,
        paired_by,
        // On: a machine the workspace pairs is open to its threads, until
        // the member turns it off (`remote::configure`).
        remote_commands: true,
        remote_commands_sent: true,
        folder_access: None,
        retention: Default::default(),
        storage: None,
        spotlight: Default::default(),
        spotlight_status: None,
        agent_managed: None,
        threads_dir: None,
        home: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    if place {
        place_for_node(ctx, &row)?;
    }
    Ok(row)
}

/// How many threads a paired machine's own place runs at once: eight, or
/// one for each of its CPUs on a bigger machine. A thread, its helpers and
/// the threads it starts run side by side; when it is full, work goes to
/// the next machine with room rather than waiting.
pub(crate) fn node_place_at_once(node: &Node) -> u32 {
    node.capacity.map_or(NODE_PLACE_AT_ONCE, |c| c.total_cpus.max(NODE_PLACE_AT_ONCE))
}

pub(crate) const NODE_PLACE_AT_ONCE: u32 = 8;

/// A machine said it has another number of CPUs: the place the hub made
/// for it, left at what it ran for the machine it said it was before
/// (`was`), runs one thread for each CPU now (eight at least). A number
/// the member set is kept.
pub(crate) fn fit_node_place(ctx: &mut Ctx, node: &Node, was: u32) -> R<()> {
    if node.sandbox.is_some() || node.revoked {
        return Ok(());
    }
    let at_once = node_place_at_once(node);
    for mut place in ctx.list::<Place>("1", &[])? {
        if place.auto_node && place.node.as_ref() == Some(&node.id) && place.at_once == was && at_once != was {
            place.at_once = at_once;
            ctx.put(&mut place)?;
            ctx.emit(EventKind::PlaceUpdated, ctx::row_ref(&place), json!({ "at_once": place.at_once, "state": place.state, "kind": place.kind, "node": node.id }));
        }
    }
    Ok(())
}

/// The place a paired machine runs threads at: made with it, away from
/// the hub, linked by its id, unless a place links it already. A place
/// matched to it by name alone (an older record's) is linked by id
/// instead. The hub's own machine, a revoked node
/// and a provider's sandbox get none: the hub's machine is one place
/// (`This machine`), and a sandbox is no machine of its own.
pub(crate) fn place_for_node(ctx: &mut Ctx, node: &Node) -> R<Option<Place>> {
    // An Agent-Managed server is no machine of the workspace's either: with
    // no place, nothing the places and the queue send ever lands on it.
    if node.revoked || node.sandbox.is_some() || node.agent_managed.is_some() {
        return Ok(None);
    }
    if ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.local_node).as_ref() == Some(&node.id) {
        return Ok(None);
    }
    if ctx.list::<Place>("1", &[])?.iter().any(|place| place.node.as_ref() == Some(&node.id)) {
        return Ok(None);
    }
    // A second machine: the hub's own is a place first, so it keeps
    // running threads beside this one.
    super::upkeep::ensure_hub_node(ctx)?;
    let places = ctx.list::<Place>("1", &[])?;
    // Any node place but the hub's named for the machine is that
    // machine's place.
    let named = places.into_iter().find(|place| {
        place.kind != PlaceKind::Hub
            && place.node.is_none()
            && place.location != Where::Here
            && place.name.trim().eq_ignore_ascii_case(node.name.trim())
    });
    if let Some(mut place) = named {
        place.node = Some(node.id.clone());
        ctx.put(&mut place)?;
        return Ok(Some(place));
    }
    let id: PlaceId = ctx.id();
    let mut row = Place {
        id,
        provider: String::new(),
        name: node.name.clone(),
        kind: PlaceKind::Node,
        location: Where::Away,
        at_once: node_place_at_once(node),
        when_full: WhenFull::Next,
        state: PlaceState::On,
        keeps_idle: None,
        updates: Updates::default(),
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        node: Some(node.id.clone()),
        region: None,
        reach: Reach::everywhere(),
        auto_node: true,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::PlaceAdded,
        ctx::row_ref(&row),
        json!({ "at_once": row.at_once, "kind": row.kind, "node": node.id }),
    );
    Ok(Some(row))
}

/// The places the hub made for a node ([`place_for_node`]), when the node
/// turns out to be no machine of its own (a provider's sandbox), is
/// revoked, or the hub's own machine's place (`keep`) takes it. A place a
/// member made, or linked by its name, is never touched. One nothing uses
/// is dropped; one in use is folded into `keep` when there is one (what
/// named it names `keep`), and otherwise left standing and answered, for
/// the caller to switch off.
pub(crate) fn drop_node_place(ctx: &mut Ctx, node: &NodeId, keep: Option<&PlaceId>) -> R<Vec<Place>> {
    let made: Vec<Place> = ctx
        .list::<Place>("1", &[])?
        .into_iter()
        .filter(|place| place.auto_node && place.node.as_ref() == Some(node) && Some(&place.id) != keep)
        .collect();
    let mut standing = Vec::new();
    for place in made {
        let id = &place.id;
        if super::place_refs::used(ctx, id)? {
            match keep {
                Some(keep) => super::place_refs::fold(ctx, id, keep)?,
                None => {
                    standing.push(place);
                    continue;
                }
            }
        }
        super::place_refs::forget(ctx, id)?;
        if ctx.remove(RowKind::Place, id.as_str())? {
            ctx.emit(EventKind::PlaceRemoved, RowRef::new(RowKind::Place, id.as_str()), json!({ "node": node, "into": keep }));
        }
    }
    Ok(standing)
}

/// Places [`drop_node_place`] left standing, switched off: nothing new is
/// sent there. A sandbox's place is unlinked from it too, so the sandbox
/// is not withheld from the runs its provider sends it, and is no longer
/// one the hub keeps for a machine: the member keeps or removes it.
pub(crate) fn switch_off_places(ctx: &mut Ctx, places: Vec<Place>, unlink: bool) -> R<()> {
    for mut place in places {
        let node = place.node.clone();
        if place.state == PlaceState::Off && !(unlink && node.is_some()) {
            continue;
        }
        place.state = PlaceState::Off;
        if unlink {
            place.node = None;
            place.auto_node = false;
        }
        ctx.put(&mut place)?;
        ctx.emit(EventKind::PlaceUpdated, ctx::row_ref(&place), json!({ "state": place.state, "node": node }));
    }
    Ok(())
}

/// A record from before paired machines had places of their own: once,
/// every paired machine (not revoked, not a provider's sandbox, not the
/// hub's own) is given its place ([`place_for_node`]).
pub(crate) fn place_paired_nodes(ctx: &mut Ctx) -> R<()> {
    let Some(workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(());
    };
    if workspace.nodes_placed {
        return Ok(());
    }
    for mut node in ctx.list::<Node>("1", &[])? {
        if node.revoked || node.sandbox.is_some() || workspace.local_node.as_ref() == Some(&node.id) {
            continue;
        }
        place_for_node(ctx, &node)?;
        if !node.placed {
            node.placed = true;
            ctx.put(&mut node)?;
        }
    }
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    workspace.nodes_placed = true;
    ctx.put(&mut workspace)?;
    Ok(())
}

/// What a screen said of itself when it paired: its system and what it
/// runs in, each at most 80 characters.
pub(crate) struct About<'a> {
    pub os: &'a str,
    pub client: &'a str,
}

fn short(text: &str) -> String {
    text.trim().chars().take(80).collect()
}

/// The machine a device may say it runs on: one of the workspace's
/// ([`Node::is_machine`]), paired and not revoked, never a provider's sandbox
/// nor a server an agent made for itself. Weighed as well before a thread's
/// ask is raised (`setting::proposal_checked`), on a machine it is told of.
pub(super) fn a_devices_machine(ctx: &Ctx, node: Option<&NodeId>) -> R<()> {
    let Some(id) = node else { return Ok(()) };
    let node: Node = ctx.need(id.as_str())?;
    if node.revoked {
        return invalid(format!("the machine {} is revoked: a device runs on one that is paired", node.name));
    }
    if node.sandbox.is_some() {
        return invalid(format!("{} is a cloud sandbox: a device runs on a machine", node.name));
    }
    if !node.is_machine() {
        return invalid(format!("{} is a server an agent manages: a device runs on a machine of the workspace's", node.name));
    }
    Ok(())
}

/// Whether a device can still be linked as `a` says, whoever says it: it is
/// there and signed in, and the machine is one a device runs on
/// ([`a_devices_machine`]). Weighed on the member's yes to a thread's ask
/// (`setting::asked_rows_seen`), where the thread is told why not: so the
/// device is never named. Whose device it is, is left to
/// [`device_set_node`], which knows who answers.
pub(crate) fn device_linkable(ctx: &Ctx, a: &DeviceSetNode) -> R<()> {
    let device: Device = ctx.need(a.device.as_str())?;
    if device.revoked {
        return invalid("the device is signed out");
    }
    a_devices_machine(ctx, a.node.as_ref())
}

/// Every device with its access that is linked to `node`, written with
/// `change`: its row moves, so every screen is sent it again as the hub lays
/// how it stands over it. Its own time is never touched here.
pub(super) fn each_linked_device(ctx: &mut Ctx, node: &NodeId, change: impl Fn(&mut Device)) -> R<()> {
    for mut device in ctx.list::<Device>("1", &[])? {
        if !device.revoked && device.node.as_ref() == Some(node) {
            device.connected = false;
            change(&mut device);
            ctx.put(&mut device)?;
        }
    }
    Ok(())
}

/// A device row, the member's own, paired with the digest of its token.
/// `node`: the machine it runs on, where it said one. `paired_by`: the device
/// that let it in, where one did ([`sent_from`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn pair_device(ctx: &mut Ctx, id: DeviceId, name: &str, public_key: &str, member: MemberId, about: About<'_>, node: Option<&NodeId>, paired_by: Option<DeviceId>) -> R<Device> {
    digest(public_key, "device's token")?;
    key_free(ctx, public_key)?;
    a_devices_machine(ctx, node)?;
    let mut row = Device {
        id,
        name: name.trim().to_owned(),
        public_key: public_key.to_owned(),
        member: Some(member),
        os: short(about.os),
        client: short(about.client),
        last_seen: None,
        connected: false,
        node: node.cloned(),
        paired_by,
        revoked: false,
        push: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    Ok(row)
}

/// The device the command came from, as the hub saw it let in: none for the
/// hub's local key, and for what came from no device.
pub(super) fn sent_from(ctx: &Ctx) -> Option<DeviceId> {
    match &ctx.shown {
        Shown::Device(device) => Some(device.clone()),
        _ => None,
    }
}

/// Whether `device` was let in by `by`, itself or through others it let in
/// ([`Device::paired_by`]). `devices` is every one, those signed out too:
/// signing out one between never hides who let in the next.
pub(super) fn let_in_by(devices: &[Device], device: &Device, by: &DeviceId) -> bool {
    let mut at = device;
    // Each was paired after the one that let it in, so this ends; the count
    // is for a record that says otherwise.
    for _ in 0..devices.len() {
        let Some(before) = &at.paired_by else { return false };
        if before == by {
            return true;
        }
        match devices.iter().find(|device| &device.id == before) {
            Some(before) => at = before,
            None => return false,
        }
    }
    false
}

/// Whether two devices are one member's, as far as is known: a device that
/// names no member (from before devices were a member's) may be anyone's, as
/// [`device_revoke`] and [`device_holds`] have it.
pub(super) fn same_member(a: Option<&MemberId>, b: Option<&MemberId>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// What the hub's notice of a new device says: that it is signed in, or
/// (`signed_out`) that it was and is no more, with nothing left to do.
fn new_device_words(ctx: &Ctx, device: &Device, signed_out: bool) -> R<String> {
    let mut said = seen_device_name(&device.name);
    let about: Vec<String> = [&device.os, &device.client].into_iter().map(|text| seen_words(text)).filter(|text| !text.is_empty()).collect();
    if !about.is_empty() {
        said = format!("{said} ({})", about.join(", "));
    }
    said.push_str(if signed_out { " signed in" } else { " is signed in" });
    if let Some(member) = device.member.as_ref().map(|id| ctx.get::<Member>(id.as_str())).transpose()?.flatten() {
        said = format!("{said} as {}", seen_words(&member.name));
    }
    let then = if signed_out { "It has since been signed out." } else { "If you don't know it, sign it out." };
    Ok(format!("A new device signed in\n\n{said}. {then}"))
}

/// Tells the member of a new device in the Inbox. Their first one has no
/// other to tell: another member's never counts.
pub(crate) fn tell_of_device(ctx: &mut Ctx, device: &Device) -> R<()> {
    if !ctx.list::<Device>("1", &[])?.iter().any(|other| !other.revoked && other.id != device.id && same_member(device.member.as_ref(), other.member.as_ref())) {
        return Ok(());
    }
    let text = new_device_words(ctx, device, false)?;
    super::ask::post_notice(ctx, None, &text, Some(format!("{NEW_DEVICE_NOTICE}{}", device.id)), None, None)?;
    Ok(())
}

/// The notice [`tell_of_device`] left of a device that is signed in no more,
/// if it is not put away yet: it stays, saying so.
pub(crate) fn new_device_signed_out(ctx: &mut Ctx, device: &Device) -> R<()> {
    if let Some(mut notice) = super::ask::hub_notice(ctx, &format!("{NEW_DEVICE_NOTICE}{}", device.id))? {
        notice.text = new_device_words(ctx, device, true)?;
        ctx.put(&mut notice)?;
    }
    Ok(())
}

pub(crate) fn node_rename(ctx: &mut Ctx, a: &NodeRename) -> R<Output> {
    ctx.owner("node.rename", "renames a machine")?;
    named(&a.name, "a node's name")?;
    let mut row: Node = ctx.need(a.node.as_str())?;
    if row.name == a.name.trim() {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    let was = std::mem::replace(&mut row.name, a.name.trim().to_owned());
    ctx.put(&mut row)?;
    // The place made for it keeps its name, unless the member named it.
    for mut place in ctx.list::<Place>("1", &[])? {
        if place.auto_node && place.node.as_ref() == Some(&row.id) && place.name == was {
            place.name = row.name.clone();
            ctx.put(&mut place)?;
        }
    }
    ctx.emit(
        EventKind::NodeRenamed,
        ctx::row_ref(&row),
        json!({ "name": row.name }),
    );
    Ok(Output::Done)
}

pub(crate) fn node_revoke(ctx: &mut Ctx, a: &OnNode) -> R<Output> {
    ctx.owner("node.revoke", "removes a machine's access")?;
    let row: Node = ctx.need(a.node.as_str())?;
    if row.revoked {
        return Ok(Output::Skipped {
            reason: "already revoked".into(),
        });
    }
    revoke(ctx, row)?;
    Ok(Output::Done)
}

/// A node's access taken away, whoever may: its turns ended by the hub, its
/// place gone or off. Every target that names it is kept, failing loudly.
pub(crate) fn revoke(ctx: &mut Ctx, mut row: Node) -> R<()> {
    row.revoked = true;
    // An Agent-Managed node's token, kept while it was (`places::prune`),
    // goes a day after it now.
    if row.agent_managed.is_some() {
        if let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
            let mut changed = false;
            for e in ws.enrollments.iter_mut().filter(|e| e.agent_managed.is_some() && !e.revoked && e.joined.iter().any(|j| j == row.id.as_str())) {
                e.revoked = true;
                changed = true;
            }
            if changed {
                ctx.put(&mut ws)?;
            }
        }
    }
    ctx.put(&mut row)?;
    // It says nothing more of the devices that ran on it.
    each_linked_device(ctx, &row.id, |device| device.node = None)?;
    // The turns it runs are ended by the hub, which is told here which they
    // are and then reports each end.
    let running: Vec<ThreadId> = ctx
        .list::<Thread>("1", &[])?
        .into_iter()
        .filter(|t| t.node.as_ref() == Some(&row.id) && t.state == ThreadState::Running)
        .map(|t| t.id)
        .collect();
    ctx.emit(
        EventKind::NodeRevoked,
        ctx::row_ref(&row),
        json!({ "running": running }),
    );
    // The place the hub made for it goes, or is switched off while
    // anything still names it: no thread is sent to a revoked machine.
    let standing = drop_node_place(ctx, &row.id, None)?;
    switch_off_places(ctx, standing, false)?;
    for mut place in ctx.list::<Place>("1", &[])? {
        if place.node.as_ref() == Some(&row.id) && place.state != PlaceState::Off && place.kind.takes_threads() {
            place.state = PlaceState::Off;
            ctx.put(&mut place)?;
            ctx.emit(EventKind::PlaceUpdated, ctx::row_ref(&place), json!({ "state": place.state, "node": row.id }));
        }
    }
    // Every target that names it (it, or its Isolated VM) is kept as it is
    // (`targets`, "Targets gone"): what would run there is refused with the
    // reason until the member chooses another, never moved by itself.
    // Standing approvals for remote commands on it go with it.
    super::rule::remove_remote_rules_for_node(ctx, &row.id)?;
    Ok(())
}

pub(crate) fn device_pair(ctx: &mut Ctx, a: &DevicePair) -> R<Output> {
    let member = ctx.member("device.pair")?;
    named(&a.name, "a device's name")?;
    digest(&a.public_key, "device's token")?;
    let id: DeviceId = ctx.new_id(RowKind::Device, &a.id)?;
    let by = sent_from(ctx);
    let row = pair_device(ctx, id, &a.name, &a.public_key, member.clone(), About { os: "", client: "" }, a.node.as_ref(), by)?;
    ctx.emit(
        EventKind::DevicePaired,
        ctx::row_ref(&row),
        json!({ "name": row.name, "member": member }),
    );
    tell_of_device(ctx, &row)?;
    Ok(created(&row))
}

pub(crate) fn device_rename(ctx: &mut Ctx, a: &DeviceRename) -> R<Output> {
    let member = ctx.member("device.rename")?;
    named(&a.name, "a device's name")?;
    let mut row: Device = ctx.need(a.device.as_str())?;
    // Their own, an owner's any; one that names no member (from before
    // devices were a member's), any member's, as [`device_revoke`] has it.
    if row.member.as_ref().is_some_and(|of| of != &member) && ctx.owner("device.rename", "renames another member's device").is_err() {
        return not_allowed(format!("{} is another member's device: only they, or an owner, rename it", row.name));
    }
    if row.name == a.name.trim() {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    row.name = a.name.trim().to_owned();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::DeviceRenamed,
        ctx::row_ref(&row),
        json!({ "name": row.name }),
    );
    Ok(Output::Done)
}

/// Says which machine a device runs on, or none. A member says it of their
/// own devices, and of one that names no member; the owner of any.
pub(crate) fn device_set_node(ctx: &mut Ctx, a: &DeviceSetNode) -> R<Output> {
    let member = ctx.member("device.set_node")?;
    let mut row: Device = ctx.need(a.device.as_str())?;
    if row.member.as_ref().is_some_and(|of| of != &member) && !super::places::is_owner(ctx, &member)? {
        return not_allowed(format!("{} is another member's device: only they or the owner say which machine it runs on", row.name));
    }
    if row.revoked {
        return invalid(format!("{} is signed out", row.name));
    }
    a_devices_machine(ctx, a.node.as_ref())?;
    if row.node == a.node {
        return Ok(Output::Skipped { reason: "it is already so".into() });
    }
    row.node = a.node.clone();
    // Laid over the row by the hub as it is read, and never kept.
    row.connected = false;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::DeviceNodeSet, ctx::row_ref(&row), json!({ "node": row.node }));
    Ok(Output::Done)
}

/// A device was connected at `a.at`: when it was last seen moves on, never
/// back. Its event says only that the row moved: the workspace's revision,
/// which every screen is sent changes by, moves with an event alone.
pub(crate) fn hub_device_seen(ctx: &mut Ctx, a: &DeviceSeen) -> R<Output> {
    let Some(mut row) = ctx.get::<Device>(a.device.as_str())?.filter(|row| !row.revoked) else {
        return Ok(Output::Skipped { reason: "it is no device signed in".into() });
    };
    let next = row.last_seen.map_or(a.at, |prev| prev.max(a.at));
    if !a.force && row.last_seen == Some(next) {
        return Ok(Output::Skipped { reason: "it was seen then, or later, already".into() });
    }
    row.last_seen = Some(next);
    // Laid over the row by the hub as it is read, and never kept.
    row.connected = false;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::DeviceSeen, ctx::row_ref(&row), json!({}));
    Ok(Output::Done)
}

/// A machine was connected at `a.at`: when it was last seen moves on, never
/// back. As it connects or leaves (`a.force`) every device linked to it is
/// written too, its own time as it was: screens are sent a device's row only
/// when it moves, and the hub tells each by its machine as well.
pub(crate) fn hub_node_seen(ctx: &mut Ctx, a: &NodeSeen) -> R<Output> {
    let Some(mut row) = ctx.get::<Node>(a.node.as_str())?.filter(Node::is_machine) else {
        return Ok(Output::Skipped { reason: "it is no machine paired".into() });
    };
    let next = row.last_seen.map_or(a.at, |prev| prev.max(a.at));
    if !a.force && row.last_seen == Some(next) {
        return Ok(Output::Skipped { reason: "it was seen then, or later, already".into() });
    }
    row.last_seen = Some(next);
    ctx.put(&mut row)?;
    if a.force {
        each_linked_device(ctx, &row.id, |_| {})?;
    }
    ctx.emit(EventKind::NodeSeen, ctx::row_ref(&row), json!({}));
    Ok(Output::Done)
}

/// Whether a device among `devices` stands for the workspace: one with its
/// access that is an owner's, or nobody's (from before devices were a
/// member's), or `caller`'s own where one is given. While one does, what
/// lets something in is done from a paired device: the hub's local key
/// alone is refused it (`pill-hub`'s `socket`). An owner's stands for every
/// member, since the local key says which member it speaks as; a
/// reviewer's for them alone.
pub fn device_holds(devices: &[Device], members: &[Member], caller: Option<&MemberId>) -> bool {
    let owner = |id: &MemberId| members.iter().any(|row| &row.id == id && row.role == MemberRole::Owner && !row.revoked);
    devices.iter().any(|device| !device.revoked && device.member.as_ref().is_none_or(|of| Some(of) == caller || owner(of)))
}

/// [`device_holds`], by the devices as they are in this change.
pub(crate) fn held_by_a_device(ctx: &Ctx, caller: Option<&MemberId>) -> R<bool> {
    Ok(device_holds(&ctx.list::<Device>("1", &[])?, &ctx.list::<Member>("1", &[])?, caller))
}

/// Whether `command`s together would revoke the last device that stands
/// for the workspace, or for `caller` ([`device_holds`]): the hub would then pair the next
/// one for whoever holds its local key, as at its first launch. That is
/// the owner's own to say, from a device: never done on his word by a
/// thread, which a message sent with the local key could have asked
/// (`setting::directed_allows`), nor answered by his assistant thread
/// (`ask::assistant_may_answer`). Each asks early, to say so; what holds is
/// asked as the device is revoked ([`device_revoke`]).
pub(crate) fn revokes_last_device<'a>(ctx: &Ctx, commands: impl Iterator<Item = &'a Command>, caller: Option<&MemberId>) -> R<bool> {
    let going: Vec<&DeviceId> = commands
        .filter_map(|command| match command {
            Command::DeviceRevoke(on) => Some(&on.device),
            _ => None,
        })
        .collect();
    if going.is_empty() {
        return Ok(false);
    }
    let members = ctx.list::<Member>("1", &[])?;
    let mut devices = ctx.list::<Device>("1", &[])?;
    if !device_holds(&devices, &members, caller) {
        return Ok(false);
    }
    devices.retain(|device| !going.contains(&&device.id));
    Ok(!device_holds(&devices, &members, caller))
}

/// Why the last device is not revoked for one who is not signed in on it.
pub const LAST_DEVICE_REFUSED: &str = "a device is already paired with this hub, and this is the last one: it is signed out in Pill, on that device. If it is lost, stop the hub and run `pill-hub reset-devices` on its machine";

/// Why what a device sent just before it was revoked is refused.
pub(super) const NO_ACCESS_NOW: &str = "the device that sent this no longer has access";

/// The ask and its part whose yes the hub finishes now
/// (`setting-approved:<ask>:<part>`).
fn of_an_ask<'a>(ctx: &'a Ctx) -> Option<(&'a str, &'a str)> {
    let Cause::Command { id } = &ctx.cause else { return None };
    id.strip_prefix("setting-approved:")?.rsplit_once(':')
}

/// Whether the revoke done now is on another's word than a signed-in
/// device's: the hub's local key alone, a thread's turn on the member's
/// direct word, or a yes his assistant thread gave for him, however long
/// ago (the hub finishes it as `setting-approved:<ask>:<part>`).
fn on_anothers_word(ctx: &Ctx) -> R<bool> {
    if ctx.local_key || ctx.directed.is_some() {
        return Ok(true);
    }
    let Some((ask, part)) = of_an_ask(ctx) else { return Ok(false) };
    let given = ctx.get::<Ask>(ask)?.and_then(|ask| ask.part(part).and_then(|part| part.answer.clone()));
    // One that is gone, or answered no more, says nobody's yes: not the
    // owner's.
    Ok(given.is_none_or(|given| super::ask::members_own(&given).is_none()))
}

/// A member revokes their own devices; a device that names no member (from
/// before devices were a member's) any member may revoke. The last that
/// stands for the workspace is revoked only from a device
/// ([`on_anothers_word`]), weighed here in the change itself: of two revokes
/// at once, by whatever ways they came, the second finds the first done.
///
/// The hub's notice of the device goes with it only for one who could have
/// put that notice away (`ask::device_notice_refused`). Signed out by itself, by
/// one paired since, or on another's word, the notice stays, saying so: else
/// a program that got in could pair a device, act from it and sign it out
/// again, and the member would never have been told. So does it on a yes given
/// in an ask, whichever device it was given from: another wrote that change,
/// and a yes finished as the hub starts again no longer says which.
pub(crate) fn device_revoke(ctx: &mut Ctx, a: &OnDevice) -> R<Output> {
    let member = ctx.member("device.revoke")?;
    let mut row: Device = ctx.need(a.device.as_str())?;
    if row.member.as_ref().is_some_and(|of| of != &member) {
        return not_allowed(format!("{} is another member's device: only they revoke it", row.name));
    }
    if row.revoked {
        return Ok(Output::Skipped {
            reason: "already revoked".into(),
        });
    }
    // Sent by a device just before it was revoked itself.
    if let Shown::Device(sender) = &ctx.shown {
        if ctx.get::<Device>(sender.as_str())?.is_none_or(|sender| sender.revoked) {
            return not_allowed(NO_ACCESS_NOW);
        }
    }
    let anothers = on_anothers_word(ctx)?;
    if anothers && revokes_last_device(ctx, std::iter::once(&Command::DeviceRevoke(a.clone())), Some(&member))? {
        return not_allowed(LAST_DEVICE_REFUSED);
    }
    // Weighed while the device still has its access: it may be the sender.
    let key = format!("{NEW_DEVICE_NOTICE}{}", row.id);
    let told = super::ask::hub_notice(ctx, &key)?;
    let kept = match &told {
        Some(notice) => anothers || of_an_ask(ctx).is_some() || super::ask::device_notice_refused(ctx, notice)?.is_some(),
        None => false,
    };
    row.revoked = true;
    ctx.put(&mut row)?;
    ctx.emit_shown(EventKind::DeviceRevoked, ctx::row_ref(&row), json!({}));
    match told {
        Some(_) if kept => new_device_signed_out(ctx, &row)?,
        Some(_) => super::ask::withdraw_hub_notice(ctx, key, "the device was signed out")?,
        None => {}
    }
    Ok(Output::Done)
}
