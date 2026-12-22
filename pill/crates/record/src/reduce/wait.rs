//! One kind of wait, on anything, and the health of what work needs.
//!
//! An item or a routine waits on an item (here or in another project), a
//! time, an event, room, a hold, or on something it needs: a place, an
//! account or a connection. A wait on what it needs stands. It is open
//! while that is down or signed out, and resolved while it is up, so work
//! is held each time it goes down and moves on each time it recovers.
//!
//! The hub reports health with `hub.health_checked`. Down and signed out
//! hold the work; degraded holds nothing but shows. A recovery takes two
//! good checks in a row.

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, Ctx, R};
use crate::hub;

/// How what work needs is doing. With no health row, it is good.
pub(crate) fn health(ctx: &Ctx, needs: &Needs) -> R<Option<Health>> {
    ctx.get::<Health>(&needs.key())
}

/// Checks that what is needed is in the record.
fn exists(ctx: &Ctx, needs: &Needs) -> R<()> {
    match needs {
        Needs::Place { place } => {
            ctx.need::<Place>(place.as_str())?;
        }
        Needs::Account { account } => {
            ctx.need::<Account>(account)?;
        }
        Needs::Connection { connection } => {
            ctx.need::<Connection>(connection.as_str())?;
        }
        Needs::GitAccount { git_account } => {
            ctx.need::<GitAccount>(git_account.as_str())?;
        }
        Needs::Channel { channel } => {
            ctx.need::<Channel>(channel)?;
        }
        Needs::Provider { provider } => {
            ctx.need::<Provider>(provider)?;
        }
    }
    Ok(())
}

/// When still waiting means stuck: the project's silence timeout after
/// the wait opened. Empty: the hub's own.
fn stuck_after(ctx: &Ctx, project: Option<&ProjectId>, since: Millis) -> R<Option<Millis>> {
    let project = match project {
        Some(project) => ctx.get::<Project>(project.as_str())?,
        None => None,
    };
    Ok(stuck_if_silent(project.as_ref(), None).map(|minutes| since + minutes as Millis * 60_000))
}

/// A wait on what work needs, open if it is down now.
pub(crate) fn needs_wait(
    ctx: &Ctx,
    needs: &Needs,
    why: &str,
    project: Option<&ProjectId>,
    stuck: Option<Millis>,
) -> R<Wait> {
    exists(ctx, needs)?;
    super::scope::needs_in_scope(ctx, needs, project)?;
    let now = ctx.now;
    let mut wait = Wait {
        on: WaitOn::Needs { of: needs.clone() },
        why: why.trim().to_owned(),
        since: None,
        stuck_after: stuck,
        last_looked: None,
        failed_looks: 0,
        resolved: None,
        when: None,
        on_skip: OnSkip::Satisfy,
    };
    match health(ctx, needs)? {
        // Down since before the wait was set: stuck counts from then.
        Some(h) if h.state.blocks() => {
            wait.since = Some(h.since);
            if wait.stuck_after.is_none() {
                wait.stuck_after = stuck_after(ctx, project, h.since)?;
            }
        }
        _ => {
            wait.resolved = Some(Resolved {
                at: now,
                how: "up".into(),
                rev: Some(ctx.rev),
            });
        }
    }
    Ok(wait)
}

fn waiter_ref(waiter: &Waiter) -> serde_json::Value {
    json!(waiter)
}

