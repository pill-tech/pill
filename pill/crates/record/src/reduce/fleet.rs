//! Updates (spec 19): the release the hub found, the fleet-wide release
//! channel, and a rollout of one version to every persistent node and the
//! hub, kept in the workspace row so it outlives a restart of the hub and a
//! node that is away when its wave comes.
//!
//! The record keeps the target and how the rollout stands; the hub runs
//! the waves and reports them (`hub.fleet_progress`). Whether a version is
//! a verified release is the hub's to check before the record takes
//! `fleet.update_start` (`pill-hub`'s way in): the record keeps what it is
//! given.

use pill_proto::fleet::{AutoUpdate, FleetAutoStart, FleetCounts, FleetProgress, FleetRollout, FleetUpdateStart, HubDesktopUpdate, RolloutState, SetAutoUpdate, SetReleaseChannel, UpdateAvailable, UpdateChecked, CHANNELS};
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

fn workspace(ctx: &Ctx) -> R<Workspace> {
    ctx.need(WORKSPACE_KEY)
}

/// `fleet.update_start`: roll out a version.
pub(crate) fn start(ctx: &mut Ctx, a: &FleetUpdateStart) -> R<Output> {
    ctx.owner("fleet.update_start", "updates the hub and its machines")?;
    let mut row = workspace(ctx)?;
    let version = match a.version.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => v.trim_start_matches('v').to_owned(),
        None => match &row.update_available {
            Some(found) => found.version.clone(),
            None => return invalid("no update is available: name a `version`"),
        },
    };
    if let Some(fleet) = &row.fleet {
        if matches!(fleet.state, RolloutState::Rolling | RolloutState::Paused) {
            if fleet.target_version == version {
                return skipped("that rollout is under way already");
            }
            return conflict(format!("a rollout of {} is under way: cancel it first", fleet.target_version));
        }
    }
    let now = ctx.now;
    // Always after the start it replaces, even when the clock stepped back
    // or it is started again in the same millisecond: a report of the old
    // start (`progress`) and the hub's plan of it never pass for this one.
    let started_at = row.fleet.as_ref().map_or(now, |f| now.max(f.started_at.saturating_add(1)));
    row.fleet = Some(FleetRollout {
        target_version: version.clone(),
        channel: row.release_channel.clone(),
        state: RolloutState::Rolling,
        wave: 0,
        include_hub: a.include_hub,
        started_at,
        halted: None,
        halted_code: None,
        counts: FleetCounts::default(),
        updated_at: now,
        resumed_at: 0,
    });
    ctx.put(&mut row)?;
    ctx.emit(EventKind::FleetSet, ctx::row_ref(&row), json!({ "fleet": "started", "version": version }));
    Ok(Output::Done)
}

fn set_state(ctx: &mut Ctx, what: &str, from: &[RolloutState], to: RolloutState, already: &str) -> R<Output> {
    ctx.owner(what, "changes how an update rolls out")?;
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    let Some(fleet) = row.fleet.as_mut() else { return invalid("no rollout is under way") };
    if fleet.state == to {
        return skipped(already);
    }
    if !from.contains(&fleet.state) {
        return invalid(format!("the rollout of {} is {}", fleet.target_version, word(fleet.state)));
    }
    fleet.state = to;
    if to == RolloutState::Rolling {
        // Resumed after the breaker halted it: the member looked. Always
        // after the resume before it, even when the clock stepped back or
        // it is resumed again in the same millisecond: a halt the hub
        // decided before it read this resume (`progress`) never passes for
        // one made after it, and the hub, which takes a resume only once
        // `resumed_at` rises, never misses it.
        fleet.halted = None;
        fleet.halted_code = None;
        fleet.resumed_at = now.max(fleet.resumed_at.saturating_add(1));
    }
    fleet.updated_at = now;
    let version = fleet.target_version.clone();
    ctx.put(&mut row)?;
    ctx.emit(EventKind::FleetSet, ctx::row_ref(&row), json!({ "fleet": word(to), "version": version }));
    Ok(Output::Done)
}

fn word(state: RolloutState) -> &'static str {
    match state {
        RolloutState::Rolling => "rolling",
        RolloutState::Paused => "paused",
        RolloutState::Halted => "halted",
        RolloutState::Cancelled => "cancelled",
        RolloutState::Done => "done",
    }
}

