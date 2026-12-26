//! A node's disk (GC-2): the member's retention settings on its row
//! (`node.retention_configure`), a fresh look and a cleanup now
//! (`node.storage_refresh`, `node.gc_run`), and what the node says its
//! folder holds (`hub.node_storage_reported`).
//!
//! Run with `cargo test -p pill-record --test invariants storage::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::storage::*;
use pill_proto::*;

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn configure(node: &NodeId) -> NodeRetentionConfigure {
    NodeRetentionConfigure {
        node: node.clone(),
        reset: false,
        clear: Vec::new(),
        enabled: None,
        harness_max_mb: None,
        open_worktree_keep_hours: None,
        open_empty_dir_keep_hours: None,
        open_session_keep_hours: None,
        archived_session_keep_hours: None,
        thread_dir_keep_hours: None,
    }
}

fn report(total: u64) -> NodeStorageReport {
    NodeStorageReport {
        measured_at: 10,
        automatic_enabled: true,
        total_bytes: total,
        reclaimable_bytes: 3,
        harnesses: vec![HarnessStorageUsage { harness: "codex".into(), bytes: 2, sessions: 1, cap_bytes: 4, over_cap_bytes: 0, ..Default::default() }],
        ..Default::default()
    }
}

/// A node starts with nothing set; the member sets one field at a time and
/// what is left out stays; `clear` and `reset` give fields back; a value out
/// of bounds is refused; the same again is skipped.
#[test]
fn a_nodes_retention_is_set_by_the_member_and_left_out_fields_stay() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    assert!(node(&w, &mac).retention.is_default() && node(&w, &mac).storage.is_none());

    let applied = w.ok(w.member(), Command::NodeRetentionConfigure(NodeRetentionConfigure { enabled: Some(false), harness_max_mb: Some(2048), ..configure(&mac) }));
    let set = events_of(&applied.events, EventKind::NodeRetentionConfigured);
    assert_eq!(set.len(), 1);
    assert_eq!(set[0].detail["retention"], serde_json::json!({ "enabled": false, "harness_max_mb": 2048 }));
    w.ok(w.member(), Command::NodeRetentionConfigure(NodeRetentionConfigure { open_worktree_keep_hours: Some(0), thread_dir_keep_hours: Some(48), ..configure(&mac) }));
    let row = node(&w, &mac).retention;
    assert_eq!(
        row,
        NodeRetentionSettings { enabled: Some(false), harness_max_mb: Some(2048), open_worktree_keep_hours: Some(0), thread_dir_keep_hours: Some(48), ..Default::default() }
    );
    // The same again: skipped.
    let again = w.ok(w.member(), Command::NodeRetentionConfigure(NodeRetentionConfigure { enabled: Some(false), ..configure(&mac) }));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    // Out of bounds, or a name it does not know: refused, nothing changed.
    for bad in [
        NodeRetentionConfigure { harness_max_mb: Some(64), ..configure(&mac) },
        NodeRetentionConfigure { open_session_keep_hours: Some(12), ..configure(&mac) },
        NodeRetentionConfigure { archived_session_keep_hours: Some(9000), ..configure(&mac) },
        NodeRetentionConfigure { clear: vec!["journal_keep_hours".into()], ..configure(&mac) },
    ] {
        let refused = w.refused(w.member(), Command::NodeRetentionConfigure(bad));
        assert!(!refused.to_string().is_empty());
    }
    assert_eq!(node(&w, &mac).retention, row);
    // One given back to the machine's own.
    w.ok(w.member(), Command::NodeRetentionConfigure(NodeRetentionConfigure { clear: vec!["enabled".into()], ..configure(&mac) }));
    assert_eq!(node(&w, &mac).retention.enabled, None);
    assert_eq!(node(&w, &mac).retention.harness_max_mb, Some(2048));
    // All of them, then one set anew in the same step.
    w.ok(w.member(), Command::NodeRetentionConfigure(NodeRetentionConfigure { reset: true, open_session_keep_hours: Some(72), ..configure(&mac) }));
    assert_eq!(node(&w, &mac).retention, NodeRetentionSettings { open_session_keep_hours: Some(72), ..Default::default() });
    // Written as it is set: a row with nothing set leaves it out.
    w.ok(w.member(), Command::NodeRetentionConfigure(NodeRetentionConfigure { reset: true, ..configure(&mac) }));
    let json = serde_json::to_value(node(&w, &mac)).unwrap();
    assert!(json.get("retention").is_none() && json.get("storage").is_none(), "{json}");
}

