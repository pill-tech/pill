//! Where a thread may run when the machine its place names is away. Only a
//! place the hub made for a machine is left this way, and only for another
//! place the thread could have been put at in the first place: one its
//! project offers (when it offers any), its role may use, and whose reach
//! covers it, on a machine that is paired, on, and no provider's sandbox.
//! Nothing here escapes what decides where a thread starts
//! (`hub::start_among`).

use pill_proto::*;
use rusqlite::Connection;

use crate::ctx::{self, R};
use crate::registry::Look;

/// The places, with their nodes, a thread may run at instead of its own,
/// each list in id order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fallbacks {
    /// Those with room now.
    pub room: Vec<(PlaceId, NodeId)>,
    /// Those that run as many as they may: one takes it once a turn there
    /// ends.
    pub full: Vec<(PlaceId, NodeId)>,
}

/// Whether `thread`, let in at `at`, may run at another place while that one's
/// machine is away. Not one kept where it is: pinned, run for a contact other
/// than the owner, sent to a target of its own, or at a place not made for a
/// machine as it was paired (`Place::auto_node`): a member's, or the hub's own
/// machine's.
/// The walls read where it lands by this too (`reduce::remote::lands`).
pub(crate) fn may_leave(thread: &Thread, at: &Place) -> bool {
    at.auto_node && thread.pinned_place.is_none() && thread.runs_at.is_none() && thread.assistant.as_ref().is_none_or(|session| session.contact_tier == Tier::Owner)
}

/// Those of `places` a thread of `project` in `role` is put at when nothing
/// names one, by the work it is (`reaching`), in id order: its project's places
/// for threads, when it offers any that reach it, else every place that does;
/// of those, its role's, where that names any. Whether a place, or its machine,
/// takes work now is the caller's to ask: [`fallbacks`] does, the walls do not
/// (`reduce::remote::Fleet::may_take`).
pub(crate) fn offered<'a>(places: &'a [Place], reaching: &Reaching, project: Option<&Project>, role: Option<&Role>) -> Vec<&'a Place> {
    let mut covering: Vec<&Place> = places.iter().filter(|p| p.kind.takes_threads() && reaching.covers(&p.reach)).collect();
    covering.sort_by(|a, b| a.id.cmp(&b.id));
    let listed: Vec<&PlaceId> = project
        .into_iter()
        .flat_map(|p| p.settings.task_places.iter())
        .filter(|s| s.on && covering.iter().any(|c| c.id == s.place))
        .map(|s| &s.place)
        .collect();
    if !listed.is_empty() {
        covering.retain(|p| listed.contains(&&p.id));
    }
    if let Some(places) = crate::may::confined_to(role) {
        covering.retain(|p| places.contains(&p.id));
    }
    covering
}

/// Where a thread may run instead of at its own place: nowhere for one that
/// may not leave it ([`may_leave`]).
pub(crate) fn fallbacks(conn: &Connection, thread: &Thread) -> R<Fallbacks> {
    let Some(at) = &thread.place else { return Ok(Fallbacks::default()) };
    if !ctx::get::<Place>(conn, at.as_str())?.is_some_and(|p| may_leave(thread, &p)) {
        return Ok(Fallbacks::default());
    }
    let reaching = reaching_of(thread, &Look(conn))?;
    let role = match &thread.role {
        Some(id) => ctx::get::<Role>(conn, id.as_str())?,
        None => None,
    };
    let project = match &thread.project {
        Some(id) => ctx::get::<Project>(conn, id.as_str())?,
        None => None,
    };
    // As when it was first placed.
    let places = ctx::list::<Place>(conn, "1", &[])?;
    // A top-level assistant main thread takes a place whatever its room, as
    // it would have started there (`hub::start_among`).
    // A thread in a project is never one, and reads nothing more for it.
    let exempt = thread.project.is_none() && crate::hub::is_assistant_main_thread(thread, crate::hub::owners_assistant_in(conn)?.as_ref());
    let mut out = Fallbacks::default();
    for place in offered(&places, &reaching, project.as_ref(), role.as_ref()) {
        if &place.id == at || place.state == PlaceState::Off {
            continue;
        }
        let Some(node) = place.node.clone() else { continue };
        let usable = ctx::get::<Node>(conn, node.as_str())?.is_some_and(|n| !n.revoked && n.sandbox.is_none() && n.state.takes_work());
        // Full, it takes no more than it would have: counted as
        // `hub::start_among` counts it, assistant main threads taking none.
        if !usable {
            continue;
        }
        if exempt || crate::hub::running_on_place_in(conn, &place.id)? < place.at_once as i64 {
            out.room.push((place.id.clone(), node));
        } else {
            out.full.push((place.id.clone(), node));
        }
    }
    Ok(out)
}