pub(crate) fn pause(ctx: &mut Ctx) -> R<Output> {
    set_state(ctx, "fleet.update_pause", &[RolloutState::Rolling], RolloutState::Paused, "it is paused already")
}

pub(crate) fn resume(ctx: &mut Ctx) -> R<Output> {
    set_state(ctx, "fleet.update_resume", &[RolloutState::Paused, RolloutState::Halted], RolloutState::Rolling, "it is rolling already")
}

pub(crate) fn cancel(ctx: &mut Ctx) -> R<Output> {
    set_state(ctx, "fleet.update_cancel", &[RolloutState::Rolling, RolloutState::Paused, RolloutState::Halted], RolloutState::Cancelled, "it is cancelled already")
}

/// `hub.fleet_progress`: the hub's waves moved on.
pub(crate) fn progress(ctx: &mut Ctx, a: &FleetProgress) -> R<Output> {
    let mut row = workspace(ctx)?;
    let now = ctx.now;
    let Some(fleet) = row.fleet.as_mut() else { return skipped("no rollout") };
    if fleet.target_version != a.target_version {
        return skipped("a report of another rollout");
    }
    // Made of an earlier start of the same version (cancelled, then
    // started again): never taken over the new one. An older hub says no
    // start (0) and is judged by the guards below alone.
    if a.started_at != 0 && a.started_at < fleet.started_at {
        return skipped("a report of an earlier rollout");
    }
    // A member's cancel wins over a report made before it, and so does a
    // resume: a halt (or a `paused` report, below) the hub decided before
    // it read the resume is stale, and the rollout stays rolling. A pause
    // wins over a report that it rolls (`state` below); a halt the hub
    // decided before it read the pause lands, leaving it stopped with the
    // hub's reason, as halted.
    if a.state == RolloutState::Halted && a.resumed_at < fleet.resumed_at {
        return skipped("a halt from before the member resumed it");
    }
    // Only the member calls a rollout off. A hub's report that says so
    // is of a rollout it saw cancelled, written before the member started
    // this one again (same target, ordered after the start): it never
    // cancels the new one.
    if a.state == RolloutState::Cancelled && fleet.state != RolloutState::Cancelled {
        return skipped("only a member cancels a rollout");
    }
    // Only the member pauses one, too: the hub says `paused` of a rollout it
    // read paused. Said once the member has resumed it (the hub read it
    // before the resume), it never pauses it again. A stale halt over a
    // pause leaves it stopped, as the member left it, with the hub's
    // reason.
    if a.state == RolloutState::Paused && fleet.state != RolloutState::Paused {
        return skipped("only a member pauses a rollout");
    }
    let state = match (fleet.state, a.state) {
        (RolloutState::Cancelled, _) => RolloutState::Cancelled,
        (RolloutState::Paused, RolloutState::Rolling) => RolloutState::Paused,
        (_, reported) => reported,
    };
    let (halted, halted_code) = if state == RolloutState::Halted { (a.halted.clone(), a.halted_code) } else { (None, None) };
    if fleet.state == state && fleet.wave == a.wave && fleet.halted == halted && fleet.halted_code == halted_code && fleet.counts == a.counts {
        return skipped("it is that already");
    }
    fleet.state = state;
    fleet.wave = a.wave;
    fleet.halted = halted;
    fleet.halted_code = halted_code;
    fleet.counts = a.counts;
    fleet.updated_at = now;
    ctx.put(&mut row)?;
    // Not `FleetSet`, which is a rollout started or steered: this is said at
    // every step of one, so screens are told of it.
    ctx.emit(EventKind::FleetProgressed, ctx::row_ref(&row), json!({ "version": a.target_version, "state": word(state), "wave": a.wave }));
    Ok(Output::Done)
}