pub(crate) fn add(ctx: &mut Ctx, a: &WaitAdd) -> R<Output> {
    match &a.waiter {
        Waiter::Item { item } => {
            let mut row: Item = ctx.need(item.as_str())?;
            if !row.state.owed() {
                return conflict(format!("the item is {}", row.state.as_str()));
            }
            super::item::own_project(ctx, &row, "sets waits on")?;
            // As `item.wait` and `wait.remove`: a rival Hive thread never
            // adds a wait to an item another is placing mid-turn.
            super::item::check_placing(ctx, &row)?;
            let held = match &a.on {
                WaitOn::Needs { .. } => row.waits_on.iter().any(|w| w.on == a.on),
                _ => row.open_waits().any(|w| w.on == a.on),
            };
            if held {
                // Waiting on an item already: what was left undecided
                // between the two is settled as a queue all the same.
                if let WaitOn::Item { item: target } = &a.on {
                    super::item::settle_queued_overlaps(ctx, &row.id, target)?;
                }
                return Ok(Output::Skipped {
                    reason: "it already waits on that".into(),
                });
            }
            // On `ask.answered:<ask>`: an ask whose answer reaches the item,
            // and fired at once below when it is answered already.
            let answered = match &a.on {
                WaitOn::Event { pattern } => hub::ask_answered_on_set(
                    ctx,
                    pattern,
                    &WakeTarget::Item {
                        item: row.id.clone(),
                    },
                )?,
                _ => None,
            };
            // On `job.ended:<job>` alike: a job whose end reaches the item.
            let ended = match &a.on {
                WaitOn::Event { pattern } => hub::job_ended_on_set(
                    ctx,
                    pattern,
                    &WakeTarget::Item {
                        item: row.id.clone(),
                    },
                )?,
                _ => None,
            };
            // On `item.closed:<item>` alike: an item whose close reaches it.
            let closed = match &a.on {
                WaitOn::Event { pattern } => hub::item_closed_on_set(
                    ctx,
                    pattern,
                    &WakeTarget::Item {
                        item: row.id.clone(),
                    },
                )?,
                _ => None,
            };
            if super::item::needed_place_ok(ctx, &row, &a.on)? {
                super::item::item_placed_by_caller(ctx, &mut row);
            }
            let mut wait = super::item::new_wait(
                ctx,
                Some(&row.id),
                row.project.as_ref(),
                &NewWait {
                    on: a.on.clone(),
                    stuck_after: a.stuck_after,
                    when: None,
                    on_skip: OnSkip::Satisfy,
                },
            )?;
            wait.why = a.why.trim().to_owned();
            if wait.since.is_none() && wait.open() {
                wait.since = Some(ctx.now);
            }
            hub::wakes_for_waits(ctx, &row.id, std::slice::from_ref(&wait))?;
            let open = wait.open();
            row.waits_on.push(wait);
            row.wake_due = hub::wake_due_of(ctx, &row.id)?;
            row.stuck = None;
            ctx.put_item(&mut row)?;
            ctx.emit(
                EventKind::WaitAdded,
                ctx::row_ref(&row),
                json!({ "waiter": waiter_ref(&a.waiter), "on": a.on, "why": a.why.trim(), "open": open }),
            );
            if let Some(ask) = answered {
                hub::fire_answered_already(ctx, &ask)?;
            }
            if let Some(job) = ended {
                hub::fire_job_ended_already(ctx, &job)?;
            }
            if let Some(other) = closed {
                hub::fire_item_closed_already(ctx, &other)?;
            }
            // A wait on an item settles what nobody had decided between
            // the two as a queue (`item::settle_queued_overlaps`).
            if let (true, WaitOn::Item { item: target }) = (open, &a.on) {
                super::item::settle_queued_overlaps(ctx, &row.id, target)?;
            }
        }
        Waiter::Routine { routine } => {
            let mut row: Routine = ctx.need(routine.as_str())?;
            let project = match &row.scope {
                Scope::Project { project } => Some(project.clone()),
                _ => None,
            };
            let wait = match &a.on {
                WaitOn::Needs { of } => {
                    if row.waits_on.iter().any(|w| w.on == a.on) {
                        return Ok(Output::Skipped {
                            reason: "it already waits on that".into(),
                        });
                    }
                    needs_wait(ctx, of, &a.why, project.as_ref(), a.stuck_after)?
                }
                // A one-off routine (run by hand) may wait on an item.
                WaitOn::Item { item } => {
                    if !matches!(row.when, RoutineWhen::Manual) {
                        return invalid(
                            "a routine that runs on a schedule or an event waits on a place, a connection or an account, not an item",
                        );
                    }
                    if row.open_waits().any(|w| w.on == a.on) {
                        return Ok(Output::Skipped {
                            reason: "it already waits on that".into(),
                        });
                    }
                    let other: Item = ctx.need(item.as_str())?;
                    if !other.state.owed() {
                        return conflict(format!(
                            "{item} is {}; there is nothing to wait for",
                            other.state.as_str()
                        ));
                    }
                    Wait {
                        on: a.on.clone(),
                        why: a.why.trim().to_owned(),
                        since: Some(ctx.now),
                        stuck_after: a.stuck_after,
                        last_looked: None,
                        failed_looks: 0,
                        resolved: None,
                        when: None,
                        on_skip: OnSkip::Satisfy,
                    }
                }
                _ => {
                    return invalid(
                        "a routine waits on a place, a connection or an account (or an item, run by hand)",
                    )
                }
            };
            let open = wait.open();
            row.waits_on.push(wait);
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::WaitAdded,
                ctx::row_ref(&row),
                json!({ "waiter": waiter_ref(&a.waiter), "on": a.on, "why": a.why.trim(), "open": open }),
            );
        }
    }
    Ok(Output::Done)
}

