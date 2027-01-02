//! An in-memory password manager, for tests of the hub's and the node's
//! sync: items kept by id, each revision its keyed fingerprint, a push
//! applied only on the revision it was based on (else upstream's item
//! comes back as a conflict), deletions seen by a complete pull.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

use crate::*;

/// The manager's state, shared with the test that drives it.
#[derive(Default, Debug)]
pub struct MemoryVault {
    pub items: BTreeMap<String, ExternalItem>,
    pub next_id: u64,
    pub pulls: u32,
    /// How many of `pulls` were each source's, by its id: what a test counts
    /// where others pull from the same manager beside it.
    pub pulls_by: BTreeMap<String, u32>,
    pub pushes: u32,
    /// Refuse every call with this, as a locked manager would.
    pub fail_with: Option<SyncError>,
    /// Take this long over each write-back, as a manager waiting on a
    /// person (Touch ID) would.
    pub push_delay: Option<std::time::Duration>,
    /// The vault each write-back's item and each live fetch named, in order
    /// (VS-1R3): what a test checks was carried.
    pub push_vaults: Vec<Option<String>>,
    pub jit_vaults: Vec<Option<String>>,
    /// What each write-back was told of the urls Pill had, by its source, in
    /// order ([`PushRequest::urls_given`]).
    pub push_urls_given: Vec<(String, Option<BTreeSet<String>>)>,
    /// Each batch of write-backs asked for, by its source and how many it
    /// held (VS-4R1).
    pub batches: Vec<(String, usize)>,
    /// What each source's pulls and write-backs are held by, by its id
    /// ([`MemoryAdapter::hold`]).
    pub holds: BTreeMap<String, Arc<Hold>>,
}

/// Holds a source's manager as it is asked, until the test lets it answer.
#[derive(Debug)]
pub struct Hold {
    asked: Semaphore,
    answers: Semaphore,
}

impl Hold {
    /// Once its manager is being asked: each pull or write-back counts once.
    pub async fn asked(&self) {
        self.asked.acquire().await.expect("never closed").forget();
    }

    /// Lets one pull or write-back be answered.
    pub fn answer(&self) {
        self.answers.add_permits(1);
    }
}

/// The setting a stand-in reads alone under (`read_only`).
pub const MEMORY_MODE: &str = "memory_mode";
/// The setting a stand-in refuses every change to an existing item under
/// (`never`), as [`EDITS_REFUSED`].
pub const MEMORY_EDITS: &str = "memory_edits";
/// What a stand-in that never changes an existing item refuses with.
pub const EDITS_REFUSED: &str = "memory_edit_refused";

/// The setting a stand-in's vault is a file it only reads under (`read_only`,
/// VS-4R1), as a KDBX 3 database is: its settings say two-way, its pull says
/// not, and it refuses every write-back.
pub const MEMORY_FILE: &str = "memory_file";
/// The setting a stand-in takes only so many write-backs a batch under: the
/// next is refused [`RATE_LIMITED`].
pub const MEMORY_RATE_LIMIT_AFTER: &str = "memory_rate_limit_after";

/// The setting a stand-in refuses every write-back under, with the error it
/// names: a code (`bad_credential`), else a provider's own detail
/// (`bw_failed`).
pub const MEMORY_PUSH_FAILS: &str = "memory_push_fails";

/// The setting [`MEMORY_PUSH_FAILS`] is of the item with this label alone
/// under.
pub const MEMORY_PUSH_FAILS_ON: &str = "memory_push_fails_on";
/// The setting a stand-in cannot be opened to write back under, with the
/// error it names ([`MEMORY_PUSH_FAILS`]): no item is tried.
pub const MEMORY_SESSION_FAILS: &str = "memory_session_fails";
/// The setting a stand-in never answers a write-back of the item with this
/// label under.
pub const MEMORY_HANGS_ON: &str = "memory_hangs_on";
/// The setting a stand-in takes so many ms over each write-back under.
pub const MEMORY_PUSH_MS: &str = "memory_push_ms";
/// The setting a stand-in takes so many ms over each pull under.
pub const MEMORY_PULL_MS: &str = "memory_pull_ms";

