//! The OS contracts Pill runs on, one module per seam, and what each can do
//! on this machine.
//!
//! Every seam answers with a [`PlatformCapability`] (the wire type, from
//! `pill-proto`). Each module's `capability()` is this build's **ceiling**
//! for its seam on this OS: what Pill as built can offer here before any
//! probe of the machine. A backend's own `capability(&self)` may only narrow
//! it ([`within`]), never widen it. On Windows every ceiling fails closed
//! until the wave that implements it lands (wiki
//! `architecture/windows/phase1/platform-seams`): [`sealed_root`] and
//! [`confinement`] say [`PlatformCapability::BlockedBySecurityPolicy`],
//! [`vm`] says [`PlatformCapability::Unavailable`], and none says
//! [`PlatformCapability::Available`] but [`storage`] (W1b) and [`process`],
//! whose Windows backend (the node's, over the harness's Job Objects) W1d
//! brought.
//!
//! - [`storage`]: owner-only folders and files, file locks, atomic replace
//!   ([`storage::PrivateStorage`]; working on Unix and Windows).
//! - [`process`]: process trees started, cancelled and reaped as one
//!   ([`process::ProcessSupervisor`], [`process::ProcessTree`], and the
//!   async forms [`process::AsyncProcessTree`]; working on Unix, and on
//!   Windows through the node's backend), from an owned, portable
//!   [`LaunchSpec`] that every launch seam shares; [`process::os`] for a
//!   process no tree holds.
//! - [`sealed_root`]: a folder no link, junction or hard link escapes
//!   ([`sealed_root::SealedRoot`]).
//! - [`transport`]: private local endpoints between the node and its helpers
//!   ([`transport::LocalTransport`]).
//! - [`terminal`]: pseudo-terminals ([`terminal::TerminalSession`]).
//! - [`execution`]: finding and launching programs
//!   ([`execution::ExecutionEnvironment`]).
//! - [`confinement`]: running a command with less than the node may
//!   ([`confinement::ConfinementBackend`]); on Windows its primitive is
//!   `appcontainer` (Phase 3A: profiles, capability SIDs, a confined child's
//!   own desktop and Job, broker attribution, the N1–N16 probe), whose
//!   pieces the VM helper's confinement builds on (not the WHP process as
//!   it is: Windows refuses the hypervisor platform to a capability-less
//!   AppContainer). Its ceiling stays blocked until the probe passes live.
//!   The probe's verdict logic and the profile naming are built on every
//!   OS (`appcontainer/judge.rs`), so their tests run in Linux CI too.
//! - [`desktop`]: the signed-in desktop computer use drives
//!   ([`desktop::DesktopSession`]).
//! - [`vm`]: Isolated VMs ([`vm::VmBackend`]).
//! - [`startup`]: what a program lets go of once it has started.
//! - [`lifecycle`]: single instance and self-update relaunch
//!   ([`lifecycle::LifecycleControl`]).

pub use pill_proto::PlatformCapability;
pub use process::{LaunchSpec, StdioSpec};

#[cfg(windows)]
pub mod appcontainer;
/// Off Windows, only AppContainer's pure half (`appcontainer/judge.rs`: the
/// N1–N16 verdicts and report, profile naming, sweep scopes, Job flag
/// rules), crate-internal: built here so Linux CI runs its tests, while the
/// public API off Windows stays as it was.
#[cfg(not(windows))]
#[allow(dead_code)]
mod appcontainer {
    pub(crate) mod judge;
}
pub mod confinement;
pub mod desktop;
pub mod execution;
pub mod lifecycle;
pub mod process;
pub mod sealed_root;
mod sha256;
pub mod startup;
pub mod storage;
pub mod terminal;
pub mod transport;
pub mod vm;

use std::io;

/// One OS seam of Pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seam {
    Storage,
    Process,
    SealedRoot,
    Transport,
    Terminal,
    Execution,
    Confinement,
    Desktop,
    Vm,
    Lifecycle,
}

impl Seam {
    /// Every seam, in the order the spec lists them.
    pub const ALL: [Seam; 10] = [
        Seam::Storage,
        Seam::Process,
        Seam::SealedRoot,
        Seam::Transport,
        Seam::Terminal,
        Seam::Execution,
        Seam::Confinement,
        Seam::Desktop,
        Seam::Vm,
        Seam::Lifecycle,
    ];

    /// Its name, in snake case.
    pub fn name(self) -> &'static str {
        match self {
            Seam::Storage => "storage",
            Seam::Process => "process",
            Seam::SealedRoot => "sealed_root",
            Seam::Transport => "transport",
            Seam::Terminal => "terminal",
            Seam::Execution => "execution",
            Seam::Confinement => "confinement",
            Seam::Desktop => "desktop",
            Seam::Vm => "vm",
            Seam::Lifecycle => "lifecycle",
        }
    }

    /// This build's ceiling for the seam on this OS (its module's
    /// `capability()`).
    pub fn capability(self) -> PlatformCapability {
        match self {
            Seam::Storage => storage::capability(),
            Seam::Process => process::capability(),
            Seam::SealedRoot => sealed_root::capability(),
            Seam::Transport => transport::capability(),
            Seam::Terminal => terminal::capability(),
            Seam::Execution => execution::capability(),
            Seam::Confinement => confinement::capability(),
            Seam::Desktop => desktop::capability(),
            Seam::Vm => vm::capability(),
            Seam::Lifecycle => lifecycle::capability(),
        }
    }
}

