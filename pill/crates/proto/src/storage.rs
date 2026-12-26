//! A node's disk: what its folder holds and how its retention sweep is set.
//!
//! The member sets [`NodeRetentionSettings`] on a node's row
//! (`node.retention_configure`); the hub sends them with the node's
//! [`crate::wire::Settings`] (`retention`), and the node takes them over its
//! environment's at once, no restart. The node says what its folder holds
//! ([`NodeStorageReport`]) as it connects, after each sweep on its schedule,
//! when the member asks it to look again (`node.storage_refresh`), and after
//! a cleanup the member asks for (`node.gc_run`).
//!
//! Wire compatibility: a hub sends neither order, and a node sends no
//! report, unless the other says [`NODE_STORAGE_GC_FEATURE`]. Every field
//! reads as its default when left out, so a report or a row from before
//! (or after) reads whole.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The wire feature both ends say to speak a node's storage and its
/// retention settings.
pub const NODE_STORAGE_GC_FEATURE: &str = "node_storage_gc";

/// The least and most a harness's session store may be capped at, in MiB
/// (`0`: no cap).
pub const HARNESS_MAX_MB_MIN: u64 = 128;
pub const HARNESS_MAX_MB_MAX: u64 = 1_048_576;
/// The least and most an open thread's keep may be, in hours (`0`: off).
pub const OPEN_KEEP_HOURS_MIN: u64 = 24;
/// The least an archived thread's keep may be, in hours (`0`: off).
pub const ARCHIVED_KEEP_HOURS_MIN: u64 = 1;
/// The most any keep may be, in hours: a year.
pub const KEEP_HOURS_MAX: u64 = 8760;

/// The most harnesses a report keeps, and the longest error it keeps.
pub const REPORT_HARNESSES_MOST: usize = 32;
pub const REPORT_ERROR_MOST: usize = 500;

/// How a node's retention sweep is set by its member, over what its
/// environment (or the node's default) says: each left out keeps that.
/// Hours and MiB, as the node's `PILL_NODE_*` variables are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct NodeRetentionSettings {
    /// The sweep on its schedule. Left out: the node's own (on unless its
    /// environment turned it off). Off, a cleanup the member asks for still
    /// runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The most one harness's sessions may hold, in MiB, before its oldest
    /// no thread would resume go. `0`: no cap, age alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness_max_mb: Option<u64>,
    /// An open, idle thread's worktree goes after this many hours (`0`:
    /// never), its work kept on its branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_worktree_keep_hours: Option<u64>,
    /// An open, idle thread's folder holding only what the node makes again
    /// goes after this many hours (`0`: never).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_empty_dir_keep_hours: Option<u64>,
    /// An open, idle thread's harness sessions are no longer kept for it
    /// after this many hours (`0`: always kept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_session_keep_hours: Option<u64>,
    /// An archived thread's harness sessions are no longer kept for it after
    /// this many hours (`0`: always kept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_session_keep_hours: Option<u64>,
    /// An archived thread's own folder goes after this many hours (`0`:
    /// never).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_dir_keep_hours: Option<u64>,
}

/// The names of [`NodeRetentionSettings`]' fields, as `clear` takes them.
pub const RETENTION_FIELDS: [&str; 7] = ["enabled", "harness_max_mb", "open_worktree_keep_hours", "open_empty_dir_keep_hours", "open_session_keep_hours", "archived_session_keep_hours", "thread_dir_keep_hours"];

impl NodeRetentionSettings {
    /// Nothing set: the node goes by its environment alone.
    pub fn is_default(&self) -> bool {
        *self == NodeRetentionSettings::default()
    }

    /// Whether a node can take these, and if not, why.
    pub fn validate(&self) -> Result<(), String> {
        if self.harness_max_mb.is_some_and(|mb| mb != 0 && !(HARNESS_MAX_MB_MIN..=HARNESS_MAX_MB_MAX).contains(&mb)) {
            return Err(format!("`harness_max_mb` is 0 (no cap) or {HARNESS_MAX_MB_MIN} to {HARNESS_MAX_MB_MAX} MiB"));
        }
        let open = [("open_worktree_keep_hours", self.open_worktree_keep_hours), ("open_empty_dir_keep_hours", self.open_empty_dir_keep_hours), ("open_session_keep_hours", self.open_session_keep_hours)];
        for (name, hours) in open {
            if hours.is_some_and(|hours| hours != 0 && !(OPEN_KEEP_HOURS_MIN..=KEEP_HOURS_MAX).contains(&hours)) {
                return Err(format!("`{name}` is 0 (off) or {OPEN_KEEP_HOURS_MIN} to {KEEP_HOURS_MAX} hours"));
            }
        }
        let archived = [("archived_session_keep_hours", self.archived_session_keep_hours), ("thread_dir_keep_hours", self.thread_dir_keep_hours)];
        for (name, hours) in archived {
            if hours.is_some_and(|hours| hours != 0 && !(ARCHIVED_KEEP_HOURS_MIN..=KEEP_HOURS_MAX).contains(&hours)) {
                return Err(format!("`{name}` is 0 (off) or {ARCHIVED_KEEP_HOURS_MIN} to {KEEP_HOURS_MAX} hours"));
            }
        }
        Ok(())
    }