/// The error `key` names: `code`, `code:detail`, or a provider's own detail.
fn named_error(settings: &BTreeMap<String, String>, key: &str) -> Option<SyncError> {
    let named = settings.get(key)?;
    if let Some((code, detail)) = named.split_once(':') {
        return Some(SyncError::from_wire(code, Some(detail)));
    }
    Some(match SyncError::from_code(named) {
        SyncError::Provider(_) => SyncError::Provider(named.clone()),
        err => err,
    })
}

fn push_fails(req: &PushRequest) -> Option<SyncError> {
    let of_this = req.settings.get(MEMORY_PUSH_FAILS_ON).is_none_or(|label| *label == req.item.label);
    named_error(&req.settings, MEMORY_PUSH_FAILS).filter(|_| of_this)
}

fn file_reads_alone(settings: &BTreeMap<String, String>) -> bool {
    settings.get(MEMORY_FILE).map(String::as_str) == Some("read_only")
}

/// An adapter over a [`MemoryVault`], speaking as `provider`.
#[derive(Clone, Debug)]
pub struct MemoryAdapter {
    pub provider: VaultProvider,
    pub vault: Arc<Mutex<MemoryVault>>,
    pub writeback: bool,
    /// The one side it runs on, as a hub-only CLI or a desktop app; none:
    /// both.
    pub only_at: Option<SyncLocality>,
}

impl MemoryAdapter {
    pub fn new(provider: VaultProvider) -> MemoryAdapter {
        MemoryAdapter { provider, vault: Arc::default(), writeback: true, only_at: None }
    }