pub(crate) fn remove(ctx: &mut Ctx, a: &WaitRemove) -> R<Output> {
    let standing = matches!(a.on, WaitOn::Needs { .. });
    match &a.waiter {
        Waiter::Item { item } => {
            let mut row: Item = ctx.need(item.as_str())?;
            super::item::own_project(ctx, &row, "clears waits on")?;
            // As `item.wait`: a rival Hive thread never clears the waits of
            // an item another is placing mid-turn.
            super::item::check_placing(ctx, &row)?;
            if !standing {
                // Only a wait the item has is looked at: the hold behind one
                // it does not have is never read, so no answer tells a hold
                // that waits for a member's go from any other.
                if !row.open_waits().any(|w| w.on == a.on) {
                    return Ok(Output::Skipped {
                        reason: "it does not wait on that".into(),
                    });
                }
                super::item::may_clear_go_hold(ctx, &a.on)?;
            }
            let found = if standing {
                let before = row.waits_on.len();
                row.waits_on.retain(|w| w.on != a.on);
                row.waits_on.len() != before
            } else {
                let now = ctx.now;
                let mut found = false;
                for wait in row.waits_on.iter_mut().filter(|w| w.open() && w.on == a.on) {
                    wait.resolved = Some(Resolved {
                        at: now,
                        how: "cleared".into(),
                        rev: Some(ctx.rev),
                    });
                    found = true;
                }
                found
            };
            if !found {
                return Ok(Output::Skipped {
                    reason: "it does not wait on that".into(),
                });
            }
            // The wake set for a time or an event goes with its wait.
            if matches!(a.on, WaitOn::Time { .. } | WaitOn::Event { .. }) {
                let wakes = ctx.list::<Wake>(
                    "target_id = ? AND state = 'pending'",
                    &[Sql::Text(row.id.to_string())],
                )?;
                for mut wake in wakes {
                    let same = match &a.on {
                        WaitOn::Time { at } => wake.due_at == Some(*at),
                        WaitOn::Event { pattern } => wake.event.as_ref() == Some(pattern),
                        _ => false,
                    };
                    if same {
                        wake.state = WakeState::Cancelled;
                        ctx.put(&mut wake)?;
                        ctx.emit(EventKind::WakeCancelled, ctx::row_ref(&wake), json!({}));
                        break;
                    }
                }
                row.wake_due = hub::wake_due_of(ctx, &row.id)?;
            }
            hub::drop_outlived_note(ctx, &mut row, !standing)?;
            ctx.put_item(&mut row)?;
            ctx.emit(
                EventKind::WaitRemoved,
                ctx::row_ref(&row),
                json!({ "waiter": waiter_ref(&a.waiter), "on": a.on }),
            );
        }
        Waiter::Routine { routine } => {
            let mut row: Routine = ctx.need(routine.as_str())?;
            // As an item's: only the hold behind a wait it has is looked at.
            if row.waits_on.iter().any(|w| w.open() && w.on == a.on) {
                super::item::may_clear_go_hold(ctx, &a.on)?;
            }
            let before = row.waits_on.len();
            row.waits_on.retain(|w| w.on != a.on);
            if row.waits_on.len() == before {
                return Ok(Output::Skipped {
                    reason: "it does not wait on that".into(),
                });
            }
            // Its hold no longer waits on it either: a wait taken off is
            // never read again as one its ask names, so the reach guard
            // (`reach::fixed_uses`, which reads `waits_on`) and the words
            // of its open ask (`held_walls_moved`) read the same waits.
            if let Some(held) = row.held.as_mut() {
                held.on.retain(|on| *on != a.on);
            }
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::WaitRemoved,
                ctx::row_ref(&row),
                json!({ "waiter": waiter_ref(&a.waiter), "on": a.on }),
            );
            release(ctx, &mut row, "what it waited on was taken off: its held run goes ahead")?;
        }
    }
    Ok(Output::Done)
}

/// A held routine whose waits have all cleared: its run is due now. `why`
/// says how they cleared, on the ask it takes back.
fn release(ctx: &mut Ctx, row: &mut Routine, why: &str) -> R<()> {
    let Some(held) = row.held.as_mut() else {
        return Ok(());
    };
    if held.released.is_some() || row.waits_on.iter().any(|w| w.open()) {
        return Ok(());
    }
    held.released = Some(ctx.now);
    let since = held.since;
    let ticks = held.ticks;
    // Its "has not run" ask is moot now: taken back, never left open.
    let ask = held.ask.take();
    forget_held_ask(ctx, ask.as_ref(), why)?;
    ctx.put(row)?;
    ctx.emit(
        EventKind::RunReleased,
        ctx::row_ref(&*row),
        json!({ "since": since, "ticks": ticks }),
    );
    Ok(())
}

pub(crate) fn health_checked(ctx: &mut Ctx, a: &HealthChecked) -> R<Output> {
    exists(ctx, &a.of)?;
    let now = ctx.now;
    let reason = a.reason.trim().to_owned();
    let mut row = match health(ctx, &a.of)? {
        Some(row) => row,
        None => {
            let mut row = Health {
                of: a.of.clone(),
                state: HealthState::Good,
                reason: String::new(),
                since: now,
                good_in_a_row: 0,
                checked_at: now,
                next_check_at: a.next_check_at,
                changes: Vec::new(),
                tier: None,
                error_kind: None,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            row.tier = plan_after(None, a.tier.as_ref(), a.state);
            // A first check that finds it good: the row, and no event.
            if a.state == HealthState::Good {
                row.record_change(now, HealthState::Good);
                row.reason = reason;
                ctx.put(&mut row)?;
                return Ok(Output::Done);
            }
            row
        }
    };
    row.error_kind = a.error_kind.clone();
    row.checked_at = now;
    row.tier = plan_after(row.tier.as_ref(), a.tier.as_ref(), a.state);
    if a.next_check_at.is_some() {
        row.next_check_at = a.next_check_at;
    }
    let from = row.state;
    let to = a.state;
    // A recovery takes two good checks in a row.
    if from.blocks() && !to.blocks() {
        row.good_in_a_row = row.good_in_a_row.saturating_add(1);
        if row.good_in_a_row < 2 {
            ctx.put(&mut row)?;
            return Ok(Output::Done);
        }
    } else if from.blocks() {
        // A good check, then down again: it never recovered.
        row.good_in_a_row = 0;
    }
    if to == from {
        // Unchanged, or new words for the same state: the row moves, the
        // history does not.
        row.reason = reason;
        ctx.put(&mut row)?;
        return Ok(Output::Done);
    }
    row.state = to;
    row.reason = reason.clone();
    row.since = now;
    row.good_in_a_row = 0;
    row.record_change(now, to);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ConnectionHealthChanged,
        ctx::row_ref(&row),
        json!({ "connection": a.of, "from": from.as_str(), "to": to.as_str(), "reason": reason }),
    );
    if to.blocks() && !from.blocks() {
        went_down(ctx, &a.of)?;
    } else if !to.blocks() && from.blocks() {
        came_up(ctx, &a.of)?;
    }
    Ok(Output::Done)
}

