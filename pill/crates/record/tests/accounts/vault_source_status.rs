//! A vault source's status judged on where the source synced (`if_locality`)
//! or on how it reached its manager (`if_reach`): kept while that still holds,
//! dropped once the owner has changed it.

use crate::common;

use common::*;
use pill_proto::vault::*;
use pill_proto::*;

fn source(w: &World) -> VaultSource {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().vault_sources[0].clone()
}

fn halted() -> VaultSourceStatus {
    VaultSourceStatus { halted: true, consecutive_failures: 1, last_error_code: Some("locality_mismatch".into()), last_error_at: Some(1), ..Default::default() }
}

fn says(if_locality: Option<SyncLocality>) -> Command {
    Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: halted(), if_locality, if_reach: None })
}

/// A world with one source, synced on the hub.
fn world() -> World {
    let mut w = World::new();
    let add = serde_json::json!({ "id": "vs_keeper", "provider": "keeper", "label": "Keeper", "locality": "hub", "schedule": { "every": "6h" }, "has_credential": true });
    w.ok(w.member(), Command::VaultSourceAdd(serde_json::from_value(add).unwrap()));
    w
}

#[test]
fn a_halt_judged_where_the_source_still_syncs_is_kept() {
    let mut w = world();
    assert_eq!(w.hub(says(Some(SyncLocality::Hub))).unwrap().output, Output::Done);
    assert_eq!(source(&w).status, halted());
    assert!(matches!(w.hub(says(Some(SyncLocality::Hub))).unwrap().output, Output::Skipped { .. }), "it is that already");
}

#[test]
fn a_halt_judged_before_the_owner_moved_the_source_is_dropped() {
    let mut w = world();
    let before = source(&w);
    // Judged while it was on a machine pool; on the hub by the time it lands.
    let applied = w.hub(says(Some(SyncLocality::MachinePool))).unwrap();
    assert!(matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
    assert!(applied.events.is_empty(), "{:?}", applied.events);
    assert_eq!(source(&w), before, "nothing of it is kept");
}

/// One written before `if_locality` and `if_reach` were there reads and applies as it did,
/// and one that names none is written as it was.
#[test]
fn a_status_that_names_no_locality_is_kept_as_before() {
    let mut w = world();
    let old = serde_json::json!({ "id": "vs_keeper", "status": halted() });
    let read: VaultSourceStatusSet = serde_json::from_value(old.clone()).unwrap();
    assert_eq!((read.if_locality, read.if_reach), (None, None));
    assert_eq!(serde_json::to_value(&read).unwrap(), old);
    assert!(old["status"].get("unread").is_none() && !read.status.unread, "nor one with nothing unread");
    assert_eq!(w.hub(Command::HubVaultSourceStatus(read)).unwrap().output, Output::Done);
    assert_eq!(source(&w).status, halted());
}

fn update(w: &mut World, change: serde_json::Value) {
    let mut all = serde_json::json!({ "id": "vs_keeper" });
    all.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    w.ok(w.member(), Command::VaultSourceUpdate(serde_json::from_value(all).unwrap()));
}

/// A world whose source's sign-in was refused.
fn refused() -> (World, VaultSourceStatus) {
    let mut w = world();
    let status = VaultSourceStatus { last_error_code: Some("bad_credential".into()), last_pull_at: Some(1), item_count: 3, ..halted() };
    w.hub(Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: status.clone(), if_locality: None, if_reach: None })).unwrap();
    (w, status)
}

/// None of these reaches the manager any other way: it is as refused as it was.
#[test]
fn an_edit_that_mends_nothing_leaves_a_source_halted() {
    for change in [
        serde_json::json!({ "label": "Work" }),
        serde_json::json!({ "default_policy": "blanket" }),
        serde_json::json!({ "paused": true }),
        serde_json::json!({ "direction": "two_way" }),
        serde_json::json!({ "schedule": { "every": "manual" } }),
        // Sent again as it is, beside a rename.
        serde_json::json!({ "label": "Work", "locality": "hub", "scope": {}, "settings": {} }),
    ] {
        let (mut w, status) = refused();
        let before = source(&w);
        update(&mut w, change.clone());
        let now = source(&w);
        assert_ne!(now, before, "{change}: the edit is kept");
        // A schedule sets its next slot, and lifts no halt.
        assert_eq!(VaultSourceStatus { next_pull_at: status.next_pull_at, ..now.status }, status, "{change}");
    }
    // Paused and resumed, it is still to mend.
    let (mut w, status) = refused();
    update(&mut w, serde_json::json!({ "paused": true }));
    update(&mut w, serde_json::json!({ "paused": false }));
    assert_eq!(source(&w).status, status);
}

