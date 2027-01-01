//! A rollout as the record keeps it: the hub's reports move it on, and a
//! member's resume is never undone by a halt the hub decided before it
//! read the resume.

use crate::common;

use common::*;
use pill_proto::command::NoArgs;
use pill_proto::fleet::{FailureCode, FleetCounts, FleetProgress, FleetUpdateStart, RolloutState};
use pill_proto::*;

fn rollout(world: &World) -> pill_proto::fleet::FleetRollout {
    world.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().fleet.expect("a rollout")
}

fn halt(resumed_at: Millis) -> FleetProgress {
    FleetProgress {
        target_version: "0.2.0".into(),
        state: RolloutState::Halted,
        wave: 1,
        halted: Some("2 of 3 nodes tried failed or rolled back, more than 5%".into()),
        halted_code: Some(FailureCode::TooManyFailed),
        counts: FleetCounts { nodes: 10, done: 1, failed: 2, ..FleetCounts::default() },
        resumed_at,
        started_at: 0,
    }
}

#[test]
fn a_resume_clears_the_halt_and_a_halt_from_before_it_is_dropped() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    assert_eq!(rollout(&world).resumed_at, 0);

    // The hub's breaker halts it.
    world.pass(MINUTE);
    world.hub(Command::HubFleetProgress(halt(0))).expect("the halt is taken");
    let halted = rollout(&world);
    assert_eq!(halted.state, RolloutState::Halted);
    assert_eq!(halted.halted_code, Some(FailureCode::TooManyFailed));
    assert!(halted.halted.is_some());

    // The member looked and resumed: the halt and its code are gone, and
    // the time of the resume is kept.
    world.pass(MINUTE);
    world.ok(member, Command::FleetUpdateResume(NoArgs::default()));
    let resumed = rollout(&world);
    assert_eq!(resumed.state, RolloutState::Rolling);
    assert_eq!((resumed.halted, resumed.halted_code), (None, None));
    assert_eq!(resumed.resumed_at, world.now);

    // A halt the hub made before it read the resume is stale: dropped, and
    // the rollout stays rolling.
    world.pass(1_000);
    let stale = world.hub(Command::HubFleetProgress(halt(0))).expect("a stale report is not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "{:?}", stale.output);
    let still = rollout(&world);
    assert_eq!(still.state, RolloutState::Rolling);
    assert_eq!((still.halted, still.halted_code), (None, None));

    // One made after it is taken: the nodes failed again.
    world.hub(Command::HubFleetProgress(halt(resumed.resumed_at))).expect("a fresh halt is taken");
    let again = rollout(&world);
    assert_eq!(again.state, RolloutState::Halted);
    assert_eq!(again.halted_code, Some(FailureCode::TooManyFailed));
    assert_eq!(again.resumed_at, resumed.resumed_at, "a report never moves the resume");
}

/// A rolling report is taken whatever `resumed_at` it read: only a halt
/// (and a `paused` report, below) made before the member's resume is
/// stale.
#[test]
fn a_rolling_report_is_taken_whatever_resume_it_read() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    world.ok(member.clone(), Command::FleetUpdatePause(NoArgs::default()));
    world.pass(MINUTE);
    world.ok(member, Command::FleetUpdateResume(NoArgs::default()));
    let moved = FleetProgress { state: RolloutState::Rolling, halted: None, halted_code: None, wave: 2, ..halt(0) };
    world.hub(Command::HubFleetProgress(moved)).expect("taken");
    let row = rollout(&world);
    assert_eq!((row.state, row.wave), (RolloutState::Rolling, 2));
    assert_eq!(row.counts.failed, 2);
}

