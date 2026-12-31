//! `node.diagnostics`: each paired node's health, read only, from what the
//! hub already holds. Nothing is asked of the node, so a thread anywhere (a
//! cloud sandbox's included) reads a node in trouble with no ask and no
//! change: how its link stands as the hub sees it, and the node's own last
//! look at its disk, logs and stores ([`pill_proto::node_diag`]), kept
//! while it is away.
//!
//! Beside them, `flags`: what in that look most likely needs a person,
//! each a short code and its numbers, so a reader triages without reading
//! every size.
//!
//! Who reads which: the machines the reader is told of at all (the member
//! every one, a thread those its work reaches: `reads::Sight::machine`),
//! and of those ([`shown`]) every workspace machine, and the Agent-Managed
//! servers the reader sees (the member and the hub every one, a thread
//! wholly of a project its project's, anyone else none); never a sandbox,
//! nor a node revoked.

use pill_proto::node_diag::NodeDiagnostics;
use pill_proto::Millis;
use serde_json::{json, Value};

use crate::agent_managed_nodes::Seer;
use crate::nodes::NodeReport;

/// A disk with less free than this, or than [`DISK_LOW_FRACTION`] of it.
pub const DISK_LOW_BYTES: u64 = 5 << 30;
pub const DISK_LOW_FRACTION: f64 = 0.05;
/// A log file at least this large.
pub const LOG_LARGE_BYTES: u64 = 256 << 20;
/// A store at least this large ...
pub const STORE_LARGE_BYTES: u64 = 2 << 30;
/// ... or whose free pages are at least this share of it, and at least
/// [`STORE_FREE_MIN_BYTES`]: a small store mostly free is no trouble.
pub const STORE_FREE_FRACTION: f64 = 0.25;
pub const STORE_FREE_MIN_BYTES: u64 = 64 << 20;
/// Pieces waiting for the hub's acknowledgement past this (its heartbeat's
/// `unacknowledged`).
pub const SPOOL_DEEP: u64 = 10_000;
/// A connected node's look older than this: it stopped looking.
pub const LOOK_STALE_MS: i64 = 20 * 60 * 1000;
/// A node that speaks of itself and is connected this long with no look
/// yet: wedged before its first (twice the node's five-minute round).
pub const NO_LOOK_GRACE_MS: i64 = 10 * 60 * 1000;
/// What a connected node too old to look at itself is told.
pub const OLDER_NODE: &str = "This machine runs a version of Pill without node diagnostics: update it there";

/// Whether a node is read by `node.diagnostics` for a reader who sees
/// Agent-Managed servers as `seer` says, from its record row (`row`; none:
/// never) and as the hub holds it now: a workspace machine, or an
/// Agent-Managed server the reader sees; never a sandbox, nor revoked.
/// Whether the reader's work reaches the machine is asked beside this.
pub(crate) fn shown(row: Option<&pill_proto::Node>, report: &NodeReport, seer: &Seer) -> bool {
    let Some(row) = row else { return false };
    !row.revoked && !report.revoked && row.sandbox.is_none() && report.now.sandbox.is_none() && row.agent_managed.as_ref().is_none_or(|managed| seer.sees(managed))
}