/// The plan a health row shows after a check: the plan the check says,
/// unless it says one not made out yet while a known one is kept (a
/// plugin's word sent before it asked its provider, read after); a check
/// that says none keeps it. Signed out shows no account's plan, only one
/// the check itself knows.
pub(crate) fn plan_after(
    kept: Option<&PluginTier>,
    said: Option<&PluginTier>,
    state: HealthState,
) -> Option<PluginTier> {
    if state == HealthState::SignedOut {
        return said.filter(|said| !said.is_unknown()).cloned();
    }
    match said {
        Some(said) if !said.is_unknown() || kept.is_none_or(PluginTier::is_unknown) => {
            Some(said.clone())
        }
        _ => kept.cloned(),
    }
}

fn needs_on<'a>(needs: &'a Needs) -> impl Fn(&WaitOn) -> bool + 'a {
    move |on| matches!(on, WaitOn::Needs { of } if of == needs)
}

/// Opens again every wait on what went down, so stuck counts from now.
fn went_down(ctx: &mut Ctx, needs: &Needs) -> R<()> {
    let now = ctx.now;
    let is = needs_on(needs);
    for id in hub::waiters(ctx, "needs", &needs.key())? {
        let Some(mut row) = ctx.get::<Item>(&id)? else {
            continue;
        };
        if !row.state.owed() {
            continue;
        }
        let stuck = stuck_after(ctx, row.project.as_ref(), now)?;
        let mut opened = false;
        for wait in row.waits_on.iter_mut().filter(|w| !w.open() && is(&w.on)) {
            wait.resolved = None;
            wait.since = Some(now);
            wait.stuck_after = stuck;
            wait.failed_looks = 0;
            opened = true;
        }
        if opened {
            ctx.put_item(&mut row)?;
            ctx.emit(
                EventKind::WaitOpened,
                ctx::row_ref(&row),
                json!({ "waiter": { "kind": "item", "item": row.id }, "on": needs }),
            );
        }
    }
    for mut row in ctx.list::<Routine>("1", &[])? {
        let project = match &row.scope {
            Scope::Project { project } => Some(project.clone()),
            _ => None,
        };
        let stuck = stuck_after(ctx, project.as_ref(), now)?;
        let mut opened = false;
        for wait in row.waits_on.iter_mut().filter(|w| !w.open() && is(&w.on)) {
            wait.resolved = None;
            wait.since = Some(now);
            wait.stuck_after = stuck;
            opened = true;
        }
        if opened {
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::WaitOpened,
                ctx::row_ref(&row),
                json!({ "waiter": { "kind": "routine", "routine": row.id }, "on": needs }),
            );
        }
    }
    Ok(())
}

/// Resolves every wait on what came back up, and the work moves on.
fn came_up(ctx: &mut Ctx, needs: &Needs) -> R<()> {
    let is = needs_on(needs);
    for id in hub::waiters(ctx, "needs", &needs.key())? {
        hub::resolve_waits(ctx, &id, "recovered", &is)?;
    }
    let now = ctx.now;
    for mut row in ctx.list::<Routine>("1", &[])? {
        let mut resolved = false;
        for wait in row.waits_on.iter_mut().filter(|w| w.open() && is(&w.on)) {
            wait.resolved = Some(Resolved {
                at: now,
                how: "recovered".into(),
                rev: Some(ctx.rev),
            });
            resolved = true;
        }
        if resolved {
            ctx.put(&mut row)?;
            release(ctx, &mut row, "what it waited on is back: its held run goes ahead")?;
        }
    }
    Ok(())
}