    /// This with one field (by its name in [`RETENTION_FIELDS`]) left to
    /// the node's own again.
    pub fn clear(&mut self, field: &str) -> Result<(), String> {
        match field.trim() {
            "enabled" => self.enabled = None,
            "harness_max_mb" => self.harness_max_mb = None,
            "open_worktree_keep_hours" => self.open_worktree_keep_hours = None,
            "open_empty_dir_keep_hours" => self.open_empty_dir_keep_hours = None,
            "open_session_keep_hours" => self.open_session_keep_hours = None,
            "archived_session_keep_hours" => self.archived_session_keep_hours = None,
            "thread_dir_keep_hours" => self.thread_dir_keep_hours = None,
            other => return Err(format!("`{other}` is no retention setting: {}", RETENTION_FIELDS.join(", "))),
        }
        Ok(())
    }
}

/// One harness's session store on a node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct HarnessStorageUsage {
    /// `antigravity`, `claude-code`, `codex`, `codex-security`, `pi`.
    pub harness: String,
    pub bytes: u64,
    pub sessions: u64,
    /// Its cap; `0`: none.
    pub cap_bytes: u64,
    /// What it holds past its cap.
    pub over_cap_bytes: u64,
    /// Of `bytes`, the sessions a thread here would go on from (an open
    /// one, or one archived within its keep) and those placed for one: no
    /// sweep takes them, whatever the cap, so they are what holds a store
    /// past it. None: the node did not say (one from before this).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_bytes: Option<u64>,
    /// Of `bytes`, what a sweep now would take. The rest, neither this nor
    /// `pinned_bytes`, was written lately, or is within its keep and the
    /// cap. None: the node did not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reclaimable_bytes: Option<u64>,
}

/// What a sweep took (or, in a dry run, would take).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LastSweepSummary {
    /// When it ended, in ms.
    pub at: i64,
    pub dry_run: bool,
    /// Its files, folders, sessions and worktrees, and the engine's docs.
    pub bytes_freed: u64,
    pub journals: u64,
    pub sessions: u64,
    pub thread_dirs: u64,
    pub worktrees: u64,
    pub packs: u64,
    pub docs_pruned: u64,
    /// What it could not take (tried again next sweep).
    pub errors: u64,
}

/// What a node's folder holds, as it last measured it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct NodeStorageReport {
    /// When it was measured, in ms.
    pub measured_at: i64,
    /// Whether the sweep runs on its schedule now, its member's setting and
    /// its environment's taken together.
    pub automatic_enabled: bool,
    pub total_bytes: u64,
    /// What a sweep now would free.
    pub reclaimable_bytes: u64,
    /// The disk the folder is on: free for the node's user, and in all;
    /// `0` where the node cannot tell.
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    /// The threads' own folders, their worktrees aside.
    pub threads_bytes: u64,
    pub thread_dirs: u64,
    /// The threads' worktrees.
    pub worktrees_bytes: u64,
    pub worktrees: u64,
    /// The engine: its journals, docs, adapters and harnesses.
    pub engine_bytes: u64,
    /// The node's own database.
    pub database_bytes: u64,
    /// Everything else.
    pub other_bytes: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<HarnessStorageUsage>,
    /// Its last sweep, on its schedule or asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sweep: Option<LastSweepSummary>,
    /// Why its last sweep or measure did not finish, if it did not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// What each setting its member leaves out comes to on this node: its
    /// environment's, or the built-in one, never the member's own. Every
    /// field is said by a node that knows this; one left out was not said
    /// (a node from before it), and a reader takes the built-in value.
    #[serde(skip_serializing_if = "NodeRetentionSettings::is_default")]
    pub defaults: NodeRetentionSettings,
}