/// One node's health, as `node.diagnostics` answers it.
pub(crate) fn of(report: &NodeReport, now: Millis) -> Value {
    let n = &report.now;
    let age = |at: Option<Millis>| at.map(|at| now.saturating_sub(at).max(0));
    let beat = n.heartbeat.as_ref();
    let speaks = n.features.iter().any(|f| f == pill_proto::wire::NODE_DIAGNOSTICS_FEATURE);
    let look_age = age(n.diagnostics_read);
    let mut flags = n.diagnostics.as_ref().map(flags_of).unwrap_or_default();
    // From its heartbeat: fresher than any look, and kept while it is away.
    if let Some(pieces) = beat.map(|b| b.unacknowledged).filter(|&depth| depth > SPOOL_DEEP) {
        flags.push(json!({ "code": "spool_deep", "pieces": pieces }));
    }
    if n.connected && n.diagnostics.is_none() {
        if !speaks {
            flags.push(json!({ "code": "no_look", "detail": OLDER_NODE }));
        } else if let Some(up) = age(n.since).filter(|&up| up > NO_LOOK_GRACE_MS) {
            flags.push(json!({ "code": "no_look", "connected_ms": up, "detail": "connected without delivering a diagnostics look" }));
        }
    }
    if n.connected && speaks && look_age.is_some_and(|age| age > LOOK_STALE_MS) {
        flags.push(json!({ "code": "look_stale", "age_ms": look_age }));
    }
    if !n.connected {
        flags.push(json!({ "code": "away", "away_since": n.away_since.or(n.last_seen) }));
    }
    json!({
        "node": report.id,
        "name": report.name,
        "link": {
            "connected": n.connected,
            "since": n.since,
            "away_since": n.away_since,
            "last_seen": n.last_seen,
            "heartbeat_age_ms": if n.connected { age(n.heartbeat_read) } else { None },
            "beats_every_ms": beat.and_then(|b| b.every_ms),
            "running": beat.map(|b| b.running),
            "warm": beat.map(|b| b.warm),
            "unacknowledged": beat.map(|b| b.unacknowledged),
            "delay_ms_median": beat.and_then(|b| b.delay_ms_median),
            "delay_ms_max": beat.and_then(|b| b.delay_ms_max),
            "welcomes": n.welcomes,
            "unknown_frames": n.unknown_frames,
            "version": n.version,
            "binary_version": n.binary_version,
            "arch": n.arch,
        },
        "look": n.diagnostics,
        "look_age_ms": look_age,
        "flags": flags,
    })
}