/// An agent's change of a machine's disk cleanup, or a cleanup now, is
/// asked of the member; a revoked machine is refused.
#[test]
fn an_agents_disk_cleanup_is_asked_of_the_member() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let t = w.thread(None, "An agent");
    let by_agent = w.ok(World::agent(&t), Command::NodeRetentionConfigure(NodeRetentionConfigure { enabled: Some(false), ..configure(&mac) }));
    assert!(matches!(by_agent.output, Output::Raised { .. }), "{:?}", by_agent.output);
    assert!(node(&w, &mac).retention.is_default(), "asked, not applied");
    let cleanup = w.ok(World::agent(&t), Command::NodeGcRun(NodeGcRun { node: mac.clone(), dry_run: false }));
    assert!(matches!(cleanup.output, Output::Raised { .. }), "{:?}", cleanup.output);

    assert!(matches!(w.ok(w.member(), Command::NodeStorageRefresh(OnNode { node: mac.clone() })).output, Output::Done));
    assert!(matches!(w.ok(w.member(), Command::NodeGcRun(NodeGcRun { node: mac.clone(), dry_run: true })).output, Output::Done));
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    for command in [
        Command::NodeStorageRefresh(OnNode { node: mac.clone() }),
        Command::NodeGcRun(NodeGcRun { node: mac.clone(), dry_run: true }),
        Command::NodeRetentionConfigure(NodeRetentionConfigure { enabled: Some(true), ..configure(&mac) }),
    ] {
        let refused = w.refused(w.member(), command);
        assert!(refused.to_string().contains("revoked"), "{refused}");
    }
}

/// What a node says of its folder is kept on its row, once, held to what a
/// row keeps; only the hub says it; a revoked node's is passed over.
#[test]
fn what_a_node_says_of_its_folder_is_kept() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let by_member = w.send(w.member(), Command::HubNodeStorageReported(NodeStorageReported { node: mac.clone(), report: report(100) })).unwrap_err();
    assert!(!by_member.to_string().is_empty());
    assert!(node(&w, &mac).storage.is_none());

    let said = NodeStorageReport { last_error: Some(format!("  {}  ", "x".repeat(900))), ..report(100) };
    let applied = w.hub(Command::HubNodeStorageReported(NodeStorageReported { node: mac.clone(), report: said.clone() })).unwrap();
    let reported = events_of(&applied.events, EventKind::NodeStorageReported);
    assert_eq!(reported.len(), 1);
    assert_eq!((reported[0].detail["total_bytes"].as_u64(), reported[0].detail["automatic_enabled"].as_bool()), (Some(100), Some(true)));
    let kept = node(&w, &mac).storage.expect("kept");
    assert_eq!(kept.total_bytes, 100);
    assert_eq!(kept.harnesses.len(), 1);
    assert_eq!(kept.last_error.as_deref().map(str::len), Some(REPORT_ERROR_MOST), "a long text is cut");
    // The same again: skipped, nothing written.
    let again = w.hub(Command::HubNodeStorageReported(NodeStorageReported { node: mac.clone(), report: said })).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert!(events_of(&again.events, EventKind::NodeStorageReported).is_empty());
    // Otherwise: kept.
    w.hub(Command::HubNodeStorageReported(NodeStorageReported { node: mac.clone(), report: report(50) })).unwrap();
    assert_eq!(node(&w, &mac).storage.unwrap().total_bytes, 50);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    let revoked = w.hub(Command::HubNodeStorageReported(NodeStorageReported { node: mac.clone(), report: report(1) })).unwrap();
    assert!(matches!(revoked.output, Output::Skipped { .. }), "{:?}", revoked.output);
}

/// A row from before reads with nothing set and no report.
#[test]
fn a_node_row_from_before_storage_reads_as_the_defaults() {
    let old = serde_json::json!({
        "id": "nod_01JD0000000000000000000001",
        "name": "studio", "public_key": "sha256:00", "rev": 3, "created_rev": 1,
    });
    let row: Node = serde_json::from_value(old).unwrap();
    assert!(row.retention.is_default() && row.storage.is_none());
}
