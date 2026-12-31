//! Auto-update: the member turns it on (never a thread by itself), and the
//! hub's start of the update it found (`hub.fleet_auto_start`) is checked
//! again against the workspace row before any rollout starts.

use crate::common;

use common::*;
use pill_proto::command::NoArgs;
use pill_proto::fleet::{AutoUpdate, AutoUpdateSchedule, AutoUpdateTiming, FleetAutoStart, FleetCounts, FleetProgress, RolloutState, SetAutoUpdate, SetReleaseChannel, UpdateAvailable, UpdateChecked};
use pill_proto::*;
use pill_record::RecordStore;

fn ws(world: &World) -> Workspace {
    world.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn set(world: &mut World, to: AutoUpdate) -> Applied {
    let member = world.member();
    world.ok(member, Command::WorkspaceSetAutoUpdate(SetAutoUpdate::mode(to)))
}

fn found(world: &mut World, version: &str, interrupts_threads: bool, updates_hub: bool) {
    let checked = UpdateChecked {
        available: Some(UpdateAvailable { version: version.into(), manifest_seq: 7, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads, updates_nodes: true, updates_hub }),
        running: "0.1.0".into(),
        channel: Some("stable".into()),
    };
    world.hub(Command::HubUpdateChecked(checked)).expect("taken");
}

fn auto(version: &str, include_hub: bool) -> Command {
    Command::HubFleetAutoStart(FleetAutoStart { version: version.into(), channel: "stable".into(), include_hub })
}

fn skipped_with(applied: &Applied, words: &str) {
    match &applied.output {
        Output::Skipped { reason } => assert!(reason.contains(words), "skipped for `{reason}`, not `{words}`"),
        other => panic!("not skipped ({words}): {other:?}"),
    }
}

fn settle(world: &mut World, version: &str, state: RolloutState) {
    let started_at = ws(world).fleet.unwrap().started_at;
    let report = FleetProgress { target_version: version.into(), state, wave: 4, halted: None, halted_code: None, counts: FleetCounts::default(), resumed_at: 0, started_at };
    world.hub(Command::HubFleetProgress(report)).expect("taken");
}

#[test]
fn auto_update_is_off_by_default_set_by_the_member_and_kept_off_the_wire_when_off() {
    let mut world = World::new();
    assert_eq!(ws(&world).auto_update, AutoUpdate::Off);
    let json = serde_json::to_value(ws(&world)).unwrap();
    assert!(json.get("auto_update").is_none(), "off is left out: {json}");

    let done = set(&mut world, AutoUpdate::NonInterrupting);
    assert!(matches!(done.output, Output::Done), "{:?}", done.output);
    assert_eq!(ws(&world).auto_update, AutoUpdate::NonInterrupting);
    assert_eq!(serde_json::to_value(ws(&world)).unwrap()["auto_update"], "non_interrupting");

    let again = set(&mut world, AutoUpdate::NonInterrupting);
    skipped_with(&again, "it is that already");

    set(&mut world, AutoUpdate::All);
    assert_eq!(ws(&world).auto_update, AutoUpdate::All);
    set(&mut world, AutoUpdate::Off);
    assert_eq!(ws(&world).auto_update, AutoUpdate::Off);

    // A workspace row from before auto-update reads as off.
    let mut old = serde_json::to_value(ws(&world)).unwrap();
    old.as_object_mut().unwrap().remove("auto_update");
    let read: Workspace = serde_json::from_value(old).unwrap();
    assert_eq!(read.auto_update, AutoUpdate::Off);
}

fn schedule(timing: AutoUpdateTiming, minutes: Option<(u16, u16)>, zone: Option<&str>) -> SetAutoUpdate {
    let schedule = AutoUpdateSchedule { timing, start_minute: minutes.map(|m| m.0), end_minute: minutes.map(|m| m.1), timezone: zone.map(str::to_owned) };
    SetAutoUpdate { schedule: Some(schedule), ..SetAutoUpdate::default() }
}

#[test]
fn a_patch_changes_what_it_names_and_the_defaults_are_kept_off_the_wire() {
    let mut world = World::new();
    let member = world.member();
    let empty = world.refused(member.clone(), Command::WorkspaceSetAutoUpdate(SetAutoUpdate::default()));
    assert!(matches!(empty, Rejected::Invalid { .. }), "{empty:?}");
    let json = serde_json::to_value(ws(&world)).unwrap();
    assert!(json.get("auto_update_schedule").is_none() && json.get("auto_update_download").is_none(), "{json}");

    set(&mut world, AutoUpdate::All);
    world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(schedule(AutoUpdateTiming::Custom, Some((1380, 60)), Some("Asia/Dubai"))));
    world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(SetAutoUpdate { auto_download: Some(true), ..SetAutoUpdate::default() }));
    let row = ws(&world);
    assert_eq!((row.auto_update, row.auto_update_schedule.window(), row.auto_update_download), (AutoUpdate::All, Some((1380, 60)), true));
    let again = world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(SetAutoUpdate { auto_download: Some(true), ..SetAutoUpdate::default() }));
    skipped_with(&again, "it is that already");
    // A named window lets the custom minutes go; the zone is its own.
    world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(schedule(AutoUpdateTiming::Night, Some((1, 2)), None)));
    assert_eq!(serde_json::to_value(ws(&world)).unwrap()["auto_update_schedule"], serde_json::json!({ "timing": "night" }));
    // Turned off, the schedule and the downloads stay as they were chosen.
    set(&mut world, AutoUpdate::Off);
    assert!(ws(&world).auto_update_download && ws(&world).auto_update_schedule.timing == AutoUpdateTiming::Night);

    for bad in [
        schedule(AutoUpdateTiming::Custom, None, None),
        schedule(AutoUpdateTiming::Custom, Some((60, 60)), None),
        schedule(AutoUpdateTiming::Custom, Some((60, 1440)), None),
        schedule(AutoUpdateTiming::Night, None, Some("Mars/Olympus")),
        schedule(AutoUpdateTiming::Night, None, Some("auto")),
        schedule(AutoUpdateTiming::Immediately, None, Some("Mars/Olympus")),
    ] {
        let refused = world.refused(member.clone(), Command::WorkspaceSetAutoUpdate(bad.clone()));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad:?}: {refused:?}");
    }
    assert_eq!(ws(&world).auto_update_schedule.timing, AutoUpdateTiming::Night, "nothing of a refused one is kept");
}