/// A run that fell due while a wait was open is held, not skipped.
pub(crate) fn run_held(ctx: &mut Ctx, a: &RunHeldBack) -> R<Output> {
    let mut row: Routine = ctx.need(a.routine.as_str())?;
    let on: Vec<WaitOn> = row.open_waits().map(|w| w.on.clone()).collect();
    if on.is_empty() {
        return conflict("nothing holds it: start the run");
    }
    let now = ctx.now;
    let first = row.held.as_ref().is_none_or(|h| h.released.is_some());
    if first {
        // A hold that ended (released) but was never run is replaced: any
        // ask it still points at is taken back first, never left open
        // where nothing reaches it again.
        let ask = row.held.as_mut().and_then(|h| h.ask.take());
        forget_held_ask(ctx, ask.as_ref(), "it is held again: asked afresh if it stays held")?;
        row.held = Some(RunHeld {
            since: now,
            on: on.clone(),
            ticks: 1,
            released: None,
            ask: None,
        });
        ctx.put(&mut row)?;
        ctx.emit(EventKind::RunHeld, ctx::row_ref(&row), json!({ "on": on }));
    } else if let Some(held) = row.held.as_mut() {
        held.ticks += 1;
        held.on = on;
        ctx.put(&mut row)?;
    }
    held_too_long(ctx, &mut row)?;
    Ok(Output::Done)
}

/// How long a routine has been held, in words: "3 hours", "2 days".
fn held_for(ms: Millis) -> String {
    let hours = ms / (60 * 60 * 1000);
    match hours {
        0 => "Under an hour".to_owned(),
        1 => "1 hour".to_owned(),
        2..=47 => format!("{hours} hours"),
        _ => format!("{} days", hours / 24),
    }
}

/// A hold that outlasts the project's silence timeout raises one ask.
fn held_too_long(ctx: &mut Ctx, row: &mut Routine) -> R<()> {
    let Some(held) = row.held.clone() else {
        return Ok(());
    };
    if held.ask.is_some() || held.released.is_some() {
        return Ok(());
    }
    let project = match &row.scope {
        Scope::Project { project } => Some(project.clone()),
        _ => None,
    };
    let Some(due) = stuck_after(ctx, project.as_ref(), held.since)? else {
        return Ok(());
    };
    if ctx.now < due {
        return Ok(());
    }
    // What it waits on, named only where the routine's own work is told
    // of it as the record stands now, as the ask is raised: an item it
    // sees, a resource its work may use (or, from open work, one that
    // names nothing sealed). An item moved behind a wall before now is said
    // as "an item"; a resource gone, or one its work is not told of, as
    // "something it needs". A resource a routine waits on is never moved
    // behind a wall under it (`reach.set` and `settle_project` refuse; a
    // wait taken off, or dropped with what it named, leaves `held.on`
    // too). Once raised, its words are
    // fixed: a wall that moves after (a project between compartments, a
    // compartment sealed or opened, an item or a thread moved, a reach
    // set) withdraws it if they would now read otherwise
    // ([`held_walls_moved`]), and the next `hub.run_held` raises it again,
    // named afresh. A hold that ends takes its open ask back
    // ([`forget_held_ask`]).
    let named = held_names(ctx, row, &held.on)?;
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: format!("{} is held", row.name),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: None,
            spec: PartSpec::Choice {
                question: held_question(&row.name, &named),
                options: vec![
                    ChoiceOption {
                        id: "wait".into(),
                        label: "Keep it held".into(),
                        consequence: "It runs once when what it needs is back.".into(),
                        blocks: Vec::new(),
                    },
                    ChoiceOption {
                        id: "off".into(),
                        label: "Turn it off".into(),
                        consequence: "It stops, and the held run is dropped.".into(),
                        blocks: Vec::new(),
                    },
                ],
                several: false,
            },
            required: true,
            recommended: None,
            on: None,
            blocks: held_blocks(ctx, row, &held, &named),
            when: None,
        }],
        together: false,
        brief: Default::default(),
        blocks: Vec::new(),
    };
    // In the routine's project: kept from every thread and routine that
    // does not see its work. Only a project's routine gets here: a
    // workspace routine has no silence timeout to outlast (`stuck_after`
    // is none above), so it never raises a held ask.
    if let Output::Raised { ask } = super::ask::raise_checked_in(ctx, &raise, project)? {
        if let Some(held) = row.held.as_mut() {
            held.ask = Some(ask.id.clone());
        }
        ctx.put(row)?;
    }
    Ok(())
}

/// A held routine's ask's question, naming each wait as `held_names` says it.
fn held_question(name: &str, named: &[(String, String)]) -> String {
    let what: Vec<&str> = named.iter().map(|(what, _)| what.as_str()).collect();
    format!("{name} has not run since it fell due: it waits on {}.", what.join(", "))
}

/// A held routine's ask's blocks: named as the member reads them, an item
/// by its title.
fn held_blocks(ctx: &Ctx, row: &Routine, held: &RunHeld, named: &[(String, String)]) -> Vec<ReviewBlock> {
    let named: Vec<String> = named.iter().map(|(_, block)| block.clone()).collect();
    super::native_ask_blocks::held_routine(&row.name, &named, &held_for(ctx.now - held.since))
}

