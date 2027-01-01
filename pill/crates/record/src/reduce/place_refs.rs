//! Every row that names a place, in one list: what names a place the hub
//! made for a paired machine keeps it (`used`), and what names it names
//! another place on the same machine when it is folded (`fold`). A row
//! type that names a place and is missing here would be left naming a
//! place that is gone.

use pill_proto::assistant::{Preapproval, RunsAt};
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, Ctx, Stored, R};
use crate::hub;

/// A row type, each of the places it names, mutably.
trait NamesPlaces: Stored + Sized {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId));
    /// After a fold: a place named twice is named once.
    fn tidy(&mut self) {}
    /// The place is removed: each mention of it goes, to nothing. Whether
    /// anything changed. What a place.remove refuses for (`blocked`) never
    /// gets here.
    fn let_go(&mut self, id: &PlaceId) -> bool;
    fn save(mut self, ctx: &mut Ctx) -> R<()> {
        ctx.put(&mut self)
    }
}

fn runs_at(at: &mut RunsAt, f: &mut dyn FnMut(&mut PlaceId)) {
    if let RunsAt::Place(place) = at {
        f(place);
    }
}

fn wait_on(on: &mut WaitOn, f: &mut dyn FnMut(&mut PlaceId)) {
    match on {
        WaitOn::Capacity { of: Capacity::Place { place } } | WaitOn::Needs { of: Needs::Place { place } } => f(place),
        _ => {}
    }
}

fn held(held: &mut Option<RunHeld>, f: &mut dyn FnMut(&mut PlaceId)) {
    for on in held.iter_mut().flat_map(|h| h.on.iter_mut()) {
        wait_on(on, f);
    }
}

fn dedupe(places: &mut Vec<PlaceId>) {
    let mut seen = std::collections::BTreeSet::new();
    places.retain(|p| seen.insert(p.clone()));
}

fn tidy_switches(switches: &mut Vec<PlaceSwitch>) {
    let mut out: Vec<PlaceSwitch> = Vec::new();
    for switch in std::mem::take(switches) {
        match out.iter_mut().find(|s| s.place == switch.place) {
            Some(have) => have.on |= switch.on,
            None => out.push(switch),
        }
    }
    *switches = out;
}

/// An optional place that is `id` is cleared.
fn clear(at: &mut Option<PlaceId>, id: &PlaceId) -> bool {
    let hit = at.as_ref() == Some(id);
    if hit {
        *at = None;
    }
    hit
}

/// Where-it-runs that is the place `id` is cleared: the safest target is
/// chosen again when it runs.
fn clear_runs_at(at: &mut Option<RunsAt>, id: &PlaceId) -> bool {
    let hit = matches!(at, Some(RunsAt::Place(p)) if p == id);
    if hit {
        *at = None;
    }
    hit
}

fn names_wait(on: &WaitOn, id: &PlaceId) -> bool {
    matches!(on, WaitOn::Capacity { of: Capacity::Place { place } } | WaitOn::Needs { of: Needs::Place { place } } if place == id)
}

fn drop_held(held: &mut Option<RunHeld>, id: &PlaceId) -> bool {
    let Some(h) = held.as_mut() else { return false };
    let before = h.on.len();
    h.on.retain(|on| !names_wait(on, id));
    h.on.len() != before
}

impl NamesPlaces for Thread {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.place.iter_mut().for_each(&mut *f);
        self.pinned_place.iter_mut().for_each(&mut *f);
        if let Some(at) = &mut self.runs_at {
            runs_at(at, f);
        }
        for message in &mut self.queued {
            for att in &mut message.attachments {
                if let Some(at) = &mut att.runs_at {
                    runs_at(at, f);
                }
            }
        }
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        let mut changed = clear(&mut self.place, id);
        changed |= clear(&mut self.pinned_place, id);
        changed |= clear_runs_at(&mut self.runs_at, id);
        for message in &mut self.queued {
            for att in &mut message.attachments {
                changed |= clear_runs_at(&mut att.runs_at, id);
            }
        }
        changed
    }
}