/// Each choice changed moves the revision on to the row's: screens are told
/// of what moved it alone, so one that did not stayed unseen until something
/// else of the workspace changed. One that changes nothing moves nothing.
#[test]
fn every_choice_changed_is_told_to_the_screens() {
    let mut world = World::new();
    let member = world.member();
    let (off, all) = (SetAutoUpdate::mode(AutoUpdate::Off), SetAutoUpdate::mode(AutoUpdate::All));
    let ahead = |on| SetAutoUpdate { auto_download: Some(on), ..SetAutoUpdate::default() };
    let hours = schedule(AutoUpdateTiming::Custom, Some((1380, 60)), None);
    for change in [all, hours, schedule(AutoUpdateTiming::Night, None, None), ahead(true), ahead(false), schedule(AutoUpdateTiming::Immediately, None, None), off] {
        let before = world.store.revision();
        let done = world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(change.clone()));
        let row = ws(&world);
        assert!(done.revision > before && row.rev == done.revision && world.store.revision() == row.rev, "{change:?}: {before:?}, {:?}, {:?}", done.revision, row.rev);
        let said = events_of(&done.events, EventKind::AutoUpdateSet);
        assert_eq!(said.len(), 1, "{change:?}");
        assert_eq!(said[0].detail, serde_json::json!({ "auto_update": row.auto_update, "schedule": row.auto_update_schedule, "auto_download": row.auto_update_download }));

        let again = world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(change));
        skipped_with(&again, "it is that already");
        assert!(again.events.is_empty() && again.revision == row.rev);
    }
}

/// What a command that moved the workspace row said, once it is seen to have
/// moved the revision on to the row's, as a screen needs to be told of it.
fn told(world: &World, before: Revision, done: &Applied) -> Vec<(EventKind, serde_json::Value)> {
    let row = ws(world);
    assert!(matches!(done.output, Output::Done), "{:?}", done.output);
    assert!(done.revision > before && row.rev == done.revision && world.store.revision() == row.rev, "{before:?}, {:?}, {:?}", done.revision, row.rev);
    done.events.iter().map(|e| (e.kind, e.detail.clone())).collect()
}

/// A switch of tracks is told to the screens with nothing on offer as with a
/// release on offer, which is said gone besides.
#[test]
fn every_switch_of_tracks_is_told_to_the_screens() {
    let mut world = World::new();
    let member = world.member();
    let to = |channel: &str| Command::WorkspaceSetReleaseChannel(SetReleaseChannel { release_channel: channel.into() });
    let switched = |channel: &str| (EventKind::ReleaseChannelSet, serde_json::json!({ "release_channel": channel }));

    for channel in ["redpill", "stable"] {
        assert!(ws(&world).update_available.is_none());
        let before = world.store.revision();
        let done = world.ok(member.clone(), to(channel));
        assert_eq!(told(&world, before, &done), [switched(channel)]);

        let again = world.ok(member.clone(), to(channel));
        skipped_with(&again, "it is that already");
        assert!(again.events.is_empty() && again.revision == done.revision);
    }

    found(&mut world, "0.2.0", false, true);
    let before = world.store.revision();
    let done = world.ok(member, to("redpill"));
    let gone = (EventKind::UpdateAvailable, serde_json::json!({ "version": "0.2.0", "cleared": true }));
    assert_eq!(told(&world, before, &done), [switched("redpill"), gone]);
}