/// After a wall moved (a project put in or taken out of a compartment, a
/// compartment sealed or opened, an item moved to another project, a
/// thread moved, a reach set): each
/// open held ask whose words would now read otherwise is withdrawn, and
/// its hold forgets it, so the next `hub.run_held` raises one named
/// afresh (`held_too_long`).
///
/// Its words are what `held_names` says of the waits it was raised on
/// (`held.on`), read again as the record stands now, against the question
/// it was raised with (`held_question`). One that would name an item
/// moved behind a wall, or a resource its work is no longer told of, is
/// never left open, once such a wall moves, where the routine's work and
/// every thread that sees it reads the old name. (A resource removed moves
/// no wall: its wait is taken off first, `wait::not_needed`, and its name
/// is no sealed one.)
/// Withdrawn, it is rewritten in the words it would have now first, so no
/// old name stays on it either. A routine renamed since reads otherwise
/// too: its ask is raised again under the new name. An answered ask is
/// left as it was: the member already said what becomes of the hold.
pub(crate) fn held_walls_moved(ctx: &mut Ctx) -> R<()> {
    for mut row in ctx.list::<Routine>("json_extract(body, '$.held.ask') IS NOT NULL", &[])? {
        let Some(held) = row.held.clone() else {
            continue;
        };
        let Some(id) = held.ask.clone() else {
            continue;
        };
        let Some(mut ask) = ctx.get::<Ask>(id.as_str())? else {
            continue;
        };
        if ask.state != AskState::Open {
            continue;
        }
        let named = held_names(ctx, &row, &held.on)?;
        let question = held_question(&row.name, &named);
        let asked = ask.parts.iter().find_map(|part| match &part.spec {
            PartSpec::Choice { question, .. } => Some(question.as_str()),
            _ => None,
        });
        if asked == Some(question.as_str()) {
            continue;
        }
        let blocks = held_blocks(ctx, &row, &held, &named);
        for part in &mut ask.parts {
            if let PartSpec::Choice { question: asked, .. } = &mut part.spec {
                asked.clone_from(&question);
                part.blocks.clone_from(&blocks);
            }
        }
        // Said as it is: its words would read otherwise now (a wall moved,
        // or what it waits on, or its name, changed since it was raised).
        let why = "it would be worded otherwise now: it is asked again, named afresh, when it is next held";
        withdraw_as_record(ctx, &mut ask, why)?;
        if let Some(held) = row.held.as_mut() {
            held.ask = None;
        }
        ctx.put(&mut row)?;
    }
    Ok(())
}

/// The record takes back an ask it raised (a held routine's), with the
/// wakes on its answer: as the hub, never said to be the doing of whoever's
/// command moved a wall or ended a hold.
fn withdraw_as_record(ctx: &mut Ctx, ask: &mut Ask, why: &str) -> R<()> {
    let by = std::mem::replace(&mut ctx.actor, Actor::Hub);
    let withdrawn = hub::withdraw_ask_telling_asker(ctx, ask, why);
    ctx.actor = by;
    withdrawn
}

/// A hold that ends (released, run, held afresh) or is dropped (its
/// routine removed or turned off by the record) takes back the ask it
/// points at while that is still open: nothing reads `held.ask` once the
/// hold is gone, so left open it would sit in Inbox asking of a hold that
/// is no more (its answer does nothing, `held_answered`), and no wall that
/// moves would ever reword it (`held_walls_moved`). An answered ask stays
/// as it was.
pub(crate) fn forget_held_ask(ctx: &mut Ctx, ask: Option<&AskId>, why: &str) -> R<()> {
    let Some(id) = ask else {
        return Ok(());
    };
    let Some(mut ask) = ctx.get::<Ask>(id.as_str())? else {
        return Ok(());
    };
    if ask.state != AskState::Open {
        return Ok(());
    }
    withdraw_as_record(ctx, &mut ask, why)
}

/// Each wait a held routine's ask names: as its question says it, and as
/// its blocks show it. An item by its id and title, and what it needs by
/// its key, only when the routine's own work sees them
/// (`Viewer::sees_item`, `setting::reach_seen`); else said plainly, so no
/// sealed compartment's title or resource is named on an ask its work
/// cannot keep from others.
fn held_names(ctx: &Ctx, row: &Routine, on: &[WaitOn]) -> R<Vec<(String, String)>> {
    let viewer = super::sight::Viewer::routine(ctx, row)?;
    let mut named = Vec::with_capacity(on.len());
    for on in on {
        named.push(match on {
            WaitOn::Item { item } => match ctx.get::<Item>(item.as_str())? {
                Some(found) if viewer.sees_item(ctx, &found)? => (item.to_string(), found.title),
                _ => ("an item".to_owned(), "An item".to_owned()),
            },
            WaitOn::Needs { of } => {
                let seen = match super::reach::target_of(of) {
                    Some(target) => match super::reach::reach_if_there(ctx, &target)? {
                        Some(reach) => super::setting::reach_seen(ctx, &viewer.mine, &reach)?,
                        None => false,
                    },
                    None => true,
                };
                if seen {
                    (of.key(), of.key())
                } else {
                    ("something it needs".to_owned(), "Something it needs".to_owned())
                }
            }
            _ => ("a wait".to_owned(), "A wait".to_owned()),
        });
    }
    Ok(named)
}