/// `hub.update_checked`: what the hub found when it looked for a release.
pub(crate) fn update_checked(ctx: &mut Ctx, a: &UpdateChecked) -> R<Output> {
    let mut row = workspace(ctx)?;
    // A look begun on the channel followed before a switch of tracks: what
    // it found is that channel's, never the one followed now.
    if let Some(channel) = a.channel.as_deref() {
        if channel != row.release_channel {
            return skipped("it looked on another channel than the one followed now");
        }
    }
    // The time it looked alone does not move the row: only what it found,
    // and what taking it does (a machine back behind changes that).
    let same = match (&row.update_available, &a.available) {
        (None, None) => true,
        (Some(held), Some(found)) => {
            held.version == found.version && held.manifest_seq == found.manifest_seq && held.updates_nodes == found.updates_nodes && held.interrupts_threads == found.interrupts_threads
                && held.updates_hub == found.updates_hub
        }
        _ => false,
    };
    if same && row.hub_version == a.running {
        return skipped("nothing new");
    }
    let was = std::mem::replace(&mut row.update_available, a.available.clone());
    row.hub_version = a.running.clone();
    ctx.put(&mut row)?;
    match &a.available {
        // Said once per version: found again with another scope (a machine
        // came or went) it is the offer already told of.
        Some(found) if was.as_ref().is_none_or(|held| plain(&held.version) != plain(&found.version)) => {
            let detail = json!({
                "version": plain(&found.version),
                "channel": row.release_channel,
                "updates_hub": found.updates_hub,
                "updates_nodes": found.updates_nodes,
                "interrupts_threads": found.interrupts_threads,
            });
            ctx.emit(EventKind::UpdateAvailable, ctx::row_ref(&row), detail);
        }
        None if was.is_some() => offer_gone(ctx, &row, was.as_ref()),
        // No release newly offered or gone, but the row moved: screens are
        // told, and nobody is notified of the same release again.
        _ => {
            let version = a.available.as_ref().map(|found| plain(&found.version));
            ctx.emit(EventKind::UpdateChecked, ctx::row_ref(&row), json!({ "version": version, "running": row.hub_version }));
        }
    }
    Ok(Output::Done)
}

/// `hub.desktop_update`: where the update of the desktop app that runs the
/// hub stands. It moves the row, so every screen is told; how far a download
/// has come alone does not.
pub(crate) fn desktop_update(ctx: &mut Ctx, a: &HubDesktopUpdate) -> R<Output> {
    let mut row = workspace(ctx)?;
    let same = match (&row.desktop_update, &a.update) {
        (None, None) => true,
        (Some(held), Some(now)) => held.same_standing(now),
        _ => false,
    };
    if same {
        return skipped("it stands there already");
    }
    row.desktop_update = a.update.clone();
    ctx.put(&mut row)?;
    // Without one the revision stays, and no screen is told of the change.
    let said = match &row.desktop_update {
        Some(now) => json!({ "phase": now.phase, "version": now.available_version }),
        None => json!({ "cleared": true }),
    };
    ctx.emit(EventKind::DesktopUpdateSet, ctx::row_ref(&row), said);
    Ok(Output::Done)
}

/// A version as releases are told apart: with no `v`, nor a build's commit.
fn plain(version: &str) -> &str {
    let version = version.trim().trim_start_matches('v');
    version.split('+').next().unwrap_or(version)
}

/// Says that the release offered (`was`, if one was) is offered no more.
fn offer_gone(ctx: &mut Ctx, row: &Workspace, was: Option<&UpdateAvailable>) {
    if let Some(was) = was {
        ctx.emit(EventKind::UpdateAvailable, ctx::row_ref(row), json!({ "version": plain(&was.version), "cleared": true }));
    }
}

/// `workspace.set_release_channel`.
pub(crate) fn set_channel(ctx: &mut Ctx, a: &SetReleaseChannel) -> R<Output> {
    ctx.owner("workspace.set_release_channel", "changes the release channel")?;
    let channel = a.release_channel.trim();
    if !CHANNELS.contains(&channel) {
        return invalid(format!("the release channels are {}", CHANNELS.join(", ")));
    }
    let mut row = workspace(ctx)?;
    if row.release_channel == channel {
        return skipped("it is that already");
    }
    row.release_channel = channel.to_owned();
    let was = row.update_available.take();
    ctx.put(&mut row)?;
    // Said with nothing on offer too, or no screen is told of the switch.
    ctx.emit(EventKind::ReleaseChannelSet, ctx::row_ref(&row), json!({ "release_channel": row.release_channel }));
    offer_gone(ctx, &row, was.as_ref());
    Ok(Output::Done)
}