impl NamesPlaces for Role {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.may_use.places.iter_mut().for_each(f);
    }
    fn tidy(&mut self) {
        dedupe(&mut self.may_use.places);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        let before = self.may_use.places.len();
        self.may_use.places.retain(|p| p != id);
        self.may_use.places.len() != before
    }
}

impl NamesPlaces for Project {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.settings.task_places.iter_mut().chain(self.settings.job_places.iter_mut()).for_each(|s| f(&mut s.place));
    }
    /// One switch for a place, on if either was, in each list.
    fn tidy(&mut self) {
        tidy_switches(&mut self.settings.task_places);
        tidy_switches(&mut self.settings.job_places);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        let before = self.settings.task_places.len() + self.settings.job_places.len();
        self.settings.task_places.retain(|s| &s.place != id);
        self.settings.job_places.retain(|s| &s.place != id);
        self.settings.task_places.len() + self.settings.job_places.len() != before
    }
}

impl NamesPlaces for QueueEntry {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        if let Capacity::Place { place } = &mut self.waits_for {
            f(place);
        }
        self.stranded.iter_mut().for_each(f);
    }
    /// Refused for (`blocked`): work queued for it waits for it.
    fn let_go(&mut self, _: &PlaceId) -> bool {
        false
    }
}

impl NamesPlaces for Contact {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.place.iter_mut().for_each(&mut *f);
        if let Some(at) = self.access.as_mut().and_then(|a| a.runs_at.as_mut()) {
            runs_at(at, f);
        }
    }
    /// Where their assistant runs is refused for (`blocked`); the place
    /// their threads were last at goes.
    fn let_go(&mut self, id: &PlaceId) -> bool {
        clear(&mut self.place, id)
    }
}

impl NamesPlaces for Item {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.place.iter_mut().for_each(&mut *f);
        for wait in &mut self.waits_on {
            wait_on(&mut wait.on, f);
        }
    }
    /// Its waits are indexed: they move with it.
    fn save(mut self, ctx: &mut Ctx) -> R<()> {
        ctx.put_item(&mut self)
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        let mut changed = clear(&mut self.place, id);
        let before = self.waits_on.len();
        self.waits_on.retain(|w| !names_wait(&w.on, id));
        changed |= self.waits_on.len() != before;
        changed
    }
}

/// The places a routine's programs are pinned to: its watcher's, its
/// gate's and its script's.
fn script_places(row: &mut Routine, f: &mut dyn FnMut(&mut PlaceId)) {
    let mut on = |runs_on: &mut RoutineRunsOn| {
        if let RoutineRunsOn::Place { place } = runs_on {
            f(place);
        }
    };
    if let RoutineWhen::Watch(watch) = &mut row.when {
        on(&mut watch.runs_on);
    }
    if let Some(gate) = &mut row.gate {
        on(&mut gate.runs_on);
    }
    if let RoutineDoes::Script { runs_on, .. } = &mut row.does {
        on(runs_on);
    }
}

impl NamesPlaces for Routine {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        script_places(self, f);
        self.settings.place.iter_mut().for_each(&mut *f);
        for wait in &mut self.waits_on {
            wait_on(&mut wait.on, f);
        }
        held(&mut self.held, f);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        let mut changed = clear(&mut self.settings.place, id);
        let before = self.waits_on.len();
        self.waits_on.retain(|w| !names_wait(&w.on, id));
        changed |= self.waits_on.len() != before;
        changed |= drop_held(&mut self.held, id);
        // A program pinned to a place that went (its machine revoked: a
        // place the member removes is refused while one is pinned there)
        // never runs elsewhere unasked: it stays pinned there, never widened
        // to wherever its project runs, and the routine turns off. Turning
        // it on again is refused until the member pins it somewhere that
        // serves its work (`routine::placements_serve`).
        let mut pinned = false;
        script_places(self, &mut |place| pinned |= place == id);
        if pinned && matches!(self.state, RoutineState::On | RoutineState::Test) {
            self.state = RoutineState::Off;
            self.next_at = None;
            self.pending = None;
            changed = true;
        }
        changed
    }
}

impl NamesPlaces for Run {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        held(&mut self.held, f);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        drop_held(&mut self.held, id)
    }
}