/// The member's answer to a held routine's ask: turned off, it stops and
/// its held run is dropped.
pub(crate) fn held_answered(ctx: &mut Ctx, ask: &Ask, value: &AnswerValue) -> R<()> {
    let off =
        matches!(value, AnswerValue::Chosen { options } if options.iter().any(|o| o == "off"));
    for mut row in ctx.list::<Routine>("1", &[])? {
        if row.held.as_ref().and_then(|h| h.ask.as_ref()) != Some(&ask.id) {
            continue;
        }
        if off {
            row.held = None;
            row.state = RoutineState::Off;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::RoutineTurnedOff,
                ctx::row_ref(&row),
                json!({ "ask": ask.id, "held": true }),
            );
        }
    }
    Ok(())
}

/// The owed items and the routines that need something, by name, for a
/// refusal to remove it.
pub(crate) fn waiting_on(ctx: &Ctx, needs: &Needs) -> R<Vec<String>> {
    let mut names = Vec::new();
    for id in hub::waiters(ctx, "needs", &needs.key())? {
        if let Some(item) = ctx.get::<Item>(&id)? {
            if item.state.owed() {
                names.push(format!("{} ({})", item.title, item.id));
            }
        }
    }
    let is = needs_on(needs);
    for row in ctx.list::<Routine>("1", &[])? {
        if row.waits_on.iter().any(|w| is(&w.on)) {
            names.push(format!("the routine {} ({})", row.name, row.id));
        }
    }
    Ok(names)
}

/// Refuses to remove what open work or a routine needs.
pub(crate) fn not_needed(ctx: &Ctx, needs: &Needs, what: &str) -> R<()> {
    let names = waiting_on(ctx, needs)?;
    if names.is_empty() {
        return Ok(());
    }
    conflict(format!(
        "{what} is needed by {}: clear or move their waits first",
        names.join(", ")
    ))
}

/// Takes every wait on `needs` off the items and routines that wait on it,
/// saying why: what they waited on is gone for good, so the work moves on
/// (a held routine's run is released). How many waits went.
///
/// As [`remove`] does with a wait on what something needs: such a wait is
/// standing (resolved while that is up, open again when it goes down), so it
/// is taken off, not marked resolved. One kept on a row whose target is gone
/// would still be read (by what checks an item's reach, say) and fail to find
/// it. What it was, and why it went, stays in the record's history: the
/// `WaitRemoved` event with `why`.
pub(crate) fn drop_waits_on(ctx: &mut Ctx, needs: &Needs, why: &str) -> R<usize> {
    let is = needs_on(needs);
    let mut dropped = 0;
    for id in hub::waiters(ctx, "needs", &needs.key())? {
        let Some(mut row) = ctx.get::<Item>(&id)? else {
            continue;
        };
        let before = row.waits_on.len();
        row.waits_on.retain(|w| !is(&w.on));
        if row.waits_on.len() == before {
            continue;
        }
        dropped += before - row.waits_on.len();
        hub::drop_outlived_note(ctx, &mut row, false)?;
        ctx.put_item(&mut row)?;
        ctx.emit(
            EventKind::WaitRemoved,
            ctx::row_ref(&row),
            json!({ "waiter": { "kind": "item", "item": row.id }, "on": WaitOn::Needs { of: needs.clone() }, "why": why }),
        );
    }
    for mut row in ctx.list::<Routine>("1", &[])? {
        let before = row.waits_on.len();
        row.waits_on.retain(|w| !is(&w.on));
        if row.waits_on.len() == before {
            continue;
        }
        dropped += before - row.waits_on.len();
        // Its hold no longer waits on it either, as for `wait.remove`.
        if let Some(held) = row.held.as_mut() {
            held.on.retain(|on| !is(on));
        }
        ctx.put(&mut row)?;
        ctx.emit(
            EventKind::WaitRemoved,
            ctx::row_ref(&row),
            json!({ "waiter": { "kind": "routine", "routine": row.id }, "on": WaitOn::Needs { of: needs.clone() }, "why": why }),
        );
        release(ctx, &mut row, "what it waited on is gone: its held run goes ahead")?;
    }
    Ok(dropped)
}

/// Removed: its health goes with it, and so does every wait on it that
/// work no longer owed (closed or dropped) still keeps.
///
/// Owed work and routines keep what they need from being removed (see
/// [`not_needed`]), so by here only work that is done or dropped can name
/// it. Such work is not indexed by what it waits on (only owed work is),
/// so [`drop_waits_on`] does not find it; left on, its wait would come back
/// with it on `item.reopen`, naming what is gone, and what checks an item's
/// reach would fail to find it.
pub(crate) fn forget(ctx: &mut Ctx, needs: &Needs) -> R<()> {
    if health(ctx, needs)?.is_some() {
        ctx.remove(RowKind::Health, &needs.key())?;
    }
    drop_settled_waits_on(ctx, needs)?;
    Ok(())
}