#[test]
fn a_check_of_the_channel_left_never_lands_on_the_one_switched_to() {
    use pill_proto::fleet::{SetReleaseChannel, UpdateAvailable, UpdateChecked};
    let mut world = World::new();
    let member = world.member();
    let ws = |world: &World| world.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    let found = |version: &str, channel: Option<&str>| UpdateChecked {
        available: Some(UpdateAvailable { version: version.into(), manifest_seq: 4, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads: true, updates_nodes: true, updates_hub: true }),
        running: "0.1.0".into(),
        channel: channel.map(str::to_owned),
    };
    world.hub(Command::HubUpdateChecked(found("0.2.0", Some("stable")))).expect("taken");
    assert_eq!(ws(&world).update_available.unwrap().version, "0.2.0");

    // Switched to redpill: what stable had found is dropped.
    world.ok(member, Command::WorkspaceSetReleaseChannel(SetReleaseChannel { release_channel: "redpill".into() }));
    assert_eq!(ws(&world).update_available, None);

    // A stable look begun before the switch lands after it: skipped.
    let stale = world.hub(Command::HubUpdateChecked(found("0.3.0", Some("stable")))).expect("not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "{:?}", stale.output);
    assert_eq!(ws(&world).update_available, None, "never offered on redpill");

    // Redpill's own is taken.
    world.hub(Command::HubUpdateChecked(found("0.3.0-redpill.1", Some("redpill")))).expect("taken");
    assert_eq!(ws(&world).update_available.unwrap().version, "0.3.0-redpill.1");
    // A hub from before channels says none: taken as before.
    world.hub(Command::HubUpdateChecked(found("0.3.0-redpill.2", None))).expect("taken");
    assert_eq!(ws(&world).update_available.unwrap().version, "0.3.0-redpill.2");

    // The channel is left out of the command when none, as before.
    let json = serde_json::to_value(found("0.2.0", None)).unwrap();
    assert!(json.get("channel").is_none(), "{json}");
}

/// What taking a release does is kept as the hub last found it: a look
/// that finds the same release, but a machine behind it now, moves the row.
#[test]
fn a_check_that_finds_the_same_release_with_another_scope_moves_the_row() {
    use pill_proto::fleet::{UpdateAvailable, UpdateChecked};
    let mut world = World::new();
    let ws = |world: &World| world.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    let found = |updates_nodes: bool, interrupts_threads: bool| UpdateChecked {
        available: Some(UpdateAvailable { version: "0.2.0".into(), manifest_seq: 4, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads, updates_nodes, updates_hub: true }),
        running: "0.1.0".into(),
        channel: Some("stable".into()),
    };
    world.hub(Command::HubUpdateChecked(found(false, false))).expect("taken");
    let held = ws(&world).update_available.unwrap();
    assert!(!held.updates_nodes && !held.interrupts_threads);

    // The same look again: nothing new.
    let again = world.hub(Command::HubUpdateChecked(found(false, false))).expect("not an error");
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);

    // A machine came back behind: the nodes are updated too.
    let moved = world.hub(Command::HubUpdateChecked(found(true, true))).expect("taken");
    assert!(matches!(moved.output, Output::Done), "{:?}", moved.output);
    let held = ws(&world).update_available.unwrap();
    assert!(held.updates_nodes && held.interrupts_threads);

    // The hub's own machine runs threads: they are interrupted, the nodes are not updated.
    world.hub(Command::HubUpdateChecked(found(false, true))).expect("taken");
    let held = ws(&world).update_available.unwrap();
    assert!(!held.updates_nodes && held.interrupts_threads);

    // The same version found again as a node-only catch-up (the hub runs
    // the newest already): the row moves, and says the hub is left alone.
    let nodes_only = |updates_hub: bool| UpdateChecked {
        available: Some(UpdateAvailable { version: "0.2.0".into(), manifest_seq: 4, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads: true, updates_nodes: true, updates_hub }),
        running: "0.1.0".into(),
        channel: Some("stable".into()),
    };
    world.hub(Command::HubUpdateChecked(nodes_only(true))).expect("taken");
    let moved = world.hub(Command::HubUpdateChecked(nodes_only(false))).expect("taken");
    assert!(matches!(moved.output, Output::Done), "{:?}", moved.output);
    assert!(!ws(&world).update_available.unwrap().updates_hub);
    let again = world.hub(Command::HubUpdateChecked(nodes_only(false))).expect("not an error");
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
}