/// `workspace.set_auto_update`: whether the hub rolls out a verified
/// release on the track by itself, when in the day, and whether it
/// downloads releases ahead of time: a patch. Changed, an update already
/// offered is looked at by the hub at once (`pill-hub`'s way in wakes the
/// fleet).
pub(crate) fn set_auto_update(ctx: &mut Ctx, a: &SetAutoUpdate) -> R<Output> {
    ctx.owner("workspace.set_auto_update", "changes automatic updates")?;
    if a.is_empty() {
        return invalid("name what to change: `auto_update`, `schedule` or `auto_download`");
    }
    let mut row = workspace(ctx)?;
    let mode = a.auto_update.unwrap_or(row.auto_update);
    // A zone the database does not know would be read as UTC, hours off the
    // member's night. None is the workspace's own, so `auto` says nothing.
    // Refused as it was sent, with `immediately` too, which keeps none.
    if let Some(zone) = a.schedule.as_ref().and_then(|s| s.timezone.as_deref()).map(str::trim).filter(|z| !z.is_empty()) {
        if pill_proto::settings::is_auto_timezone(zone) || !crate::zone::known(zone) {
            return invalid(format!("`{zone}` is not a time zone the time zone database knows; use a name such as `Asia/Dubai`, or leave it out for the workspace's"));
        }
    }
    let schedule = match &a.schedule {
        Some(schedule) => schedule.checked().or_else(invalid)?,
        None => row.auto_update_schedule.clone(),
    };
    let download = a.auto_download.unwrap_or(row.auto_update_download);
    if row.auto_update == mode && row.auto_update_schedule == schedule && row.auto_update_download == download {
        return skipped("it is that already");
    }
    row.auto_update = mode;
    row.auto_update_schedule = schedule;
    row.auto_update_download = download;
    ctx.put(&mut row)?;
    // Without one the revision stays, and no screen is told of the change.
    ctx.emit(
        EventKind::AutoUpdateSet,
        ctx::row_ref(&row),
        json!({ "auto_update": row.auto_update, "schedule": row.auto_update_schedule, "auto_download": row.auto_update_download }),
    );
    Ok(Output::Done)
}

/// `hub.fleet_auto_start`: the hub starts a rollout of the update the
/// record holds, as the workspace's auto-update allows. Checked again here
/// against the row, whatever the hub read before: never started while
/// auto-update is off or its schedule is not open, for another channel or
/// offer than the one held, for one that interrupts threads under
/// `non_interrupting`, over a rollout under way, or again for the same
/// version once a rollout of it halted, was cancelled or is done (the
/// member starts or resumes that one).
pub(crate) fn auto_start(ctx: &mut Ctx, a: &FleetAutoStart) -> R<Output> {
    let mut row = workspace(ctx)?;
    if row.auto_update.is_off() {
        return skipped("auto-update is off");
    }
    let zone = row.auto_update_schedule.timezone.as_deref().unwrap_or(&row.timezone);
    if !row.auto_update_schedule.allows_now(crate::zone::minute_of_day(zone, ctx.now) as u16) {
        return skipped("auto-update's schedule is not open now");
    }
    let version = a.version.trim().trim_start_matches('v').to_owned();
    if version.is_empty() {
        return invalid("name the `version` found");
    }
    if row.release_channel != a.channel {
        return skipped("it was found on another channel than the one followed now");
    }
    let Some(available) = row.update_available.as_ref() else { return skipped("no update is available") };
    if available.version.trim_start_matches('v') != version || available.updates_hub != a.include_hub {
        return skipped("it is not the update available now");
    }
    if row.auto_update == AutoUpdate::NonInterrupting && available.interrupts_threads {
        return skipped("auto-update is set to non-interrupting only");
    }
    if let Some(fleet) = &row.fleet {
        if matches!(fleet.state, RolloutState::Rolling | RolloutState::Paused) {
            return skipped("a rollout is under way");
        }
        let same = fleet.target_version.trim_start_matches('v') == version && fleet.channel == a.channel && fleet.include_hub == a.include_hub;
        if same && matches!(fleet.state, RolloutState::Halted | RolloutState::Cancelled | RolloutState::Done) {
            return skipped("already attempted or stopped for this version");
        }
    }
    let now = ctx.now;
    // After the start it replaces, as a member's start is (`start`).
    let started_at = row.fleet.as_ref().map_or(now, |f| now.max(f.started_at.saturating_add(1)));
    row.fleet = Some(FleetRollout {
        target_version: version.clone(),
        channel: a.channel.clone(),
        state: RolloutState::Rolling,
        wave: 0,
        include_hub: a.include_hub,
        started_at,
        halted: None,
        halted_code: None,
        counts: FleetCounts::default(),
        updated_at: now,
        resumed_at: 0,
    });
    ctx.put(&mut row)?;
    ctx.emit(EventKind::FleetSet, ctx::row_ref(&row), json!({ "fleet": "started", "version": version, "auto": true }));
    Ok(Output::Done)
}