/// What a backend may say, held under its seam's ceiling: the probe's answer
/// when the ceiling is [`PlatformCapability::Available`], else the ceiling.
/// A probe never makes a seam more available than the build allows. A
/// security policy is never hidden: when either side is
/// [`PlatformCapability::BlockedBySecurityPolicy`], the answer is that block
/// (the ceiling's, when both are), so a screen never offers a setup or a
/// restart that a policy would still block.
pub fn within(ceiling: PlatformCapability, probed: PlatformCapability) -> PlatformCapability {
    if ceiling.is_available() || (probed.is_blocked() && !ceiling.is_blocked()) {
        probed
    } else {
        ceiling
    }
}

/// `Ok` only when `capability` is [`PlatformCapability::Available`]; else an
/// error naming the state and its reason, for a call site that must fail
/// closed: [`io::ErrorKind::PermissionDenied`] when blocked by a security
/// policy, [`io::ErrorKind::Unsupported`] otherwise.
pub fn require(seam: Seam, capability: &PlatformCapability) -> io::Result<()> {
    if capability.is_available() {
        return Ok(());
    }
    let kind = if capability.is_blocked() { io::ErrorKind::PermissionDenied } else { io::ErrorKind::Unsupported };
    let message = match capability.reason() {
        Some(reason) => format!("{}: {}: {reason}", seam.name(), capability.state()),
        None => format!("{}: {}", seam.name(), capability.state()),
    };
    Err(io::Error::new(kind, message))
}

/// A seam not yet built for Windows: [`PlatformCapability::Unavailable`]
/// naming the wave that brings it.
#[cfg(windows)]
pub(crate) fn not_yet_on_windows(what: &str, wave: &str) -> PlatformCapability {
    PlatformCapability::Unavailable {
        reason: format!("{what} is not yet built for Windows ({wave})"),
        remediation: None,
    }
}

/// A Unix seam with no implementation on this flavour of Unix (only macOS
/// and Linux are built).
#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
pub(crate) fn not_on_this_unix(what: &str) -> PlatformCapability {
    PlatformCapability::unavailable(format!("{what} is built for macOS and Linux only"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_never_widens() {
        let blocked = PlatformCapability::blocked("not yet");
        assert_eq!(within(blocked.clone(), PlatformCapability::Available), blocked);
        let restart = PlatformCapability::RequiresRestart { reason: None };
        assert_eq!(within(PlatformCapability::Available, restart.clone()), restart);
        assert_eq!(within(PlatformCapability::Available, PlatformCapability::Available), PlatformCapability::Available);
        assert_eq!(within(PlatformCapability::Available, PlatformCapability::Unknown), PlatformCapability::Unknown);
    }

    #[test]
    fn a_security_policy_is_never_hidden() {
        let setup = PlatformCapability::RequiresAdministratorSetup { reason: Some("turn on WHP".into()), remediation: None };
        let policy = PlatformCapability::blocked("device guard forbids it");
        assert_eq!(within(setup.clone(), policy.clone()), policy);
        assert_eq!(within(PlatformCapability::unavailable("x"), policy.clone()), policy);
        assert_eq!(within(policy.clone(), setup), policy);
        // Both blocked: the build's own reason stays.
        let ours = PlatformCapability::blocked("not yet built");
        assert_eq!(within(ours.clone(), policy), ours);
    }

    #[test]
    fn require_fails_closed() {
        assert!(require(Seam::Storage, &PlatformCapability::Available).is_ok());
        let err = require(Seam::SealedRoot, &PlatformCapability::blocked("no walker")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("sealed_root: blocked_by_security_policy: no walker"), "{err}");
        let err = require(Seam::Vm, &PlatformCapability::unavailable("no hypervisor")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
        let err = require(Seam::Vm, &PlatformCapability::Unknown).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn every_seam_is_listed_once() {
        let mut names: Vec<&str> = Seam::ALL.iter().map(|s| s.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 10);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn unix_ceilings_are_open() {
        for seam in Seam::ALL {
            assert_eq!(seam.capability(), PlatformCapability::Available, "{seam:?}");
        }
    }

    /// The Phase 1 invariant: nothing is offered on Windows before the wave
    /// that makes it safe; the sealed walls and confinement are blocked by
    /// policy. Isolated VMs (Phase 5D) are x86_64's alone.
    #[cfg(windows)]
    #[test]
    fn windows_fails_closed() {
        // Phase 1's seams that are built: private storage (W1b), process
        // trees (W1d), sealed folders (W1c, its NTFS suite passed live),
        // local transport and terminals (W1e); and Isolated VMs (5D).
        let vm: &[Seam] = if cfg!(target_arch = "x86_64") { &[Seam::Vm] } else { &[] };
        let built: Vec<Seam> = [Seam::Storage, Seam::Process, Seam::SealedRoot, Seam::Transport, Seam::Terminal].iter().chain(vm).copied().collect();
        for seam in &built {
            assert_eq!(seam.capability(), PlatformCapability::Available, "{seam:?}");
        }
        for seam in Seam::ALL.into_iter().filter(|seam| !built.contains(seam)) {
            let cap = seam.capability();
            assert!(!cap.is_available(), "{seam:?} must not be available on Windows yet: {cap:?}");
            assert!(require(seam, &cap).is_err(), "{seam:?}");
        }
        assert!(confinement::capability().is_blocked());
        if !cfg!(target_arch = "x86_64") {
            assert!(matches!(vm::capability(), PlatformCapability::UnsupportedOnThisArchitecture { .. }));
        }
    }
}