/// Where the desktop app's update stands moves the row when it stands
/// elsewhere, never as a download comes in; it is the hub's alone to say, and
/// the restart into it is no doing of the record's, whoever asks.
#[test]
fn the_desktop_apps_update_moves_the_row_only_where_it_stands_elsewhere() {
    use pill_proto::fleet::{DesktopUpdatePhase, DesktopUpdateState, HubDesktopUpdate};
    let mut world = World::new();
    let ws = |world: &World| world.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    let stands = |phase: &str, bytes: u64| {
        let said = serde_json::json!({ "phase": phase, "running_version": "1.0.2", "available_version": "1.0.3", "downloaded_bytes": bytes, "total_bytes": 300, "install_mode": "self_update", "can_restart": phase == "ready", "updated_at_ms": bytes });
        HubDesktopUpdate { update: Some(serde_json::from_value::<DesktopUpdateState>(said).unwrap()) }
    };
    let none = world.hub(Command::HubDesktopUpdate(HubDesktopUpdate { update: None })).expect("not an error");
    assert!(matches!(none.output, Output::Skipped { .. }), "{:?}", none.output);
    assert!(serde_json::to_value(ws(&world)).unwrap().get("desktop_update").is_none(), "a row with none says nothing of it");

    world.hub(Command::HubDesktopUpdate(stands("downloading", 1))).expect("taken");
    let rev = ws(&world).rev;
    let more = world.hub(Command::HubDesktopUpdate(stands("downloading", 200))).expect("not an error");
    assert!(matches!(more.output, Output::Skipped { .. }), "{:?}", more.output);
    assert_eq!(ws(&world).rev, rev, "more bytes write nothing");
    let ready = world.hub(Command::HubDesktopUpdate(stands("ready", 300))).expect("taken");
    assert!(matches!(ready.output, Output::Done), "{:?}", ready.output);
    let held = ws(&world).desktop_update.unwrap();
    assert_eq!((held.phase, held.can_restart, held.available_version.as_deref()), (DesktopUpdatePhase::Ready, true, Some("1.0.3")));
    assert!(ws(&world).rev > rev);
    let said: Vec<_> = ready.events.iter().filter(|event| event.kind == EventKind::DesktopUpdateSet).map(|event| event.detail.clone()).collect();
    assert_eq!(said, [serde_json::json!({ "phase": "ready", "version": "1.0.3" })], "the revision moves by it");
    let rev = ws(&world).rev;

    let member = world.member();
    world.refused(member.clone(), Command::HubDesktopUpdate(HubDesktopUpdate { update: None }));
    world.refused(member.clone(), Command::FleetDesktopRestart(Default::default()));
    world.refused(member.clone(), Command::FleetDesktopUpdate(Default::default()));
    world.refused(member, Command::FleetDesktopCancelRestart(Default::default()));
    assert!(ws(&world).desktop_update.is_some(), "as it was");
    world.hub(Command::HubDesktopUpdate(HubDesktopUpdate { update: None })).expect("taken");
    assert_eq!(ws(&world).desktop_update, None);
    assert!(ws(&world).rev > rev, "and gone, every screen is told so too");
}