/// Each step the hub reports of a rollout is told to the screens, and never
/// as a rollout started or steered.
#[test]
fn every_step_of_a_rollout_is_told_to_the_screens() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member, Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: Some("0.2.0".into()), include_hub: true }));
    let started_at = ws(&world).fleet.unwrap().started_at;
    let step = |state, wave, done| FleetProgress { target_version: "0.2.0".into(), state, wave, halted: None, halted_code: None, counts: FleetCounts { nodes: 3, done, ..FleetCounts::default() }, resumed_at: 0, started_at };
    let steps = [
        (step(RolloutState::Rolling, 1, 0), "rolling"),
        // The counts alone moved.
        (step(RolloutState::Rolling, 1, 1), "rolling"),
        (FleetProgress { halted: Some("too many failed".into()), ..step(RolloutState::Halted, 1, 1) }, "halted"),
        (step(RolloutState::Done, 2, 3), "done"),
    ];
    for (report, state) in steps {
        let before = world.store.revision();
        let done = world.hub(Command::HubFleetProgress(report.clone())).expect("taken");
        assert_eq!(told(&world, before, &done), [(EventKind::FleetProgressed, serde_json::json!({ "version": "0.2.0", "state": state, "wave": report.wave }))]);

        let again = world.hub(Command::HubFleetProgress(report)).expect("not an error");
        skipped_with(&again, "it is that already");
        assert!(again.events.is_empty() && again.revision == done.revision);
    }
}

/// A look that moves the row with the same release on offer, or none before
/// and after, is told to the screens, but not as a release to notify of.
#[test]
fn every_look_that_moves_the_row_is_told_to_the_screens() {
    let mut world = World::new();
    let look = |version: Option<&str>, manifest_seq, updates_nodes, running: &str| {
        let available = version.map(|v| UpdateAvailable { version: v.into(), manifest_seq, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads: false, updates_nodes, updates_hub: true });
        Command::HubUpdateChecked(UpdateChecked { available, running: running.into(), channel: Some("stable".into()) })
    };
    let looks = [
        // Nothing on offer: the hub's own version alone.
        (look(None, 0, false, "0.1.0"), EventKind::UpdateChecked, serde_json::json!({ "version": null, "running": "0.1.0" })),
        (look(Some("0.2.0"), 7, false, "0.1.0"), EventKind::UpdateAvailable, serde_json::json!({ "version": "0.2.0", "channel": "stable", "updates_hub": true, "updates_nodes": false, "interrupts_threads": false })),
        // The same release: another scope, manifest, build, then hub.
        (look(Some("0.2.0"), 7, true, "0.1.0"), EventKind::UpdateChecked, serde_json::json!({ "version": "0.2.0", "running": "0.1.0" })),
        (look(Some("0.2.0"), 8, true, "0.1.0"), EventKind::UpdateChecked, serde_json::json!({ "version": "0.2.0", "running": "0.1.0" })),
        (look(Some("v0.2.0+abc"), 8, true, "0.1.0"), EventKind::UpdateChecked, serde_json::json!({ "version": "0.2.0", "running": "0.1.0" })),
        (look(Some("v0.2.0+abc"), 8, true, "0.1.1"), EventKind::UpdateChecked, serde_json::json!({ "version": "0.2.0", "running": "0.1.1" })),
        (look(None, 0, false, "0.2.0"), EventKind::UpdateAvailable, serde_json::json!({ "version": "0.2.0", "cleared": true })),
    ];
    for (command, kind, detail) in looks {
        let before = world.store.revision();
        let done = world.hub(command.clone()).expect("taken");
        assert_eq!(told(&world, before, &done), [(kind, detail)]);

        let again = world.hub(command).expect("not an error");
        skipped_with(&again, "nothing new");
        assert!(again.events.is_empty() && again.revision == done.revision);
    }
}