impl NamesPlaces for Job {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.place.iter_mut().for_each(f);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        clear(&mut self.place, id)
    }
}

impl NamesPlaces for Channel {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.place.iter_mut().for_each(f);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        clear(&mut self.place, id)
    }
}

impl NamesPlaces for ChannelRule {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        self.place.iter_mut().for_each(f);
    }
    fn let_go(&mut self, id: &PlaceId) -> bool {
        clear(&mut self.place, id)
    }
}

impl NamesPlaces for Preapproval {
    fn places(&mut self, f: &mut dyn FnMut(&mut PlaceId)) {
        runs_at(&mut self.runs_at, f);
    }
    /// A waiting one is refused for (`blocked`); one used or revoked
    /// keeps where it sent work, as history.
    fn let_go(&mut self, _: &PlaceId) -> bool {
        false
    }
}

fn names<T: NamesPlaces>(ctx: &Ctx, id: &PlaceId) -> R<bool> {
    for mut row in ctx.list::<T>("1", &[])? {
        let mut hit = false;
        row.places(&mut |p| hit |= &*p == id);
        if hit {
            return Ok(true);
        }
    }
    Ok(false)
}

fn rename<T: NamesPlaces>(ctx: &mut Ctx, from: &PlaceId, into: &PlaceId) -> R<()> {
    for mut row in ctx.list::<T>("1", &[])? {
        let mut changed = false;
        row.places(&mut |p| {
            if &*p == from {
                *p = into.clone();
                changed = true;
            }
        });
        if changed {
            row.tidy();
            row.save(ctx)?;
        }
    }
    Ok(())
}

/// Whether any row names the place: a thread at it, pinned to it or with
/// files kept there, a role that may use it, a project that offers it for
/// tasks or jobs,
/// work queued or waiting for it, a contact, a task, a routine, a job, a
/// channel or a channel rule that runs there, a preapproval that sends
/// work there.
pub(crate) fn used(ctx: &Ctx, id: &PlaceId) -> R<bool> {
    Ok(names::<Thread>(ctx, id)?
        || names::<Role>(ctx, id)?
        || names::<Project>(ctx, id)?
        || names::<QueueEntry>(ctx, id)?
        || names::<Contact>(ctx, id)?
        || names::<Item>(ctx, id)?
        || names::<Routine>(ctx, id)?
        || names::<Run>(ctx, id)?
        || names::<Job>(ctx, id)?
        || names::<Channel>(ctx, id)?
        || names::<ChannelRule>(ctx, id)?
        || names::<Preapproval>(ctx, id)?)
}

/// Every row that names `from` names `into` instead. Both run on the same
/// machine. The health kept of `from` goes with it.
pub(crate) fn fold(ctx: &mut Ctx, from: &PlaceId, into: &PlaceId) -> R<()> {
    rename::<Thread>(ctx, from, into)?;
    rename::<Role>(ctx, from, into)?;
    rename::<Project>(ctx, from, into)?;
    rename::<QueueEntry>(ctx, from, into)?;
    rename::<Contact>(ctx, from, into)?;
    rename::<Item>(ctx, from, into)?;
    rename::<Routine>(ctx, from, into)?;
    rename::<Run>(ctx, from, into)?;
    rename::<Job>(ctx, from, into)?;
    rename::<Channel>(ctx, from, into)?;
    rename::<ChannelRule>(ctx, from, into)?;
    rename::<Preapproval>(ctx, from, into)?;
    forget(ctx, from)
}

/// A place that goes: its health goes with it, as `place.remove` does.
pub(crate) fn forget(ctx: &mut Ctx, id: &PlaceId) -> R<()> {
    super::wait::forget(ctx, &Needs::Place { place: id.clone() })
}

fn release_all<T: NamesPlaces>(ctx: &mut Ctx, id: &PlaceId) -> R<()> {
    for mut row in ctx.list::<T>("1", &[])? {
        if row.let_go(id) {
            row.save(ctx)?;
        }
    }
    Ok(())
}

