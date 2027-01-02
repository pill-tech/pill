//! Live machine telemetry (`node.telemetry`): what a machine's own OS says
//! of its CPU, memory, GPU, startup disk, network and battery, and which
//! apps hold its memory and spend its power, read by `pill-node` on that
//! machine alone and relayed to the hub only when asked
//! ([`crate::wire::HubFrame::ReadMachineTelemetry`], answered by
//! [`crate::wire::NodeFrame::MachineTelemetry`] under its id).
//!
//! Nothing here leaves the owner's own node↔hub link: no analytics, no
//! outbound call. A process is said by its app's display name alone (a
//! helper folded into the app it serves), never by its command line or its
//! environment.
//!
//! Every part a machine cannot say is left out (`None`, or an empty list):
//! a desktop has no battery, a server often no GPU. A screen omits the
//! part's card rather than drawing it empty.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::NodeId;

/// The most points a history keeps: a minute at [`TELEMETRY_INTERVAL_MS`].
pub const TELEMETRY_HISTORY: usize = 30;

/// How often a node samples while someone looks (ms).
pub const TELEMETRY_INTERVAL_MS: u32 = 2_000;

/// How long a node keeps sampling after the last read (ms): then it stops,
/// spending nothing until it is asked again.
pub const TELEMETRY_IDLE_MS: u64 = 30_000;

/// The most apps each per-app list holds.
pub const TELEMETRY_APPS: usize = 8;

/// The share past which a metric reads as high load (percent).
pub const TELEMETRY_HIGH_PCT: f32 = 80.0;

/// The longest app name said (characters); longer is cut.
pub const APP_NAME_CHARS_MOST: usize = 48;

/// The most parts [`MemoryTelemetry::breakdown`] holds.
pub const TELEMETRY_SEGMENTS: usize = 8;

/// The longest one-word fact said (characters): the OS, a memory part's
/// label, the memory pressure, the power source.
pub const TELEMETRY_WORD_CHARS_MOST: usize = 32;

/// The longest volume name or mount point said (characters).
pub const TELEMETRY_PATH_CHARS_MOST: usize = 256;

/// The longest reason a machine gives for no sample (characters).
pub const TELEMETRY_ERROR_CHARS_MOST: usize = 300;

/// `node.telemetry`'s arguments: the machine, by id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeTelemetryArgs {
    pub node: NodeId,
}

