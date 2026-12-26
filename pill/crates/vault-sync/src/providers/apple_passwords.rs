//! Apple Passwords (macOS): no longer synced.
//!
//! Apple lets no other app list what its Passwords keeps, so there is
//! nothing to sync from it. The hub offers it nowhere and refuses to add or
//! sync it; what is left here answers for a source kept from before, and for
//! an older hub that still asks this machine. It runs no program and reads no
//! file.

use async_trait::async_trait;

use crate::*;

/// What a pull is refused with ([`SyncError::Unavailable`]'s detail).
pub const REMOVED: &str = "apple_passwords_removed";

/// Apple Passwords's adapter: never there to sync, never written to.
#[derive(Clone, Copy, Debug, Default)]
pub struct ApplePasswordsAdapter;

#[async_trait]
impl VaultSyncAdapter for ApplePasswordsAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::ApplePasswords
    }

    /// Still a machine's alone, so a source kept from before is not said to
    /// be in the wrong place.
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: false, supports_jit: false, supports_hub_cloud: false, supports_machine_local: true, default_locality: SyncLocality::MachinePool }
    }

    async fn probe(&self, _ctx: &ProbeContext) -> ProbeResult {
        ProviderProbe { provider: VaultProvider::ApplePasswords, state: ProbeState::Unavailable, detail: None, supports_writeback: false, node: None }
    }

    async fn pull(&self, _req: &PullRequest) -> Result<PullBatch, SyncError> {
        Err(SyncError::Unavailable(REMOVED.into()))
    }

    async fn push(&self, _req: &PushRequest) -> Result<PushOutcome, SyncError> {
        Err(SyncError::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// The settings a source kept from before may hold: the bridge's, an
    /// export's, and none.
    fn kept_settings() -> [BTreeMap<String, String>; 3] {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
        [map(&[("mode", "bridge"), ("unattended_unlock", "on"), ("apw_bin", "apw")]), map(&[("mode", "export"), ("export_path", "/Users/me/Passwords.csv")]), map(&[])]
    }

    #[tokio::test]
    async fn it_is_never_there_to_sync_whatever_a_kept_source_says() {
        for settings in kept_settings() {
            for os in ["macos", "linux"] {
                let ctx = ProbeContext { on_hub: false, in_sandbox: false, os: os.into(), settings: settings.clone() };
                let probe = ApplePasswordsAdapter.probe(&ctx).await;
                assert_eq!((probe.provider, probe.state, probe.detail, probe.supports_writeback), (VaultProvider::ApplePasswords, ProbeState::Unavailable, None, false), "{os}: {settings:?}");
            }
            let pull = PullRequest { source_id: "vs_a".into(), settings: settings.clone(), ..Default::default() };
            let refused = ApplePasswordsAdapter.pull(&pull).await.unwrap_err();
            assert_eq!(refused, SyncError::Unavailable("apple_passwords_removed".into()));
            assert_eq!((refused.code(), refused.detail()), ("provider_unavailable", Some("apple_passwords_removed")), "its reason reaches the owner");
            let push = PushRequest { source_id: "vs_a".into(), op: WritebackOp::Upsert, item: ExternalItem::new("a", "A"), base_revision: None, changed: BTreeSet::new(), secrets: SourceSecrets::default(), settings };
            assert_eq!(ApplePasswordsAdapter.push(&push).await.unwrap_err(), SyncError::ReadOnly);
        }
    }

    /// A source kept from before stands where it did: on the owner's
    /// machines, never misplaced there.
    #[test]
    fn a_kept_source_is_still_a_machines() {
        let caps = ApplePasswordsAdapter.capabilities();
        assert!(caps.runs_at(SyncLocality::MachinePool) && !caps.runs_at(SyncLocality::Hub));
        assert!(!caps.supports_writeback && !caps.supports_jit);
        assert!(!ApplePasswordsAdapter.writes_back(&BTreeMap::new()));
    }
}