impl NodeStorageReport {
    /// This, held to what a row keeps: at most
    /// [`REPORT_HARNESSES_MOST`] harnesses, an error of at most
    /// [`REPORT_ERROR_MOST`] characters, blank text dropped.
    pub fn kept(&self) -> NodeStorageReport {
        let mut kept = self.clone();
        kept.harnesses.truncate(REPORT_HARNESSES_MOST);
        for harness in &mut kept.harnesses {
            harness.harness = harness.harness.trim().chars().take(64).collect();
        }
        kept.last_error = self.last_error.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(|text| text.chars().take(REPORT_ERROR_MOST).collect());
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_check_their_bounds() {
        assert!(NodeRetentionSettings::default().validate().is_ok());
        assert!(NodeRetentionSettings::default().is_default());
        let ok = NodeRetentionSettings {
            enabled: Some(false),
            harness_max_mb: Some(0),
            open_worktree_keep_hours: Some(0),
            open_empty_dir_keep_hours: Some(24),
            open_session_keep_hours: Some(8760),
            archived_session_keep_hours: Some(1),
            thread_dir_keep_hours: Some(0),
        };
        assert!(ok.validate().is_ok());
        assert!(!ok.is_default());
        for bad in [
            NodeRetentionSettings { harness_max_mb: Some(127), ..Default::default() },
            NodeRetentionSettings { harness_max_mb: Some(HARNESS_MAX_MB_MAX + 1), ..Default::default() },
            NodeRetentionSettings { open_worktree_keep_hours: Some(23), ..Default::default() },
            NodeRetentionSettings { open_session_keep_hours: Some(8761), ..Default::default() },
            NodeRetentionSettings { thread_dir_keep_hours: Some(8761), ..Default::default() },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn each_field_clears_by_its_name() {
        let mut all = NodeRetentionSettings {
            enabled: Some(true),
            harness_max_mb: Some(512),
            open_worktree_keep_hours: Some(48),
            open_empty_dir_keep_hours: Some(48),
            open_session_keep_hours: Some(48),
            archived_session_keep_hours: Some(48),
            thread_dir_keep_hours: Some(48),
        };
        for field in RETENTION_FIELDS {
            all.clear(field).unwrap();
        }
        assert!(all.is_default());
        assert!(all.clear("journal_keep_hours").is_err());
    }

    #[test]
    fn reports_and_settings_read_whole_when_left_out() {
        let report: NodeStorageReport = serde_json::from_value(serde_json::json!({ "total_bytes": 5 })).unwrap();
        assert_eq!(report.total_bytes, 5);
        assert!(report.harnesses.is_empty() && report.last_sweep.is_none());
        let settings: NodeRetentionSettings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(settings.is_default());
        assert_eq!(serde_json::to_value(&settings).unwrap(), serde_json::json!({}));
    }

    #[test]
    fn what_an_older_node_never_said_is_left_unsaid() {
        let report: NodeStorageReport = serde_json::from_value(serde_json::json!({ "harnesses": [{ "harness": "codex", "bytes": 9 }] })).unwrap();
        assert!(report.defaults.is_default());
        assert_eq!((report.harnesses[0].pinned_bytes, report.harnesses[0].reclaimable_bytes), (None, None));
        let said = serde_json::to_value(&report).unwrap();
        assert!(said.get("defaults").is_none() && said["harnesses"][0].get("pinned_bytes").is_none() && said["harnesses"][0].get("reclaimable_bytes").is_none());
        // Nothing pinned is said, and is not the same as not said.
        let told = HarnessStorageUsage { pinned_bytes: Some(0), reclaimable_bytes: Some(9), ..Default::default() };
        let back: HarnessStorageUsage = serde_json::from_value(serde_json::to_value(&told).unwrap()).unwrap();
        assert_eq!(back, told);
    }

    #[test]
    fn a_report_is_held_to_what_a_row_keeps() {
        let report = NodeStorageReport {
            harnesses: (0..40).map(|i| HarnessStorageUsage { harness: format!(" h{i} "), ..Default::default() }).collect(),
            last_error: Some("x".repeat(900)),
            ..Default::default()
        };
        let kept = report.kept();
        assert_eq!(kept.harnesses.len(), REPORT_HARNESSES_MOST);
        assert_eq!(kept.harnesses[0].harness, "h0");
        assert_eq!(kept.last_error.as_deref().map(str::len), Some(REPORT_ERROR_MOST));
        assert!(NodeStorageReport { last_error: Some("  ".into()), ..Default::default() }.kept().last_error.is_none());
    }
}