/// Nor does one hurry a source that is backing off.
#[test]
fn a_rename_leaves_a_failing_source_to_its_backoff() {
    let mut w = world();
    let status = VaultSourceStatus { consecutive_failures: 2, last_error_code: Some("provider_locked".into()), last_error_at: Some(1), next_pull_at: Some(9), ..Default::default() };
    w.hub(Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: status.clone(), if_locality: None, if_reach: None })).unwrap();
    update(&mut w, serde_json::json!({ "label": "Work" }));
    assert_eq!(source(&w).status, status);
}

/// Nor does its schedule: a source that is backing off is tried again as that
/// ends, a manual one never by itself. One that is well goes by its schedule.
#[test]
fn a_schedule_leaves_a_failing_source_to_its_backoff() {
    const HOUR: Millis = 3600 * 1000;
    let failing = |schedule: serde_json::Value, failures: u32| {
        let mut w = world();
        update(&mut w, serde_json::json!({ "schedule": schedule }));
        let at = w.now;
        let next = Some(at + retry_backoff_ms(failures));
        let status = VaultSourceStatus { consecutive_failures: failures, last_error_code: Some("provider_locked".into()), last_error_at: Some(at), last_pull_at: Some(at - 7 * HOUR), next_pull_at: next, ..Default::default() };
        w.hub(Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: status.clone(), if_locality: None, if_reach: None })).unwrap();
        (w, status)
    };
    let (six, daily, at_nine, manual) = (serde_json::json!({ "every": "6h" }), serde_json::json!({ "every": "daily" }), serde_json::json!({ "every": "daily", "hour_utc": 9 }), serde_json::json!({ "every": "manual" }));
    for failures in [1, 4] {
        for (from, to) in [(&six, &six), (&daily, &daily), (&daily, &six), (&six, &daily), (&six, &at_nine)] {
            let (mut w, status) = failing(from.clone(), failures);
            update(&mut w, serde_json::json!({ "label": "Work", "schedule": to }));
            assert_eq!(source(&w).status, status, "{failures}: {from} to {to}");
        }
        let (mut w, status) = failing(six.clone(), failures);
        update(&mut w, serde_json::json!({ "schedule": manual }));
        assert_eq!(source(&w).status, VaultSourceStatus { next_pull_at: None, ..status.clone() }, "{failures}: manual");
        update(&mut w, serde_json::json!({ "schedule": daily }));
        assert_eq!(source(&w).status, status, "{failures}: and back");
    }

    let mut w = world();
    let pulled = w.now;
    let well = VaultSourceStatus { last_pull_at: Some(pulled), next_pull_at: Some(9), ..Default::default() };
    w.hub(Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: well, if_locality: None, if_reach: None })).unwrap();
    update(&mut w, serde_json::json!({ "label": "Work", "schedule": six }));
    assert_eq!(source(&w).status.next_pull_at, Some(9), "sent again as it is");
    update(&mut w, serde_json::json!({ "schedule": daily }));
    assert_eq!(source(&w).status.next_pull_at, Some(pulled + 24 * HOUR));
}

