//! A vault source's status judged on where the source synced (`if_locality`):
//! kept while it still syncs there, dropped once the owner has moved it.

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
    Command::HubVaultSourceStatus(VaultSourceStatusSet { id: "vs_keeper".into(), status: halted(), if_locality })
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

/// One written before `if_locality` was there reads and applies as it did,
/// and one that names none is written as it was.
#[test]
fn a_status_that_names_no_locality_is_kept_as_before() {
    let mut w = world();
    let old = serde_json::json!({ "id": "vs_keeper", "status": halted() });
    let read: VaultSourceStatusSet = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(read.if_locality, None);
    assert_eq!(serde_json::to_value(&read).unwrap(), old);
    assert!(old["status"].get("unread").is_none() && !read.status.unread, "nor one with nothing unread");
    assert_eq!(w.hub(Command::HubVaultSourceStatus(read)).unwrap().output, Output::Done);
    assert_eq!(source(&w).status, halted());
}