/// [`release_all`] of the items. An open wait for room at the place ends
/// with it, as one taken off by hand does (`wait::remove`): said, and the
/// note the item was held with goes if nothing else holds it back
/// ([`hub::drop_outlived_note`]). What an owed item needs of the place is
/// refused for before this (`wait::not_needed`).
fn release_items(ctx: &mut Ctx, id: &PlaceId) -> R<()> {
    for mut row in ctx.list::<Item>("1", &[])? {
        let ended: Vec<WaitOn> = row.open_waits().map(|w| &w.on).filter(|on| names_wait(on, id) && !matches!(on, WaitOn::Needs { .. })).cloned().collect();
        if !row.let_go(id) {
            continue;
        }
        if !ended.is_empty() {
            hub::drop_outlived_note(ctx, &mut row, true)?;
        }
        ctx.put_item(&mut row)?;
        if !row.state.owed() {
            continue;
        }
        for on in ended {
            ctx.emit(
                EventKind::WaitRemoved,
                ctx::row_ref(&row),
                json!({ "waiter": { "kind": "item", "item": row.id }, "on": on, "why": "the place it waited for room at was removed" }),
            );
        }
    }
    Ok(())
}

/// What keeps a member from removing a place by hand, in words: a role
/// that may use it, threads queued for room there, a contact whose
/// assistant runs there, a preapproval still waiting to send work there.
/// Each needs a choice of where instead. Running threads and open work
/// that needs it are refused for by `place.remove` itself.
pub(crate) fn blocked(ctx: &Ctx, id: &PlaceId) -> R<Vec<String>> {
    let mut out = Vec::new();
    let mut roles: Vec<String> = ctx.list::<Role>("1", &[])?.into_iter().filter(|r| r.may_use.places.contains(id)).map(|r| format!("the role `{}`", r.name)).collect();
    roles.sort();
    out.extend(roles);
    let queued = ctx.list::<QueueEntry>("1", &[])?.into_iter().filter(|e| e.stranded.contains(id) || matches!(&e.waits_for, Capacity::Place { place } if place == id)).count();
    if queued > 0 {
        out.push(format!("{queued} queued threads waiting for room there"));
    }
    for contact in ctx.list::<Contact>("1", &[])? {
        if matches!(contact.access.as_ref().and_then(|a| a.runs_at.as_ref()), Some(RunsAt::Place(p)) if p == id) {
            out.push(format!("the contact {}'s assistant", contact.name_for(&ctx.actor)));
        }
    }
    let waiting = ctx.list::<Preapproval>("1", &[])?.into_iter().filter(|p| p.state == pill_proto::assistant::PreapprovalState::Waiting && matches!(&p.runs_at, RunsAt::Place(at) if at == id)).count();
    if waiting > 0 {
        out.push(format!("{waiting} preapprovals waiting to send work there"));
    }
    // A routine's program pinned there is never moved elsewhere unasked:
    // the routine is changed first.
    let mut pinned: Vec<String> = Vec::new();
    for mut routine in ctx.list::<Routine>("1", &[])? {
        let mut here = false;
        script_places(&mut routine, &mut |place| here |= place == id);
        if here {
            pinned.push(format!("the routine `{}`'s script", routine.name));
        }
    }
    pinned.sort();
    out.extend(pinned);
    Ok(out)
}

/// A place the member removed by hand: every row that still names it lets
/// go of it (`let_go`), so none names a place that is gone, and its health
/// goes too. What `blocked` lists is refused before this.
pub(crate) fn release(ctx: &mut Ctx, id: &PlaceId) -> R<()> {
    release_all::<Thread>(ctx, id)?;
    release_all::<Role>(ctx, id)?;
    release_all::<Project>(ctx, id)?;
    release_all::<QueueEntry>(ctx, id)?;
    release_all::<Contact>(ctx, id)?;
    release_items(ctx, id)?;
    release_all::<Routine>(ctx, id)?;
    release_all::<Run>(ctx, id)?;
    release_all::<Job>(ctx, id)?;
    release_all::<Channel>(ctx, id)?;
    release_all::<ChannelRule>(ctx, id)?;
    release_all::<Preapproval>(ctx, id)?;
    forget(ctx, id)
}