/// What in one look most likely needs a person.
fn flags_of(look: &NodeDiagnostics) -> Vec<Value> {
    let mut flags = Vec::new();
    if let Some(disk) = look.disk.filter(|d| d.total_bytes > 0) {
        if disk.free_bytes < DISK_LOW_BYTES || (disk.free_bytes as f64) < disk.total_bytes as f64 * DISK_LOW_FRACTION {
            flags.push(json!({ "code": "disk_low", "free_bytes": disk.free_bytes, "total_bytes": disk.total_bytes }));
        }
    }
    for log in look.logs.iter().filter(|log| log.bytes >= LOG_LARGE_BYTES) {
        flags.push(json!({ "code": "log_large", "name": log.name, "bytes": log.bytes }));
    }
    for store in &look.stores {
        let free = match (store.page_size, store.freelist_pages) {
            (Some(size), Some(pages)) => u64::from(size) * u64::from(pages),
            _ => 0,
        };
        let pages = store.page_count.map_or(0, u64::from);
        let free_share = store.freelist_pages.filter(|_| pages > 0).map(|f| u64::from(f) as f64 / pages as f64);
        let mostly_free = free >= STORE_FREE_MIN_BYTES && free_share.is_some_and(|share| share >= STORE_FREE_FRACTION);
        if store.bytes + store.wal_bytes >= STORE_LARGE_BYTES || mostly_free {
            flags.push(json!({ "code": "store_large", "name": store.name, "bytes": store.bytes, "wal_bytes": store.wal_bytes, "free_bytes": free }));
        }
    }
    if let Some(sweep) = &look.retention {
        if sweep.over_cap_bytes > 0 {
            let harnesses: Vec<&str> = sweep.over_cap.iter().map(|over| over.harness.as_str()).collect();
            flags.push(json!({ "code": "over_cap", "bytes": sweep.over_cap_bytes, "harnesses": harnesses }));
        }
        if sweep.errors > 0 {
            flags.push(json!({ "code": "retention_errors", "errors": sweep.errors }));
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::NodeNow;
    use pill_proto::node_diag::{DiskRoom, FileSize, OverCapStore, RetentionSummary, StoreSize};
    use pill_proto::wire::Heartbeat;
    use pill_proto::{AgentManagedNode, ProjectId};

    const NOW: Millis = 1_800_000_000_000;

    fn report(now: NodeNow) -> NodeReport {
        NodeReport { id: "nod_01M90GF409V5KE71TTKBFF69GW".parse().unwrap(), name: "Studio".into(), revoked: false, paired_at: 1, now }
    }

    fn codes(answer: &Value) -> Vec<&str> {
        answer["flags"].as_array().unwrap().iter().map(|f| f["code"].as_str().unwrap()).collect()
    }

    fn speaks() -> Vec<String> {
        vec![pill_proto::wire::NODE_DIAGNOSTICS_FEATURE.to_string()]
    }

    /// The incident's shape: a 458 MB service log, a 7 GB documents store,
    /// 56.8 GB of sessions over cap and a nearly full disk, each flagged
    /// with its numbers, beside the link as the hub sees it.
    #[test]
    fn a_troubled_nodes_look_is_flagged_with_its_numbers() {
        let look = NodeDiagnostics {
            at: NOW - 5,
            uptime_ms: 3_600_000,
            disk: Some(DiskRoom { total_bytes: 500 << 30, free_bytes: 3 << 30 }),
            logs: vec![FileSize { name: "stdout+stderr".into(), bytes: 458_800_000, modified: None }, FileSize { name: "engine/logs/zeron-headless.log".into(), bytes: 10 << 20, modified: None }],
            logs_left_out: None,
            stores: vec![
                StoreSize { name: "docs".into(), bytes: 7 << 30, wal_bytes: 70 << 20, page_size: Some(4096), page_count: Some(1_835_008), freelist_pages: Some(0) },
                StoreSize { name: "node".into(), bytes: 40 << 20, wal_bytes: 0, page_size: Some(4096), page_count: Some(10_240), freelist_pages: Some(10) },
            ],
            retention: Some(RetentionSummary {
                at: NOW - 60_000,
                bytes_taken: 0,
                over_cap_bytes: 56_800_000_000,
                pages_reclaimed: 0,
                errors: 0,
                over_cap: vec![OverCapStore { harness: "claude".into(), total_bytes: 60 << 30, over_bytes: 56_800_000_000, resumable_bytes: 50 << 30, resumable_sessions: 41, placed_bytes: 6 << 30, recent_bytes: 4 << 30, left_bytes: 0 }],
            }),
        };
        let now = NodeNow {
            connected: true,
            since: Some(NOW - 100_000),
            last_seen: Some(NOW - 1_000),
            heartbeat: Some(Heartbeat { at: NOW - 1_000, running: 2, unacknowledged: 12, every_ms: Some(15_000), ..Default::default() }),
            heartbeat_read: Some(NOW - 1_000),
            features: speaks(),
            version: "0.1.1-redpill.28".into(),
            diagnostics: Some(look.clone()),
            diagnostics_read: Some(NOW - 30_000),
            ..Default::default()
        };
        let answer = of(&report(now), NOW);
        assert_eq!(codes(&answer), ["disk_low", "log_large", "store_large", "over_cap"]);
        assert_eq!(answer["flags"][1]["name"], "stdout+stderr");
        assert_eq!(answer["flags"][2]["name"], "docs");
        assert_eq!(answer["flags"][3]["bytes"], 56_800_000_000u64);
        assert_eq!(answer["flags"][3]["harnesses"], json!(["claude"]));
        assert_eq!(answer["link"]["heartbeat_age_ms"], 1_000);
        assert_eq!(answer["link"]["unacknowledged"], 12);
        assert_eq!(answer["look_age_ms"], 30_000);
        assert_eq!(serde_json::from_value::<NodeDiagnostics>(answer["look"].clone()).unwrap(), look);
    }

    /// A node away keeps its last look, said with how old it is; a
    /// connected one too old to speak of itself says so; a well one says
    /// nothing.
    #[test]
    fn an_away_node_keeps_its_last_look_and_an_older_one_says_why_it_has_none() {
        let well = NodeDiagnostics { at: 1, disk: Some(DiskRoom { total_bytes: 500 << 30, free_bytes: 200 << 30 }), ..Default::default() };
        let fine = of(&report(NodeNow { connected: true, features: speaks(), diagnostics: Some(well.clone()), diagnostics_read: Some(NOW - 1), ..Default::default() }), NOW);
        assert_eq!(codes(&fine), Vec::<&str>::new());

        let away = of(&report(NodeNow { connected: false, away_since: Some(NOW - 9_000), diagnostics: Some(well.clone()), diagnostics_read: Some(NOW - 10_000), heartbeat_read: Some(NOW - 9_500), ..Default::default() }), NOW);
        assert_eq!(codes(&away), ["away"]);
        assert_eq!(away["flags"][0]["away_since"], NOW - 9_000);
        assert_eq!(away["look_age_ms"], 10_000);
        assert_eq!(away["link"]["heartbeat_age_ms"], Value::Null, "no heartbeat age while away");
        assert!(away["look"].is_object(), "the last look is kept while it is away");

        let older = of(&report(NodeNow { connected: true, since: Some(NOW - NO_LOOK_GRACE_MS * 3), ..Default::default() }), NOW);
        assert_eq!(codes(&older), ["no_look"]);
        assert_eq!(older["flags"][0]["detail"], OLDER_NODE);

        let stale = of(&report(NodeNow { connected: true, features: speaks(), diagnostics: Some(well), diagnostics_read: Some(NOW - LOOK_STALE_MS - 1), ..Default::default() }), NOW);
        assert_eq!(codes(&stale), ["look_stale"]);
    }

    /// A node that speaks of itself and has been connected past
    /// [`NO_LOOK_GRACE_MS`] with no look is wedged: flagged with how long it
    /// has been connected. Within the grace it is still on its first look.
    #[test]
    fn a_speaking_node_with_no_look_past_its_grace_is_flagged_and_within_it_is_not() {
        let wedged = of(&report(NodeNow { connected: true, since: Some(NOW - NO_LOOK_GRACE_MS - 1), features: speaks(), ..Default::default() }), NOW);
        assert_eq!(codes(&wedged), ["no_look"]);
        assert_eq!(wedged["flags"][0]["connected_ms"], NO_LOOK_GRACE_MS + 1);
        assert_eq!(wedged["flags"][0]["detail"], "connected without delivering a diagnostics look");

        let young = of(&report(NodeNow { connected: true, since: Some(NOW - NO_LOOK_GRACE_MS + 1_000), features: speaks(), ..Default::default() }), NOW);
        assert_eq!(codes(&young), Vec::<&str>::new(), "within its grace");

        let away = of(&report(NodeNow { connected: false, since: Some(NOW - NO_LOOK_GRACE_MS * 2), features: speaks(), ..Default::default() }), NOW);
        assert_eq!(codes(&away), ["away"], "away: no word of a look it could not send");
    }

    /// A node put back to a version without node diagnostics says so at its
    /// hello: what an earlier version looked is no longer said as if it
    /// held (the hub clears it, `nodes::Inner` at the hello), so the read
    /// says it runs an older Pill, never a stale look.
    #[test]
    fn a_node_rolled_back_with_its_look_cleared_reads_as_an_older_node() {
        let cleared = of(&report(NodeNow { connected: true, since: Some(NOW - 1_000), features: Vec::new(), diagnostics: None, diagnostics_read: None, ..Default::default() }), NOW);
        assert_eq!(codes(&cleared), ["no_look"]);
        assert_eq!(cleared["flags"][0]["detail"], OLDER_NODE);
        assert_eq!(cleared["look"], Value::Null);
        assert_eq!(cleared["look_age_ms"], Value::Null);
    }

    /// The waiting pieces are read from the node's heartbeat, never from a
    /// look: a deep spool is flagged connected or away.
    #[test]
    fn a_store_mostly_free_pages_and_a_deep_spool_are_flagged() {
        let look = NodeDiagnostics {
            stores: vec![StoreSize { name: "node".into(), bytes: 400 << 20, wal_bytes: 0, page_size: Some(4096), page_count: Some(102_400), freelist_pages: Some(51_200) }],
            retention: Some(RetentionSummary { errors: 2, ..Default::default() }),
            ..Default::default()
        };
        let flags = flags_of(&look);
        let codes_of: Vec<&str> = flags.iter().map(|f| f["code"].as_str().unwrap()).collect();
        assert_eq!(codes_of, ["store_large", "retention_errors"]);
        assert_eq!(flags[0]["free_bytes"], 51_200u64 * 4096);

        let deep = Heartbeat { unacknowledged: SPOOL_DEEP + 1, ..Default::default() };
        let away = of(&report(NodeNow { connected: false, heartbeat: Some(deep), ..Default::default() }), NOW);
        assert_eq!(codes(&away), ["spool_deep", "away"]);
        assert_eq!(away["flags"][0]["pieces"], SPOOL_DEEP + 1);
        let shallow = of(&report(NodeNow { connected: true, features: speaks(), heartbeat: Some(Heartbeat { unacknowledged: SPOOL_DEEP, ..Default::default() }), ..Default::default() }), NOW);
        assert_eq!(codes(&shallow), Vec::<&str>::new());
    }

    /// A small store with half its pages free is no trouble: its free bytes
    /// are under [`STORE_FREE_MIN_BYTES`].
    #[test]
    fn a_small_store_mostly_free_is_not_flagged() {
        // 1 MiB: 256 pages of 4 KiB, 128 free.
        let look = NodeDiagnostics { stores: vec![StoreSize { name: "node".into(), bytes: 1 << 20, wal_bytes: 0, page_size: Some(4096), page_count: Some(256), freelist_pages: Some(128) }], ..Default::default() };
        assert!(flags_of(&look).is_empty(), "{:?}", flags_of(&look));
    }

    fn row(id: &str, managed: Option<&ProjectId>, sandbox: bool) -> pill_proto::Node {
        let mut node: pill_proto::Node = serde_json::from_value(json!({ "id": id, "name": "n", "public_key": "k", "rev": 1, "created_rev": 1 })).unwrap();
        node.agent_managed = managed.map(|project| AgentManagedNode {
            integration_id: "dev.pill.hetzner-cloud".into(),
            integration_name: "Hetzner Cloud".into(),
            profile_id: "ipf_01JD0000000000000000000001".parse().unwrap(),
            external_id: None,
            label: "web".into(),
            owner_project: Some(project.clone()),
            owner_thread: None,
            transport: Default::default(),
            persistent: false,
            host_display: None,
            created_at: 0,
        });
        if sandbox {
            node.sandbox = Some(pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000000").unwrap());
        }
        node
    }

    /// P2-1: who reads which. The member (and the hub) every workspace
    /// machine and every Agent-Managed server; a thread wholly of project A
    /// the workspace's machines and A's servers alone; a home thread (or
    /// one across projects, or a sealed one's) the machines alone. A
    /// sandbox's node, a revoked node or one with no row: no one.
    #[test]
    fn each_reader_reads_the_machines_and_only_the_servers_it_sees() {
        let a: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let b: ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
        let machine = row("nod_01JD0000000000000000000001", None, false);
        let of_a = row("nod_01JD0000000000000000000002", Some(&a), false);
        let of_b = row("nod_01JD0000000000000000000003", Some(&b), false);
        let sandbox = row("nod_01JD0000000000000000000004", None, true);
        let mut revoked = row("nod_01JD0000000000000000000005", None, false);
        revoked.revoked = true;
        let now = |sandbox: Option<&str>| report(NodeNow { connected: true, sandbox: sandbox.map(str::to_owned), ..Default::default() });
        let seers = [("member", Seer::All), ("project A thread", Seer::Project(a.clone())), ("home thread", Seer::Nothing)];
        let expect = [
            // machine, A's server, B's server, sandbox, revoked
            [true, true, true, false, false],
            [true, true, false, false, false],
            [true, false, false, false, false],
        ];
        for ((who, seer), want) in seers.iter().zip(expect) {
            let got = [&machine, &of_a, &of_b, &sandbox, &revoked].map(|r| shown(Some(r), &now(None), seer));
            assert_eq!(got, want, "{who}");
            assert!(!shown(None, &now(None), seer), "{who}: no row, never");
            assert!(!shown(Some(&machine), &now(Some("boat")), seer), "{who}: a machine row whose link says it is a sandbox, never");
            let mut gone = now(None);
            gone.revoked = true;
            assert!(!shown(Some(&machine), &gone, seer), "{who}: revoked among the hub's keys, never");
        }
    }
}
