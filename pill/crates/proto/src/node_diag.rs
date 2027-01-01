//! A node's own look at its disk, its logs and its stores, sent to a hub
//! that takes it ([`crate::wire::NODE_DIAGNOSTICS_FEATURE`]) and read back
//! by `node.diagnostics`: sizes, counts and times alone.
//!
//! What it never holds: a file's contents (a store is read through
//! read-only SQLite pragmas alone, `page_size`, `page_count` and
//! `freelist_count`: never a row read or written), a secret, an absolute
//! path (each file is named from the node's folder, so no account name
//! rides along), or anything a thread wrote. Nothing in it is asked of the node or changes it: the
//! node looks on its own, every few minutes and as a retention sweep ends
//! or its settings change, and a hub keeps the
//! last look while the node is away, so a node in trouble can still be
//! read from anywhere the hub answers.

use serde::{Deserialize, Serialize};

use crate::ids::Millis;

/// The most log files one look names: the largest, the rest dropped.
pub const MOST_LOGS: usize = 16;

/// The most characters of a log's or store's name as sent.
pub const MOST_NAME_CHARS: usize = 96;

/// One look.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeDiagnostics {
    /// When the node looked, by its own clock.
    pub at: Millis,
    /// How long this run of the node has been going.
    #[serde(default)]
    pub uptime_ms: u64,
    /// The disk the node's folder is on. None where it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskRoom>,
    /// The node's own log files, largest first, at most [`MOST_LOGS`]: its
    /// standard output and error where they are files (a service manager's
    /// log, which the node moves to `.old` past 64 MiB), its engine's logs
    /// and the logs in its folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<FileSize>,
    /// Log files left out past [`MOST_LOGS`], and their bytes together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logs_left_out: Option<LeftOut>,
    /// The node's stores (its own file of pieces, its engine's documents).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stores: Vec<StoreSize>,
    /// How the last retention sweep ended, on its schedule or asked for by
    /// the member (never a dry run). None before the first, or while the
    /// sweep is off on its schedule. (What waits for the hub's acknowledgement is in the
    /// node's heartbeat, `unacknowledged`, never here.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<RetentionSummary>,
}

impl NodeDiagnostics {
    /// Held to its bounds, as a hub keeps it whatever a node sent: at most
    /// [`MOST_LOGS`] logs, stores and stores past their caps, each name at
    /// most [`MOST_NAME_CHARS`].
    pub fn bounded(mut self) -> Self {
        self.logs.truncate(MOST_LOGS);
        self.stores.truncate(MOST_LOGS);
        if let Some(sweep) = self.retention.as_mut() {
            sweep.over_cap.truncate(MOST_LOGS);
        }
        let over_names = self.retention.iter_mut().flat_map(|sweep| sweep.over_cap.iter_mut().map(|o| &mut o.harness));
        for name in self.logs.iter_mut().map(|f| &mut f.name).chain(self.stores.iter_mut().map(|s| &mut s.name)).chain(over_names) {
            if name.chars().count() > MOST_NAME_CHARS {
                *name = bounded_name(name);
            }
        }
        self
    }
}

/// The room on one disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskRoom {
    pub total_bytes: u64,
    /// What an unprivileged process may still write.
    pub free_bytes: u64,
}

/// One file and its size.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSize {
    /// From the node's folder (`engine/logs/zeron-headless.log`), or
    /// `stdout`, `stderr`, `stdout+stderr` for the node's own output.
    pub name: String,
    pub bytes: u64,
    /// When it last changed, by the node's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<Millis>,
}

/// What a bounded list left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub files: u64,
    pub bytes: u64,
}

/// One SQLite store, from its files' sizes and read-only pragmas alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreSize {
    /// `node` or `docs`.
    pub name: String,
    pub bytes: u64,
    /// Its write-ahead log, where it has one.
    #[serde(default)]
    pub wal_bytes: u64,
    /// From `PRAGMA page_size` and `PRAGMA page_count` on a read-only
    /// connection. None where SQLite did not answer at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_count: Option<u32>,
    /// Pages free inside the file (`PRAGMA freelist_count`), which an
    /// incremental vacuum gives back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freelist_pages: Option<u32>,
}

/// How one retention sweep ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionSummary {
    /// When it ended, by the node's clock.
    pub at: Millis,
    /// What it took: its files, folders, sessions and worktrees, and the
    /// engine's docs, as [`crate::storage::LastSweepSummary::bytes_freed`]
    /// counts them.
    pub bytes_taken: u64,
    /// How far harnesses' stores stay past their caps with everything
    /// they could lose taken.
    pub over_cap_bytes: u64,
    /// The node's file's freed pages given back to the disk.
    #[serde(default)]
    pub pages_reclaimed: u64,
    /// Steps that failed.
    #[serde(default)]
    pub errors: u64,
    /// Each harness's store left past its cap, and what holds it there, at
    /// most [`MOST_LOGS`]: `over_cap_bytes`, said store by store.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub over_cap: Vec<OverCapStore>,
}