/// Takes every wait on `needs` off the items that are no longer owed,
/// saying why, as [`drop_waits_on`] does for owed ones. How many went.
fn drop_settled_waits_on(ctx: &mut Ctx, needs: &Needs) -> R<usize> {
    let is = needs_on(needs);
    let rows = ctx.list::<Item>(
        "state NOT IN ('open', 'later') AND EXISTS (SELECT 1 FROM json_each(body, '$.waits_on') \
         WHERE json_extract(value, '$.on.kind') = 'needs')",
        &[],
    )?;
    let mut dropped = 0;
    for mut row in rows {
        if row.state.owed() {
            continue;
        }
        let before = row.waits_on.len();
        row.waits_on.retain(|w| !is(&w.on));
        if row.waits_on.len() == before {
            continue;
        }
        dropped += before - row.waits_on.len();
        ctx.put_item(&mut row)?;
        let why = format!("what it needs was removed while it was {}", row.state.as_str());
        ctx.emit(
            EventKind::WaitRemoved,
            ctx::row_ref(&row),
            json!({ "waiter": { "kind": "item", "item": row.id }, "on": WaitOn::Needs { of: needs.clone() }, "why": why }),
        );
    }
    Ok(dropped)
}

/// Whether what is needed is still in the record.
fn is_there(ctx: &Ctx, needs: &Needs) -> R<bool> {
    let row = needs.row();
    ctx.exists(row.kind, &row.id)
}

/// Takes off an item about to be owed again every wait on what is no
/// longer in the record, saying why once it is put. A record from before
/// [`forget`] took such waits off closed and dropped work may still hold
/// one; owed again with it, the item's project could not be sealed or
/// moved. What went, for [`said_gone`].
pub(crate) fn take_off_gone(ctx: &Ctx, item: &mut Item) -> R<Vec<Needs>> {
    let mut gone = Vec::new();
    for wait in &item.waits_on {
        if let WaitOn::Needs { of } = &wait.on {
            if !is_there(ctx, of)? && !gone.contains(of) {
                gone.push(of.clone());
            }
        }
    }
    if !gone.is_empty() {
        item.waits_on
            .retain(|w| !matches!(&w.on, WaitOn::Needs { of } if gone.contains(of)));
    }
    Ok(gone)
}

/// Says, for each of `gone`, that its wait went off the item.
pub(crate) fn said_gone(ctx: &mut Ctx, item: &Item, gone: &[Needs]) {
    for of in gone {
        ctx.emit(
            EventKind::WaitRemoved,
            ctx::row_ref(item),
            json!({ "waiter": { "kind": "item", "item": item.id }, "on": WaitOn::Needs { of: of.clone() }, "why": "what it needs is no longer in the record" }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(id: &str, label: &str) -> PluginTier {
        PluginTier {
            id: id.into(),
            label: label.into(),
            source: "api".into(),
            available: Vec::new(),
            unavailable: Vec::new(),
        }
    }

    fn pending() -> PluginTier {
        PluginTier::unknown("Plan pending detection", &["direct_dm"])
    }

    /// A plugin's word sent before it asked its provider, read after the
    /// plan was made out, never takes the known plan away.
    #[test]
    fn a_plan_not_made_out_yet_never_replaces_a_known_one() {
        let free = known("free", "Free — up to 25 shared assignments");
        for state in [HealthState::Good, HealthState::Degraded, HealthState::Down] {
            assert_eq!(
                plan_after(Some(&free), Some(&pending()), state),
                Some(free.clone()),
                "{state:?}"
            );
        }
        // Nothing known yet: the pending plan is shown, and replaced by the
        // next one, known or pending.
        assert_eq!(
            plan_after(None, Some(&pending()), HealthState::Good),
            Some(pending())
        );
        let other = PluginTier::unknown("Checking", &[]);
        assert_eq!(
            plan_after(Some(&pending()), Some(&other), HealthState::Good),
            Some(other)
        );
        assert_eq!(
            plan_after(Some(&pending()), Some(&free), HealthState::Good),
            Some(free)
        );
    }

    /// A newly known plan replaces the one known before: the account moved.
    #[test]
    fn a_new_known_plan_replaces_the_old_one() {
        let (free, paid) = (
            known("free", "Free"),
            known("ai_agent", "AI Agent (dedicated)"),
        );
        assert_eq!(
            plan_after(Some(&free), Some(&paid), HealthState::Good),
            Some(paid.clone())
        );
        assert_eq!(
            plan_after(Some(&paid), None, HealthState::Degraded),
            Some(paid),
            "a check that says none keeps it"
        );
    }

    /// Signed out shows no account's plan: the kept one may be another's.
    #[test]
    fn signed_out_forgets_the_plan() {
        let free = known("free", "Free");
        assert_eq!(plan_after(Some(&free), None, HealthState::SignedOut), None);
        assert_eq!(
            plan_after(Some(&free), Some(&pending()), HealthState::SignedOut),
            None
        );
        assert_eq!(
            plan_after(None, Some(&free), HealthState::SignedOut),
            Some(free),
            "only a plan the check itself knows"
        );
    }
}