/// [B105] The hub steps a cancelled rollout too, and says `cancelled` with
/// its counts. A report of that kind written before the member started the
/// same version again never cancels the new rollout; while the rollout is
/// cancelled, it still moves the counts on.
#[test]
fn a_cancelled_report_moves_a_cancelled_rollouts_counts_but_never_cancels_a_new_one() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    world.pass(MINUTE);
    world.ok(member.clone(), Command::FleetUpdateCancel(NoArgs::default()));
    assert_eq!(rollout(&world).state, RolloutState::Cancelled);

    // The hub settles what was under way and says so.
    let settled = FleetProgress { state: RolloutState::Cancelled, halted: None, halted_code: None, counts: FleetCounts { nodes: 10, done: 9, failed: 1, ..FleetCounts::default() }, ..halt(0) };
    world.pass(1_000);
    let taken = world.hub(Command::HubFleetProgress(settled.clone())).expect("taken");
    assert!(matches!(taken.output, Output::Done), "{:?}", taken.output);
    let row = rollout(&world);
    assert_eq!(row.state, RolloutState::Cancelled);
    assert_eq!(row.counts, settled.counts, "the counts of a cancelled rollout move on");
    assert_eq!((row.halted, row.halted_code), (None, None));

    // The member starts the same version again; a cancelled report the hub
    // made before it read the start comes after.
    world.pass(MINUTE);
    world.ok(member, Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    assert_eq!(rollout(&world).state, RolloutState::Rolling);
    world.pass(1_000);
    let stale = world.hub(Command::HubFleetProgress(FleetProgress { counts: FleetCounts { nodes: 10, done: 3, ..FleetCounts::default() }, ..settled })).expect("a stale report is not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "{:?}", stale.output);
    let still = rollout(&world);
    assert_eq!(still.state, RolloutState::Rolling, "only a member cancels a rollout");
    assert_eq!(still.counts, FleetCounts::default(), "nothing of the stale report is taken");
}

/// [B105 follow-up] A report names the start of the rollout it is of: one
/// of an earlier start of the same version (cancelled, then started again)
/// is dropped, whatever it says, and one of this start is taken. A hub from
/// before says no start (0): taken as before, though a `cancelled` of it
/// still never cancels a rollout under way.
#[test]
fn a_report_of_an_earlier_start_of_the_same_version_never_lands_on_the_new_one() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    let first = rollout(&world).started_at;
    let rolling = |wave, started_at| FleetProgress { state: RolloutState::Rolling, halted: None, halted_code: None, wave, started_at, ..halt(0) };
    world.pass(1_000);
    world.hub(Command::HubFleetProgress(rolling(1, first))).expect("taken");
    assert_eq!(rollout(&world).wave, 1);

    world.pass(MINUTE);
    world.ok(member.clone(), Command::FleetUpdateCancel(NoArgs::default()));
    world.pass(MINUTE);
    world.ok(member, Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    let second = rollout(&world);
    assert!(second.started_at > first);
    assert_eq!((second.state, second.wave), (RolloutState::Rolling, 0));

    // What the hub made of the first start, landing late: dropped.
    world.pass(1_000);
    let done = FleetProgress { state: RolloutState::Done, wave: 3, counts: FleetCounts { nodes: 10, done: 10, ..FleetCounts::default() }, ..rolling(3, first) };
    let stale = [done, FleetProgress { started_at: first, ..halt(0) }, rolling(2, first)];
    for report in stale {
        let state = report.state;
        let out = world.hub(Command::HubFleetProgress(report)).expect("a stale report is not an error");
        assert!(matches!(out.output, Output::Skipped { .. }), "{state:?}: {:?}", out.output);
    }
    let still = rollout(&world);
    assert_eq!((still.state, still.wave, still.counts), (RolloutState::Rolling, 0, FleetCounts::default()), "nothing of the earlier start is taken");
    assert_eq!((still.halted, still.halted_code), (None, None));

    // Of this start: taken.
    let fresh = world.hub(Command::HubFleetProgress(rolling(1, second.started_at))).expect("taken");
    assert!(matches!(fresh.output, Output::Done), "{:?}", fresh.output);
    assert_eq!(rollout(&world).wave, 1);

    // A hub from before says no start: taken as before.
    let legacy = world.hub(Command::HubFleetProgress(rolling(2, 0))).expect("taken");
    assert!(matches!(legacy.output, Output::Done), "{:?}", legacy.output);
    assert_eq!(rollout(&world).wave, 2);
    // Its `cancelled` still never cancels the rollout under way.
    let cancelled = FleetProgress { state: RolloutState::Cancelled, ..rolling(2, 0) };
    let out = world.hub(Command::HubFleetProgress(cancelled)).expect("not an error");
    assert!(matches!(out.output, Output::Skipped { .. }), "{:?}", out.output);
    assert_eq!(rollout(&world).state, RolloutState::Rolling);
}

/// A rollout started again always starts after the one it replaces: with
/// the clock stepped back, or in the same millisecond, `started_at` still
/// moves on, and a report of the earlier start never lands on the new one.
#[test]
fn a_restart_after_the_clock_steps_back_or_in_the_same_millisecond_still_starts_later() {
    let mut world = World::new();
    let member = world.member();
    world.pass(10 * MINUTE);
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    let first = rollout(&world).started_at;
    world.ok(member.clone(), Command::FleetUpdateCancel(NoArgs::default()));

    // The clock steps back: the new start is still after the first.
    world.now -= 5 * MINUTE;
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    let second = rollout(&world).started_at;
    assert!(second > first, "{second} after {first}");
    assert_eq!(second, first + 1);

    // A report of the first start is of an earlier rollout.
    let report = FleetProgress { state: RolloutState::Rolling, halted: None, halted_code: None, wave: 2, started_at: first, ..halt(0) };
    let stale = world.hub(Command::HubFleetProgress(report)).expect("a stale report is not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "{:?}", stale.output);
    assert_eq!(rollout(&world).wave, 0);

    // Called off and started again in the same millisecond: later again.
    world.ok(member.clone(), Command::FleetUpdateCancel(NoArgs::default()));
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    let third = rollout(&world).started_at;
    assert_eq!(third, second + 1);

    // With the clock ahead again, the start is the clock's own.
    world.ok(member.clone(), Command::FleetUpdateCancel(NoArgs::default()));
    world.pass(10 * MINUTE);
    world.ok(member, Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    assert_eq!(rollout(&world).started_at, world.now);
}

/// A resume always comes after the one before it: with the clock stepped
/// back, or in the same millisecond, `resumed_at` still rises, so a halt
/// the hub made before it read the new resume is dropped, and the hub
/// (which takes a resume only once `resumed_at` rises) sees it.
#[test]
fn a_resume_after_the_clock_steps_back_or_in_the_same_millisecond_still_resumes_later() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    world.pass(MINUTE);
    world.hub(Command::HubFleetProgress(halt(0))).expect("the halt is taken");
    world.pass(10 * MINUTE);
    world.ok(member.clone(), Command::FleetUpdateResume(NoArgs::default()));
    let first = rollout(&world).resumed_at;
    // The nodes fail again: the hub halts it, having read that resume.
    world.pass(MINUTE);
    world.hub(Command::HubFleetProgress(halt(first))).expect("a fresh halt is taken");
    assert_eq!(rollout(&world).state, RolloutState::Halted);

    // The clock steps back; the member resumes again.
    world.now -= 5 * MINUTE;
    world.ok(member.clone(), Command::FleetUpdateResume(NoArgs::default()));
    let second = rollout(&world).resumed_at;
    assert!(second > first, "{second} after {first}");
    assert_eq!(second, first + 1);
    // The hub's next report, made before it read this resume: dropped.
    let stale = world.hub(Command::HubFleetProgress(halt(first))).expect("a stale report is not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "a halt from before the resume undid it: {:?}", stale.output);
    assert_eq!(rollout(&world).state, RolloutState::Rolling);

    // Halted again and resumed in the same millisecond: later again.
    world.hub(Command::HubFleetProgress(halt(second))).expect("a fresh halt is taken");
    world.now -= 1;
    world.ok(member.clone(), Command::FleetUpdateResume(NoArgs::default()));
    let third = rollout(&world).resumed_at;
    assert_eq!(third, second + 1);
    world.now -= 1;
    let stale = world.hub(Command::HubFleetProgress(halt(second))).expect("a stale report is not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "{:?}", stale.output);
    assert_eq!(rollout(&world).state, RolloutState::Rolling);

    // With the clock ahead again, the resume is the clock's own.
    world.hub(Command::HubFleetProgress(halt(third))).expect("a fresh halt is taken");
    world.pass(10 * MINUTE);
    world.ok(member, Command::FleetUpdateResume(NoArgs::default()));
    assert_eq!(rollout(&world).resumed_at, world.now);
}

/// The hub read the rollout paused and reports it so; the member resumed
/// it in between. The report is of a rollout it saw paused: it never
/// pauses the resumed one again.
#[test]
fn a_paused_report_made_before_the_resume_never_pauses_it_again() {
    let mut world = World::new();
    let member = world.member();
    world.ok(member.clone(), Command::FleetUpdateStart(FleetUpdateStart { version: Some("0.2.0".into()), include_hub: false }));
    world.pass(MINUTE);
    world.ok(member.clone(), Command::FleetUpdatePause(NoArgs::default()));
    let read = rollout(&world);
    assert_eq!(read.state, RolloutState::Paused);
    let paused = FleetProgress { state: RolloutState::Paused, halted: None, halted_code: None, wave: 1, resumed_at: read.resumed_at, started_at: read.started_at, ..halt(0) };
    // Taken while it is paused: its counts move.
    world.pass(1_000);
    world.hub(Command::HubFleetProgress(paused.clone())).expect("a paused report of a paused rollout is taken");
    assert_eq!((rollout(&world).state, rollout(&world).wave), (RolloutState::Paused, 1));
    world.pass(1_000);
    world.ok(member, Command::FleetUpdateResume(NoArgs::default()));
    world.pass(1_000);
    let stale = world.hub(Command::HubFleetProgress(FleetProgress { wave: 2, ..paused })).expect("a stale report is not an error");
    assert!(matches!(stale.output, Output::Skipped { .. }), "a paused report undid the resume: {:?}", stale.output);
    let after = rollout(&world);
    assert_eq!((after.state, after.wave), (RolloutState::Rolling, 1));
}