/// One harness's store left past its cap after a sweep, and what of it the
/// sweep may not take.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverCapStore {
    /// The harness (`claude-code`, `codex`).
    pub harness: String,
    /// What the store holds.
    pub total_bytes: u64,
    /// How far past its cap.
    pub over_bytes: u64,
    /// Sessions a thread on the node would resume, held there.
    #[serde(default)]
    pub resumable_bytes: u64,
    #[serde(default)]
    pub resumable_sessions: u64,
    /// Sessions placed for a thread to go on from, held there. Zero from a
    /// node that does not say it.
    #[serde(default)]
    pub placed_bytes: u64,
    /// Sessions written too lately to go. Zero from a node that does not
    /// say it.
    #[serde(default)]
    pub recent_bytes: u64,
    /// Sessions that could go and did not (a removal failed, or usage
    /// could not be read first): tried again next sweep.
    #[serde(default)]
    pub left_bytes: u64,
}

/// A name held to [`MOST_NAME_CHARS`], on a character's edge.
pub fn bounded_name(name: &str) -> String {
    name.chars().take(MOST_NAME_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_hub_or_node_reads_a_look_with_fields_it_lacks() {
        let look: NodeDiagnostics = serde_json::from_str(r#"{"at":5}"#).unwrap();
        assert_eq!(look, NodeDiagnostics { at: 5, ..Default::default() });
        let full = NodeDiagnostics {
            at: 9,
            uptime_ms: 60_000,
            disk: Some(DiskRoom { total_bytes: 100, free_bytes: 7 }),
            logs: vec![FileSize { name: "stdout+stderr".into(), bytes: 458_800_000, modified: Some(8) }],
            logs_left_out: Some(LeftOut { files: 2, bytes: 10 }),
            stores: vec![StoreSize { name: "docs".into(), bytes: 7 << 30, wal_bytes: 70 << 20, page_size: Some(4096), page_count: Some(1_835_008), freelist_pages: Some(0) }],
            retention: Some(RetentionSummary {
                at: 9,
                bytes_taken: 0,
                over_cap_bytes: 56_800_000_000,
                pages_reclaimed: 0,
                errors: 0,
                over_cap: vec![OverCapStore { harness: "claude".into(), total_bytes: 60 << 30, over_bytes: 56_800_000_000, resumable_bytes: 50 << 30, resumable_sessions: 41, placed_bytes: 6 << 30, recent_bytes: 4 << 30, left_bytes: 0 }],
            }),
        };
        let back: NodeDiagnostics = serde_json::from_str(&serde_json::to_string(&full).unwrap()).unwrap();
        assert_eq!(back, full);
        // A store as a node said it before what is placed and recent was.
        let store: OverCapStore = serde_json::from_str(r#"{"harness":"claude","total_bytes":9,"over_bytes":4,"resumable_bytes":7,"resumable_sessions":1,"left_bytes":2}"#).unwrap();
        assert_eq!(store, OverCapStore { harness: "claude".into(), total_bytes: 9, over_bytes: 4, resumable_bytes: 7, resumable_sessions: 1, placed_bytes: 0, recent_bytes: 0, left_bytes: 2 });
    }

    #[test]
    fn a_look_is_held_to_its_bounds_whatever_was_sent() {
        let many = |n: usize| (0..n).map(|i| FileSize { name: format!("{i}-{}", "x".repeat(200)), bytes: i as u64, modified: None }).collect::<Vec<_>>();
        let over = (0..MOST_LOGS + 3).map(|i| OverCapStore { harness: format!("{i}-{}", "h".repeat(300)), ..Default::default() }).collect();
        let look = NodeDiagnostics {
            logs: many(MOST_LOGS + 5),
            stores: vec![StoreSize { name: "y".repeat(500), ..Default::default() }],
            retention: Some(RetentionSummary { over_cap: over, ..Default::default() }),
            ..Default::default()
        }
        .bounded();
        assert_eq!(look.logs.len(), MOST_LOGS);
        assert!(look.logs.iter().all(|f| f.name.chars().count() == MOST_NAME_CHARS));
        assert_eq!(look.stores[0].name.chars().count(), MOST_NAME_CHARS);
        let over = &look.retention.as_ref().unwrap().over_cap;
        assert_eq!(over.len(), MOST_LOGS);
        assert!(over.iter().all(|o| o.harness.chars().count() == MOST_NAME_CHARS));
    }

    #[test]
    fn a_name_is_held_to_its_bound_on_a_characters_edge() {
        let long = "é".repeat(MOST_NAME_CHARS + 10);
        assert_eq!(bounded_name(&long).chars().count(), MOST_NAME_CHARS);
        assert_eq!(bounded_name("node"), "node");
    }
}