/// The record holds the hub's own start to the schedule, whatever the hub
/// read; a member's start never is. The test's clock stands at 09:00 UTC.
#[test]
fn a_start_outside_the_schedule_is_skipped_and_a_members_never_is() {
    let mut world = World::new();
    let member = world.member();
    set(&mut world, AutoUpdate::All);
    found(&mut world, "0.2.0", false, true);
    for shut in [schedule(AutoUpdateTiming::Night, None, Some("UTC")), schedule(AutoUpdateTiming::Custom, Some((10 * 60, 11 * 60)), Some("UTC"))] {
        world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(shut));
        skipped_with(&world.hub(auto("0.2.0", true)).unwrap(), "schedule is not open");
        assert!(ws(&world).fleet.is_none());
    }
    // 09:00 UTC is 02:00 in Phoenix: its night.
    world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(schedule(AutoUpdateTiming::Night, None, Some("America/Phoenix"))));
    let out = world.hub(auto("0.2.0", true)).expect("taken");
    assert!(matches!(out.output, Output::Done), "{:?}", out.output);

    let mut world = World::new();
    let member = world.member();
    found(&mut world, "0.2.0", false, true);
    world.ok(member.clone(), Command::WorkspaceSetAutoUpdate(schedule(AutoUpdateTiming::Night, None, Some("UTC"))));
    world.ok(member, Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: None, include_hub: true }));
    assert_eq!(ws(&world).fleet.unwrap().state, RolloutState::Rolling);
}

/// A release is told of once, as it is first offered; and told gone when it
/// is offered no more.
#[test]
fn a_release_found_is_said_once_per_version_and_said_gone() {
    let mut world = World::new();
    let look = |world: &mut World, version: Option<&str>, interrupts_threads: bool| {
        let available = version.map(|v| UpdateAvailable { version: v.into(), manifest_seq: 7, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads, updates_nodes: true, updates_hub: true });
        let out = world.hub(Command::HubUpdateChecked(UpdateChecked { available, running: "0.1.0".into(), channel: Some("stable".into()) })).expect("taken");
        events_of(&out.events, EventKind::UpdateAvailable).iter().map(|e| e.detail.clone()).collect::<Vec<_>>()
    };
    let said = look(&mut world, Some("v0.2.0+abc"), false);
    assert_eq!(said, [serde_json::json!({ "version": "0.2.0", "channel": "stable", "updates_hub": true, "updates_nodes": true, "interrupts_threads": false })]);
    assert!(look(&mut world, Some("0.2.0"), false).is_empty(), "the same look again");
    assert!(look(&mut world, Some("0.2.0"), true).is_empty(), "another scope of the same release");
    assert_eq!(look(&mut world, Some("0.3.0"), true).len(), 1, "a newer one");
    assert_eq!(look(&mut world, None, true), [serde_json::json!({ "version": "0.3.0", "cleared": true })]);
    assert!(look(&mut world, None, true).is_empty());

    look(&mut world, Some("0.3.0"), true);
    let member = world.member();
    let switched = world.ok(member, Command::WorkspaceSetReleaseChannel(SetReleaseChannel { release_channel: "redpill".into() }));
    assert_eq!(events_of(&switched.events, EventKind::UpdateAvailable).len(), 1, "another track: the offer is gone");
}

#[test]
fn only_the_hub_starts_an_auto_update() {
    let mut world = World::new();
    set(&mut world, AutoUpdate::All);
    found(&mut world, "0.2.0", false, true);
    let member = world.member();
    assert!(world.send(member, auto("0.2.0", true)).is_err(), "a member never sends the hub's own start");
    assert!(ws(&world).fleet.is_none());
}

#[test]
fn off_never_starts_anything() {
    let mut world = World::new();
    found(&mut world, "0.2.0", false, true);
    let out = world.hub(auto("0.2.0", true)).expect("not an error");
    skipped_with(&out, "auto-update is off");
    assert!(ws(&world).fleet.is_none());
}

#[test]
fn non_interrupting_skips_an_interrupting_release_and_starts_one_that_is_not() {
    let mut world = World::new();
    set(&mut world, AutoUpdate::NonInterrupting);
    found(&mut world, "0.2.0", true, true);
    let out = world.hub(auto("0.2.0", true)).expect("not an error");
    skipped_with(&out, "non-interrupting only");
    assert!(ws(&world).fleet.is_none());

    // The same release found again, interrupting nothing now.
    found(&mut world, "0.2.0", false, true);
    let out = world.hub(auto("0.2.0", true)).expect("taken");
    assert!(matches!(out.output, Output::Done), "{:?}", out.output);
    let fleet = ws(&world).fleet.unwrap();
    assert_eq!((fleet.target_version.as_str(), fleet.state, fleet.include_hub, fleet.channel.as_str()), ("0.2.0", RolloutState::Rolling, true, "stable"));
    let set_events = events_of(&out.events, EventKind::FleetSet);
    assert_eq!(set_events.len(), 1);
    assert_eq!(set_events[0].detail["auto"], true);
}