/// What may mend it has it tried again, and why it failed is still told: only
/// a sync says it is over.
#[test]
fn an_edit_that_may_mend_a_source_lifts_its_halt_and_keeps_its_error() {
    for change in [
        serde_json::json!({ "has_credential": true }),
        serde_json::json!({ "scope": { "vaults": ["Work"] } }),
        serde_json::json!({ "settings": { "region": "eu" } }),
        serde_json::json!({ "mode": "jit_metadata" }),
        serde_json::json!({ "label": "Work", "scope": { "vaults": ["Work"] } }),
    ] {
        let (mut w, _) = refused();
        let lost = LostVault { id: "v1".into(), name: "Work".into(), items: 1, ..Default::default() };
        let was = VaultSourceStatus { last_error_code: Some("share_not_found".into()), last_error_source: Some(VaultErrorSource::Pull), lost_vaults: vec![lost], ..source(&w).status };
        w.hub(Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: was.clone(), if_locality: None, if_reach: None })).unwrap();
        update(&mut w, change.clone());
        let now = source(&w).status;
        assert_eq!((now.halted, now.consecutive_failures), (false, 0), "{change}");
        assert_eq!((now.last_error_source, &now.lost_vaults), (was.last_error_source, &was.lost_vaults), "{change}");
        assert!(now.next_pull_at.is_some(), "{change}: tried again");
        assert_eq!((now.last_error_code, now.last_error_at, now.last_pull_at), (was.last_error_code, was.last_error_at, was.last_pull_at), "{change}");
    }
}

/// What may mend a source is counted, whether it was halted or not, and a new
/// credential is so with nothing else to show for it. What mends nothing is not.
#[test]
fn a_change_that_may_mend_a_source_is_counted() {
    for (change, counted) in [
        (serde_json::json!({ "has_credential": true }), 1),
        (serde_json::json!({ "scope": { "vaults": ["Work"] } }), 1),
        (serde_json::json!({ "settings": { "region": "eu" } }), 1),
        (serde_json::json!({ "mode": "jit_metadata" }), 1),
        (serde_json::json!({ "label": "Work" }), 0),
        (serde_json::json!({ "default_policy": "blanket" }), 0),
        (serde_json::json!({ "paused": true }), 0),
        (serde_json::json!({ "direction": "two_way" }), 0),
        (serde_json::json!({ "schedule": { "every": "manual" } }), 0),
    ] {
        for mut w in [world(), refused().0] {
            update(&mut w, change.clone());
            assert_eq!(source(&w).reach, counted, "{change}");
        }
    }
    let mut w = world();
    assert!(serde_json::to_value(source(&w)).unwrap().get("reach").is_none(), "never changed, it is written as it was");
    update(&mut w, serde_json::json!({ "has_credential": true }));
    update(&mut w, serde_json::json!({ "has_credential": true }));
    assert_eq!(source(&w).reach, 2, "one credential after another");
}

#[test]
fn a_halt_judged_before_the_owner_changed_how_a_source_is_reached_is_dropped() {
    let mut w = world();
    let judged = |reach| Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: halted(), if_locality: None, if_reach: Some(reach) });
    update(&mut w, serde_json::json!({ "has_credential": true }));
    let before = source(&w);
    let applied = w.hub(judged(0)).unwrap();
    assert!(matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
    assert!(applied.events.is_empty(), "{:?}", applied.events);
    assert_eq!(source(&w), before, "nothing of it is kept");
    assert_eq!(w.hub(judged(1)).unwrap().output, Output::Done);
    assert_eq!(source(&w).status, halted());
}

/// Whose error it is is kept with the error, and never without one.
#[test]
fn whose_error_a_status_tells_goes_with_it() {
    let mut w = world();
    let mut says = |status: VaultSourceStatus| {
        let done = w.hub(Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status, if_locality: None, if_reach: None })).unwrap().output;
        (done, source(&w).status)
    };
    let told = VaultSourceStatus { last_error_source: Some(VaultErrorSource::Push), ..halted() };
    assert_eq!(says(told.clone()), (Output::Done, told));
    // One from before, which says it of none, is kept as it is.
    assert_eq!(says(halted()), (Output::Done, halted()));
    let well = VaultSourceStatus { last_pull_at: Some(2), ..Default::default() };
    let orphan = VaultSourceStatus { last_error_source: Some(VaultErrorSource::Pull), ..well.clone() };
    assert_eq!(says(orphan.clone()), (Output::Done, well.clone()));
    let (again, kept) = says(orphan);
    assert!(matches!(again, Output::Skipped { .. }) && kept == well, "it is that already");
}