/// One machine's telemetry, as sampled now, with a minute of history.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MachineTelemetry {
    /// When this was sampled (Unix ms).
    #[serde(default)]
    pub sampled_at_ms: u64,
    /// The time between two points of a history (ms).
    #[serde(default)]
    pub interval_ms: u32,
    /// `macos`, `linux` or `windows`.
    #[serde(default)]
    pub os: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<CpuTelemetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryTelemetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuTelemetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskTelemetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<NetworkTelemetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<BatteryTelemetry>,
    /// The apps holding the most memory, most first, at most
    /// [`TELEMETRY_APPS`].
    #[serde(default)]
    pub memory_by_app: Vec<AppUsageRow>,
    /// The apps spending the most CPU, most first, at most
    /// [`TELEMETRY_APPS`].
    #[serde(default)]
    pub power_by_app: Vec<AppPowerRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CpuTelemetry {
    /// Busy share of every core together (0-100).
    pub usage_pct: f32,
    /// Of it, user and system time, where the OS says them apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_pct: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_pct: Option<f32>,
    /// Logical cores.
    pub cores: u32,
    /// The 1-minute load average, where the OS has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_1m: Option<f32>,
    /// `usage_pct` a point every `interval_ms`, oldest first.
    #[serde(default)]
    pub history_pct: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryTelemetry {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub used_pct: f32,
    /// `normal`, `warning` or `critical`, where the OS says it (macOS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure: Option<String>,
    /// What the memory is held as: Active, Wired, Compressed and Free on
    /// macOS; Used, Cache, Buffers and Free on Linux. Together they come to
    /// about `total_bytes`. At most [`TELEMETRY_SEGMENTS`].
    #[serde(default)]
    pub breakdown: Vec<MemorySegment>,
    #[serde(default)]
    pub history_pct: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemorySegment {
    /// `Active`, `Wired`, `Compressed`, `Used`, `Cache`, `Buffers`, `Free`.
    pub label: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GpuTelemetry {
    pub name: String,
    pub usage_pct: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_total_bytes: Option<u64>,
    #[serde(default)]
    pub history_pct: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DiskTelemetry {
    pub volume_name: String,
    pub mount_point: String,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub used_pct: f32,
    pub available_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetworkTelemetry {
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    #[serde(default)]
    pub history_rx: Vec<u64>,
    #[serde(default)]
    pub history_tx: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BatteryTelemetry {
    pub charge_pct: f32,
    pub charging: bool,
    /// `ac` or `battery`.
    pub power_source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_remaining_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_pct: Option<f32>,
}

/// An app's memory: its helpers folded in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AppUsageRow {
    /// The app's display name alone: never a path, an argument or a variable.
    pub app_name: String,
    pub bytes: u64,
    /// Of the machine's memory.
    pub pct: f32,
    pub process_count: u32,
}

/// An app's power: its helpers folded in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AppPowerRow {
    pub app_name: String,
    /// CPU now, of one core (so above 100 on several).
    pub cpu_pct: f32,
    /// Its energy impact: CPU averaged over the last minute, of one core.
    pub energy_score: f32,
    pub process_count: u32,
}

/// Whether a share reads as high load ([`TELEMETRY_HIGH_PCT`] or more).
pub fn is_high(pct: f32) -> bool {
    pct >= TELEMETRY_HIGH_PCT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MachineTelemetry {
        MachineTelemetry {
            sampled_at_ms: 1_797_876_508_744,
            interval_ms: TELEMETRY_INTERVAL_MS,
            os: "macos".into(),
            cpu: Some(CpuTelemetry { usage_pct: 42.5, user_pct: Some(28.0), system_pct: Some(14.5), cores: 16, load_1m: Some(3.2), history_pct: vec![10, 42, 88] }),
            memory: Some(MemoryTelemetry {
                used_bytes: 41_000_000_000,
                total_bytes: 68_719_476_736,
                used_pct: 59.7,
                pressure: Some("normal".into()),
                breakdown: vec![MemorySegment { label: "Active".into(), bytes: 20_000_000_000 }, MemorySegment { label: "Free".into(), bytes: 1 }],
                history_pct: vec![59, 60],
            }),
            gpu: None,
            disk: Some(DiskTelemetry { volume_name: "Macintosh HD".into(), mount_point: "/".into(), used_bytes: 600, total_bytes: 1000, used_pct: 60.0, available_bytes: 400 }),
            network: Some(NetworkTelemetry { rx_bytes_per_sec: 1200, tx_bytes_per_sec: 300, history_rx: vec![1, 2], history_tx: vec![3, 4] }),
            battery: None,
            memory_by_app: vec![AppUsageRow { app_name: "Google Chrome".into(), bytes: 4_000_000_000, pct: 5.8, process_count: 23 }],
            power_by_app: vec![AppPowerRow { app_name: "Visual Studio Code".into(), cpu_pct: 34.0, energy_score: 21.5, process_count: 9 }],
        }
    }

    /// A machine's telemetry goes over the line and comes back the same;
    /// a part it cannot say is left out of what is written, never `null`.
    #[test]
    fn telemetry_round_trips_and_leaves_out_what_a_machine_cannot_say() {
        let said = sample();
        let text = serde_json::to_string(&said).unwrap();
        assert_eq!(serde_json::from_str::<MachineTelemetry>(&text).unwrap(), said);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(value.get("gpu").is_none() && value.get("battery").is_none(), "{text}");
        assert_eq!(value["memory_by_app"][0]["process_count"], 23);
        // An older or leaner node's answer, with only some parts, still reads.
        let lean: MachineTelemetry = serde_json::from_str(r#"{"os":"linux","cpu":{"usage_pct":3,"cores":2}}"#).unwrap();
        assert_eq!(lean.cpu.as_ref().map(|cpu| cpu.cores), Some(2));
        assert!(lean.memory.is_none() && lean.memory_by_app.is_empty());
    }

    /// What the screen calls the last minute is one: the points a history
    /// holds, at the time between them.
    #[test]
    fn a_history_is_one_minute() {
        assert_eq!(TELEMETRY_HISTORY as u64 * u64::from(TELEMETRY_INTERVAL_MS), 60_000);
    }

    #[test]
    fn high_load_starts_at_eighty() {
        assert!(!is_high(79.9));
        assert!(is_high(80.0));
        assert!(is_high(100.0));
    }
}
