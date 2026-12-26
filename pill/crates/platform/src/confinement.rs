//! Confinement: running a command with less than the node may (fewer
//! folders, fewer programs, no network but a proxy), for calls that come
//! from another machine or a sandbox.
//!
//! - macOS: `sandbox-exec -p <profile>` (Seatbelt) wrapped around the
//!   program ([`LaunchSpec::wrapped`]); Linux: Landlock and seccomp entered
//!   in the child before `exec` ([`LaunchSpec::pre_exec`]). Linux's are here
//!   ([`linux`]), for the node (`integration_egress`, `data_walls`) and the
//!   hub's channel plugins (`pill-plugin`'s `confine`); the Seatbelt
//!   profiles are their callers'.
//! - Windows (Phase 3, not yet): AppContainer / LPAC with capability SIDs.
//!   Until Phase 3's tests N1–N16 pass the ceiling is
//!   [`PlatformCapability::BlockedBySecurityPolicy`].
//!
//! [`ConfinementBackend::confine`] takes the launch by value and gives back
//! the confined one, keeping the caller's environment (a cleared one stays
//! cleared), folder and streams: nothing is rebuilt from a half-readable
//! command. A backend whose capability is not available refuses (see
//! [`crate::require`]), and an error means the command must not run: a
//! command meant to be confined is never run unconfined.

#[cfg(target_os = "linux")]
pub mod linux;

use std::io;
use std::path::PathBuf;

use crate::process::LaunchSpec;
use crate::PlatformCapability;

/// What a confined command may reach: the fields of the node's `Confine`
/// today (`node/src/integrations.rs`), so no backend is weaker than it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfinementPolicy {
    /// Read and written, never run from: its run's own folder, its
    /// profile's (never the secrets kept beside it).
    pub write: Vec<PathBuf>,
    /// Read, never run from: the program's folders, the run's secret files.
    pub read: Vec<PathBuf>,
    /// Never read where all else may be (macOS): the person's home,
    /// `/Volumes`, the temporary folders, the Keychains and Pill's own data;
    /// the run's own folders are read again.
    pub private: Vec<PathBuf>,
    /// The only programs it runs: its own, its interpreter's and (Linux)
    /// their loader.
    pub exec_files: Vec<PathBuf>,
    /// Folders it may run programs from too (where its packages were
    /// installed).
    pub exec_dirs: Vec<PathBuf>,
    /// Never read, nor any folder above one (Linux): the shared `bin`
    /// folders, so a loader given one program cannot read the rest.
    pub no_read: Vec<PathBuf>,
    /// The local proxy port its network goes through; `None`: no network.
    pub proxy_port: Option<u16>,
}

/// Runs commands confined.
pub trait ConfinementBackend {
    /// This backend's capability (held under [`capability()`]).
    fn capability(&self) -> PlatformCapability;

    /// `launch` confined under `policy`: wrapped, given child setup, or
    /// both, with its environment, folder and streams kept. An error when it
    /// cannot be, and then nothing may run.
    fn confine(&self, launch: LaunchSpec, policy: &ConfinementPolicy) -> io::Result<LaunchSpec>;
}

/// This build's ceiling for confinement on this OS. On a machine whose
/// kernel or OS lacks the mechanism, the backend's probe narrows it.
pub fn capability() -> PlatformCapability {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        PlatformCapability::Available
    }
    #[cfg(windows)]
    {
        PlatformCapability::BlockedBySecurityPolicy {
            reason: "no AppContainer confinement on Windows yet (Phase 3, tests N1-N16)".into(),
            remediation: None,
        }
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    {
        PlatformCapability::blocked("confinement is built for macOS and Linux only")
    }
    #[cfg(not(any(unix, windows)))]
    {
        PlatformCapability::blocked("confinement is built for Unix and Windows only")
    }
}