#[test]
fn all_starts_an_interrupting_release_and_a_catch_up_of_the_machines() {
    let mut world = World::new();
    set(&mut world, AutoUpdate::All);
    found(&mut world, "v0.2.0", true, true);
    let out = world.hub(auto("v0.2.0", true)).expect("taken");
    assert!(matches!(out.output, Output::Done), "{:?}", out.output);
    assert_eq!(ws(&world).fleet.unwrap().target_version, "0.2.0");
    settle(&mut world, "0.2.0", RolloutState::Done);

    // A catch-up of the machines alone: the hub stays as it is.
    found(&mut world, "0.2.1", true, false);
    let out = world.hub(auto("0.2.1", false)).expect("taken");
    assert!(matches!(out.output, Output::Done), "{:?}", out.output);
    let fleet = ws(&world).fleet.unwrap();
    assert_eq!((fleet.target_version.as_str(), fleet.include_hub), ("0.2.1", false));
}

#[test]
fn a_start_of_another_offer_or_channel_than_the_one_held_is_skipped() {
    let mut world = World::new();
    set(&mut world, AutoUpdate::All);
    let none = world.hub(auto("0.2.0", true)).expect("not an error");
    skipped_with(&none, "no update is available");

    found(&mut world, "0.2.0", false, true);
    skipped_with(&world.hub(auto("0.3.0", true)).unwrap(), "not the update available now");
    skipped_with(&world.hub(auto("0.2.0", false)).unwrap(), "not the update available now");
    let other = world.hub(Command::HubFleetAutoStart(FleetAutoStart { version: "0.2.0".into(), channel: "redpill".into(), include_hub: true })).unwrap();
    skipped_with(&other, "another channel");
    assert!(ws(&world).fleet.is_none());

    // Switched tracks: what stable found is dropped, so a stable start is skipped.
    let member = world.member();
    world.ok(member, Command::WorkspaceSetReleaseChannel(SetReleaseChannel { release_channel: "redpill".into() }));
    skipped_with(&world.hub(auto("0.2.0", true)).unwrap(), "another channel");
    assert!(ws(&world).fleet.is_none());
}

#[test]
fn a_rollout_under_way_is_never_replaced() {
    let mut world = World::new();
    set(&mut world, AutoUpdate::All);
    found(&mut world, "0.2.0", false, true);
    world.hub(auto("0.2.0", true)).expect("taken");
    found(&mut world, "0.3.0", false, true);
    skipped_with(&world.hub(auto("0.3.0", true)).unwrap(), "a rollout is under way");
    let member = world.member();
    world.ok(member, Command::FleetUpdatePause(NoArgs::default()));
    skipped_with(&world.hub(auto("0.3.0", true)).unwrap(), "a rollout is under way");
    assert_eq!(ws(&world).fleet.unwrap().target_version, "0.2.0");
}

#[test]
fn a_version_halted_cancelled_or_done_is_never_started_again_by_itself_but_a_newer_one_is() {
    for stop in [RolloutState::Halted, RolloutState::Cancelled, RolloutState::Done] {
        let mut world = World::new();
        set(&mut world, AutoUpdate::All);
        found(&mut world, "0.2.0", false, true);
        world.hub(auto("0.2.0", true)).expect("taken");
        world.pass(MINUTE);
        if stop == RolloutState::Cancelled {
            let member = world.member();
            world.ok(member, Command::FleetUpdateCancel(NoArgs::default()));
        } else {
            settle(&mut world, "0.2.0", stop);
        }
        assert_eq!(ws(&world).fleet.unwrap().state, stop);
        let first = ws(&world).fleet.unwrap().started_at;

        skipped_with(&world.hub(auto("0.2.0", true)).unwrap(), "already attempted or stopped");
        assert_eq!(ws(&world).fleet.unwrap().state, stop, "{stop:?} left as it was");

        // A newer release found after it: started, later than the one before.
        world.pass(MINUTE);
        found(&mut world, "0.3.0", false, true);
        let out = world.hub(auto("0.3.0", true)).expect("taken");
        assert!(matches!(out.output, Output::Done), "{stop:?}: {:?}", out.output);
        let fleet = ws(&world).fleet.unwrap();
        assert_eq!((fleet.target_version.as_str(), fleet.state), ("0.3.0", RolloutState::Rolling));
        assert!(fleet.started_at > first);
    }
}