    /// Running on the hub alone, or on a machine alone.
    pub fn runs_only_at(mut self, locality: SyncLocality) -> MemoryAdapter {
        self.only_at = Some(locality);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryVault> {
        self.vault.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Puts `item` upstream as the manager would after an edit there:
    /// its revision its fingerprint under `salt`.
    pub fn put_upstream(&self, salt: &[u8], mut item: ExternalItem) {
        item.external_hash = item_hash(salt, &item);
        self.lock().items.insert(item.external_id.clone(), item);
    }

    pub fn remove_upstream(&self, external_id: &str) {
        self.lock().items.remove(external_id);
    }

    /// Holds each pull and write-back of `source_id` from here on.
    pub fn hold(&self, source_id: &str) -> Arc<Hold> {
        let hold = Arc::new(Hold { asked: Semaphore::new(0), answers: Semaphore::new(0) });
        self.lock().holds.insert(source_id.to_owned(), hold.clone());
        hold
    }

    /// Holds `source_id`'s no more.
    pub fn let_go(&self, source_id: &str) {
        self.lock().holds.remove(source_id);
    }

    async fn held(&self, source_id: &str) {
        let hold = self.lock().holds.get(source_id).cloned();
        if let Some(hold) = hold {
            hold.asked.add_permits(1);
            hold.answers.acquire().await.expect("never closed").forget();
        }
    }
}

#[async_trait]
impl VaultSyncAdapter for MemoryAdapter {
    fn provider(&self) -> VaultProvider {
        self.provider
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_writeback: self.writeback,
            supports_jit: true,
            supports_hub_cloud: self.only_at != Some(SyncLocality::MachinePool),
            supports_machine_local: self.only_at != Some(SyncLocality::Hub),
            default_locality: self.only_at.unwrap_or(SyncLocality::Hub),
        }
    }

    /// A stand-in for a mode that only reads (VS-1R3 N2): settings
    /// `memory_mode: read_only`.
    fn writes_back(&self, settings: &BTreeMap<String, String>) -> bool {
        self.writeback && settings.get(MEMORY_MODE).map(String::as_str) != Some("read_only")
    }

    /// A stand-in for a manager that never changes an existing item (VS-1R3
    /// N5): settings `memory_edits: never`.
    fn edits_existing(&self, settings: &BTreeMap<String, String>) -> Result<(), SyncError> {
        if !self.writes_back(settings) {
            return Err(SyncError::ReadOnly);
        }
        if settings.get(MEMORY_EDITS).map(String::as_str) == Some("never") {
            return Err(SyncError::Invalid(EDITS_REFUSED.into()));
        }
        Ok(())
    }

    async fn probe(&self, _ctx: &ProbeContext) -> ProbeResult {
        ProviderProbe { provider: self.provider, state: ProbeState::Ready, detail: Some("memory".into()), supports_writeback: self.writeback, node: None }
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        self.held(&req.source_id).await;
        if let Some(ms) = req.settings.get(MEMORY_PULL_MS).and_then(|ms| ms.parse().ok()) {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        let mut vault = self.lock();
        if let Some(err) = &vault.fail_with {
            return Err(err.clone());
        }
        vault.pulls += 1;
        *vault.pulls_by.entry(req.source_id.clone()).or_default() += 1;
        let items = vault.items.values().filter(|item| scope_takes(&req.scope, item)).cloned().collect();
        Ok(PullBatch { items, complete: true, truncated: false, supports_writeback: file_reads_alone(&req.settings).then_some(false), vaults_listed: None, vaults_open: None, not_kept: Vec::new() })
    }

    async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        self.held(&req.source_id).await;
        let delay = self.lock().push_delay;
        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }
        if let Some(ms) = req.settings.get(MEMORY_PUSH_MS).and_then(|ms| ms.parse().ok()) {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        if req.settings.get(MEMORY_HANGS_ON) == Some(&req.item.label) {
            std::future::pending::<()>().await;
        }
        let mut vault = self.lock();
        if let Some(err) = &vault.fail_with {
            return Err(err.clone());
        }
        if file_reads_alone(&req.settings) {
            return Err(SyncError::ReadOnly);
        }
        if let Some(err) = push_fails(req) {
            return Err(err);
        }
        vault.pushes += 1;
        vault.push_vaults.push(req.item.vault.clone());
        vault.push_urls_given.push((req.source_id.clone(), req.urls_given.clone()));
        let id = req.item.external_id.clone();
        if let Some(upstream) = vault.items.get(&id) {
            if req.base_revision.as_deref() != Some(upstream.external_hash.as_str()) {
                return Ok(PushOutcome::Conflict { upstream: upstream.clone() });
            }
        } else if !id.is_empty() && req.op == WritebackOp::Upsert {
            return Err(SyncError::NotFound);
        }
        if req.op == WritebackOp::Delete {
            vault.items.remove(&id);
            return Ok(PushOutcome::Applied { external_id: id, new_hash: String::new(), updated_at: None });
        }
        // A patch: only the fields named change; a new item is taken whole.
        let mut item = match vault.items.get(&id) {
            Some(upstream) => {
                let mut patched = upstream.clone();
                for field in &req.changed {
                    match field {
                        pill_proto::vault::ItemField::Label => patched.label = req.item.label.clone(),
                        pill_proto::vault::ItemField::Username => patched.username = req.item.username.clone(),
                        pill_proto::vault::ItemField::Password => patched.password = req.item.password.clone(),
                        // What Pill never had of upstream's (an app link, a
                        // url its pull left out) is kept beside the urls it sent.
                        pill_proto::vault::ItemField::Urls => {
                            let mut urls = req.item.urls.clone();
                            let there: Vec<&str> = upstream.urls.iter().map(|url| url.trim()).collect();
                            for (url, had) in upstream.urls.iter().zip(req.urls_had().among(&there)) {
                                if had.is_none() && !urls.contains(url) {
                                    urls.push(url.clone());
                                }
                            }
                            patched.urls = urls;
                        }
                        pill_proto::vault::ItemField::TotpUri => patched.totp_uri = req.item.totp_uri.clone(),
                        pill_proto::vault::ItemField::Notes => patched.notes = req.item.notes.clone(),
                        pill_proto::vault::ItemField::Unknown => {}
                    }
                }
                patched
            }
            None => req.item.clone(),
        };
        if item.external_id.is_empty() {
            vault.next_id += 1;
            item.external_id = format!("mem-{}", vault.next_id);
        }
        item.external_hash = item_hash(&req.secrets.salt, &item);
        let applied = PushOutcome::Applied { external_id: item.external_id.clone(), new_hash: item.external_hash.clone(), updated_at: None };
        vault.items.insert(item.external_id.clone(), item);
        Ok(applied)
    }

    async fn push_batch(&self, reqs: &[PushRequest], answers: &PushAnswers) -> Result<(), SyncError> {
        let Some(first) = reqs.first() else { return Ok(()) };
        self.lock().batches.push((first.source_id.clone(), reqs.len()));
        if let Some(err) = named_error(&first.settings, MEMORY_SESSION_FAILS) {
            return Err(err);
        }
        let most = first.settings.get(MEMORY_RATE_LIMIT_AFTER).and_then(|most| most.parse::<usize>().ok()).unwrap_or(usize::MAX);
        for (n, req) in reqs.iter().enumerate() {
            let answer = if n < most { self.push(req).await } else { Err(SyncError::Provider(RATE_LIMITED.into())) };
            if !answers.tell(answer) {
                break;
            }
        }
        Ok(())
    }

    async fn jit_fetch(&self, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let mut vault = self.lock();
        if let Some(err) = &vault.fail_with {
            return Err(err.clone());
        }
        vault.jit_vaults.push(req.vault.clone());
        vault.items.get(&req.external_id).cloned().map(Zeroizing::new).ok_or(SyncError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_push_on_a_stale_revision_comes_back_as_a_conflict() {
        let adapter = MemoryAdapter::new(VaultProvider::Bitwarden);
        let salt = b"salt".to_vec();
        adapter.put_upstream(&salt, ExternalItem::new("a", "A").with(|i| i.password = "one".into()));
        let pulled = adapter.pull(&PullRequest::default()).await.unwrap();
        let base = pulled.items[0].external_hash.clone();
        // Edited upstream meanwhile.
        adapter.put_upstream(&salt, ExternalItem::new("a", "A").with(|i| i.password = "two".into()));
        let secrets = SourceSecrets { salt: Zeroizing::new(salt.clone()), credential: None };
        let mut req = PushRequest {
            source_id: "vs_a".into(),
            op: WritebackOp::Upsert,
            item: ExternalItem::new("a", "A").with(|i| i.password = "mine".into()),
            base_revision: Some(base),
            changed: [pill_proto::vault::ItemField::Password].into_iter().collect(),
            urls_given: None,
            secrets,
            settings: Default::default(),
        };
        match adapter.push(&req).await.unwrap() {
            PushOutcome::Conflict { upstream } => assert_eq!(upstream.password, "two"),
            other => panic!("{other:?}"),
        }
        assert_eq!(adapter.vault.lock().unwrap().items["a"].password, "two", "never clobbered");
        // On the current revision, only the changed field is written: what
        // upstream keeps beside it (its urls) stays.
        adapter.put_upstream(&salt, ExternalItem::new("a", "A").with(|i| {
            i.password = "two".into();
            i.urls = vec!["android://com.example.app".into()];
        }));
        req.base_revision = Some(adapter.vault.lock().unwrap().items["a"].external_hash.clone());
        assert!(matches!(adapter.push(&req).await.unwrap(), PushOutcome::Applied { .. }));
        let upstream = adapter.vault.lock().unwrap().items["a"].clone();
        assert_eq!((upstream.password.as_str(), upstream.urls.clone()), ("mine", vec!["android://com.example.app".to_owned()]));
        // A urls patch keeps what Pill could not read upstream.
        req.changed = [pill_proto::vault::ItemField::Urls].into_iter().collect();
        req.item.urls = vec!["https://example.com/".into()];
        req.base_revision = Some(upstream.external_hash.clone());
        assert!(matches!(adapter.push(&req).await.unwrap(), PushOutcome::Applied { .. }));
        assert_eq!(adapter.vault.lock().unwrap().items["a"].urls, vec!["https://example.com/".to_owned(), "android://com.example.app".to_owned()]);
    }
}
