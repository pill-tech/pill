//! Password manager sync (VS-1): the reconciler on `keys.db` alone, and the
//! whole path on a hub (a source connected, synced through the hub's own
//! adapter, written back, conflicted and settled, tombstoned; a machine
//! pool all away owing its pull), never a value in the record.

use super::*;
use pill_proto::vault::{SyncSchedule, VaultProvider, VaultSourceScope};
use serde_json::{json, Value};

const SALT: &[u8] = b"a-source-fingerprint-key-32bytes";
const SEED: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

/// A pull reconciled with no key of the vault's, as a scheduled one is.
fn reconcile(keys: &Keys, source: &VaultSource, salt: &[u8], items: &[ExternalItem], complete: bool, allow_mass: bool, now: Millis) -> Result<Reconciled, String> {
    super::reconcile(keys, source, &PulledItems { salt, items, complete, writeback: true, vaults_listed: None }, allow_mass, None, now)
}

/// [`reconcile`] of a whole pull that read the vaults `listed`.
fn reconcile_listed(keys: &Keys, source: &VaultSource, items: &[ExternalItem], listed: &[&str], allow_mass: bool, now: Millis) -> Reconciled {
    let listed = listed.iter().map(|id| (*id).to_owned()).collect();
    super::reconcile(keys, source, &PulledItems { salt: SALT, items, complete: true, writeback: true, vaults_listed: Some(&listed) }, allow_mass, None, now).unwrap()
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-hub-vault-sync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn source(direction: SyncDirection) -> VaultSource {
    VaultSource {
        id: "vs_test".into(),
        provider: VaultProvider::Bitwarden,
        label: "Bitwarden".into(),
        mode: SyncMode::Mirror,
        direction,
        schedule: SyncSchedule::Manual,
        locality: SyncLocality::Hub,
        machine_pool: Vec::new(),
        scope: VaultSourceScope::default(),
        default_policy: v::GrantMode::AskEachTime,
        paused: false,
        has_credential: false,
        settings: Default::default(),
        node_settings: Default::default(),
        created_at: 0,
        status: VaultSourceStatus::default(),
    }
}

/// The hub's adapters for every test here, set once (they share one
/// process), one in-memory manager per test so none sees another's items:
/// Bitwarden (the whole path), Proton Pass (backoff), Dashlane (a push that
/// times out), Keeper (a manual source) and 1Password (`keep_items`, and a
/// login deleted upstream: each its own item, neither counting the other's).
/// Each runs where the real one does.
struct Adapters {
    bitwarden: pill_vault_sync::memory::MemoryAdapter,
    proton: pill_vault_sync::memory::MemoryAdapter,
    dashlane: pill_vault_sync::memory::MemoryAdapter,
    keeper: pill_vault_sync::memory::MemoryAdapter,
    onepassword: pill_vault_sync::memory::MemoryAdapter,
    apple: pill_vault_sync::memory::MemoryAdapter,
}

fn adapters() -> &'static Adapters {
    static ADAPTERS: std::sync::OnceLock<Adapters> = std::sync::OnceLock::new();
    ADAPTERS.get_or_init(|| {
        let made = Adapters {
            bitwarden: pill_vault_sync::memory::MemoryAdapter::new(VaultProvider::Bitwarden).runs_only_at(SyncLocality::Hub),
            proton: pill_vault_sync::memory::MemoryAdapter::new(VaultProvider::ProtonPass).runs_only_at(SyncLocality::Hub),
            dashlane: pill_vault_sync::memory::MemoryAdapter::new(VaultProvider::Dashlane),
            keeper: pill_vault_sync::memory::MemoryAdapter::new(VaultProvider::Keeper).runs_only_at(SyncLocality::Hub),
            onepassword: pill_vault_sync::memory::MemoryAdapter::new(VaultProvider::OnePassword),
            apple: pill_vault_sync::memory::MemoryAdapter::new(VaultProvider::ApplePasswords).runs_only_at(SyncLocality::MachinePool),
        };
        let mut registry = pill_vault_sync::ProviderRegistry::with_defaults();
        for adapter in [&made.bitwarden, &made.keeper, &made.onepassword, &made.apple] {
            registry.register(Box::new(adapter.clone()));
        }
        for adapter in [&made.proton, &made.dashlane] {
            registry.register(Box::new(StandIn(adapter.clone())));
        }
        set_hub_registry_for_tests(registry);
        made
    })
}

type Later<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// How often Dashlane was looked for.
static DASHLANE_PROBES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The vaults Proton Pass's stand-in lists, where a test says
/// ([`proton_lists`]): the items of no other are pulled.
static PROTON_LISTS: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

/// Has Proton Pass's stand-in list `vaults` alone, by id; held under
/// [`ONE_AT_A_TIME`], and `None` again as the test ends.
fn proton_lists(vaults: Option<&[&str]>) {
    *PROTON_LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = vaults.map(|vaults| vaults.iter().map(|id| (*id).to_owned()).collect());
}

/// Lets [`PROTON_LISTS`] go, however its test ends.
struct ListsAll;

impl Drop for ListsAll {
    fn drop(&mut self) {
        proton_lists(None);
    }
}

/// The Proton Pass stand-in, refusing a change before it is kept as the real
/// adapter does, and Dashlane's, counting how often it is looked for.
/// (`async_trait`'s own signatures: no dependency here.)
struct StandIn(pill_vault_sync::memory::MemoryAdapter);

impl StandIn {
    fn real(&self) -> Option<vs::providers::proton_pass::ProtonPassAdapter> {
        (self.0.provider == VaultProvider::ProtonPass).then(Default::default)
    }
}

impl vs::VaultSyncAdapter for StandIn {
    fn provider(&self) -> VaultProvider {
        self.0.provider()
    }

    fn capabilities(&self) -> vs::ProviderCapabilities {
        self.0.capabilities()
    }

    fn writes_back(&self, settings: &std::collections::BTreeMap<String, String>) -> bool {
        self.0.writes_back(settings)
    }

    fn edits_existing(&self, settings: &std::collections::BTreeMap<String, String>) -> Result<(), vs::SyncError> {
        self.0.edits_existing(settings)
    }

    fn check_writeback_edit(&self, settings: &std::collections::BTreeMap<String, String>, existing: &ExternalItem, wanted: &ExternalItem, changed: &BTreeSet<v::ItemField>) -> Result<(), vs::SyncError> {
        match self.real() {
            Some(real) => real.check_writeback_edit(settings, existing, wanted, changed),
            None => self.0.check_writeback_edit(settings, existing, wanted, changed),
        }
    }

    fn check_writeback_create(&self, settings: &std::collections::BTreeMap<String, String>, wanted: &ExternalItem) -> Result<(), vs::SyncError> {
        match self.real() {
            Some(real) => real.check_writeback_create(settings, wanted),
            None => self.0.check_writeback_create(settings, wanted),
        }
    }

    fn probe<'a, 'b, 'c>(&'a self, ctx: &'b vs::ProbeContext) -> Later<'c, vs::ProbeResult>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        if self.0.provider == VaultProvider::Dashlane {
            DASHLANE_PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.0.probe(ctx)
    }

    fn pull<'a, 'b, 'c>(&'a self, req: &'b vs::PullRequest) -> Later<'c, Result<vs::PullBatch, vs::SyncError>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        Box::pin(async move {
            let mut batch = self.0.pull(req).await?;
            let listed = PROTON_LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(listed) = listed.filter(|_| self.0.provider == VaultProvider::ProtonPass) {
                batch.items.retain(|item| item.external_id.split_once(':').is_some_and(|(vault, _)| listed.contains(vault)));
                batch.vaults_listed = Some(listed);
            }
            Ok(batch)
        })
    }

    fn push<'a, 'b, 'c>(&'a self, req: &'b vs::PushRequest) -> Later<'c, Result<vs::PushOutcome, vs::SyncError>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        self.0.push(req)
    }

    fn jit_fetch<'a, 'b, 'c>(&'a self, req: &'b vs::JitFetchRequest) -> Later<'c, Result<Zeroizing<ExternalItem>, vs::SyncError>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        self.0.jit_fetch(req)
    }
}

/// Held by each test on a hub that drives the Proton Pass or the Dashlane
/// stand-in: one locks its manager for every other, one counts its pulls and
/// probes, and one bounds every call.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A stand-in that ran where the real adapter does not would pass what a
/// hub refuses.
#[test]
fn each_stand_in_runs_where_the_real_adapter_does() {
    let real = pill_vault_sync::ProviderRegistry::with_defaults();
    let made = adapters();
    for stand_in in [&made.bitwarden, &made.proton, &made.dashlane, &made.keeper, &made.onepassword, &made.apple] {
        let (ours, theirs) = (vs::VaultSyncAdapter::capabilities(stand_in), real.get(stand_in.provider).unwrap().capabilities());
        for locality in [SyncLocality::Hub, SyncLocality::MachinePool] {
            assert_eq!(ours.runs_at(locality), theirs.runs_at(locality), "{:?} at {locality:?}", stand_in.provider);
        }
    }
}

fn login(id: &str, label: &str, password: &str) -> ExternalItem {
    ExternalItem::new(id, label).with(|i| {
        i.kind = SecretKind::Password;
        i.username = "alice@example.com".into();
        i.password = password.into();
        i.urls = vec![format!("https://{}.com/login", label.to_lowercase())];
    })
}

/// Every case of a pull, on `keys.db` alone: new, unchanged, changed
/// upstream, changed here (owed), changed on both (a conflict, never
/// clobbered), the same change on both (settled), gone (tombstoned at once,
/// unusable) and back (restored), and let go after its grace.
#[test]
fn a_pull_reconciles_every_case_without_clobbering() {
    let dir = scratch("reconcile");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let src = source(SyncDirection::TwoWay);
    let first = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one"), login("b", "GitLab", "two")], true, false, 1_000).unwrap();
    assert_eq!((first.pulled, first.added), (2, 2));
    let a = keys.synced_name_of("vs_test", "a").unwrap();
    assert_eq!(a, "bw/github");
    let prov = keys.provenance(&a).unwrap();
    assert_eq!((prov.sync_state, prov.read_only, prov.synced_at), (SyncState::Synced, false, Some(1_000)));
    assert!(prov.synced_hash.as_deref().unwrap().starts_with("h1:"));
    // A second item of one name is told apart; a hand-kept name is never taken.
    let twin = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 1_100).unwrap();
    assert_eq!(twin.added, 1);
    assert!(keys.synced_name_of("vs_test", "c").unwrap().starts_with("bw/github-"));

    // Unchanged.
    let again = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 2_000).unwrap();
    assert_eq!((again.unchanged, again.changed, again.added), (3, 0, 0));

    // Changed upstream only: written over.
    let changed = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one-b"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 3_000).unwrap();
    assert_eq!(changed.changed, 1);
    let sealed = keys.try_secret_raw(&a).unwrap().unwrap().0;
    assert!(sealed.contains("one-b"));

    // Changed here only (a pending write-back): kept.
    let mut pending = keys.provenance(&a).unwrap();
    pending.sync_state = SyncState::Pending;
    keys.set_provenance(&a, &pending).unwrap();
    let local = r#"{"v":2,"kind":"password","username":"alice@example.com","password":"mine","urls":["https://github.com/login"]}"#;
    let typed = keys.secret_typed(&a).unwrap();
    keys.put_synced_secret(&a, local, 3_500, &typed, &pending).unwrap();
    keys.queue_writeback("vs_test", &a, "upsert", None, 3_500).unwrap();
    let kept = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one-b"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 4_000).unwrap();
    assert_eq!(kept.conflicts, 0);
    assert!(keys.try_secret_raw(&a).unwrap().unwrap().0.contains("mine"), "the local change is kept");
    assert_eq!(keys.provenance(&a).unwrap().sync_state, SyncState::Pending);

    // Changed on both sides: a conflict, the local value never clobbered.
    let conflict = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "theirs"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 5_000).unwrap();
    assert_eq!(conflict.conflicts, 1);
    assert_eq!(keys.provenance(&a).unwrap().sync_state, SyncState::Conflict);
    assert!(keys.try_secret_raw(&a).unwrap().unwrap().0.contains("mine"));
    assert_eq!(counts(&keys, "vs_test").1, 1);

    // The same change on both: settled, the write-back let go.
    let settled = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "mine"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 6_000).unwrap();
    assert_eq!((settled.conflicts, settled.unchanged), (0, 3));
    assert_eq!(keys.provenance(&a).unwrap().sync_state, SyncState::Synced);
    assert!(keys.writebacks("vs_test").is_empty());

    // Gone upstream (complete listing): tombstoned at once.
    let gone = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "mine"), login("c", "GitHub", "three")], true, false, 7_000).unwrap();
    assert_eq!(gone.tombstoned, 1);
    let b = keys.synced_name_of("vs_test", "b").unwrap();
    assert!(keys.provenance(&b).unwrap().tombstoned());
    assert_eq!(counts(&keys, "vs_test").0, 2, "a tombstoned item is no live item");
    // An incomplete listing tombstones nothing.
    let partial = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "mine")], false, false, 7_100).unwrap();
    assert_eq!(partial.tombstoned, 0);
    // Back within its grace: restored.
    let back = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "mine"), login("b", "GitLab", "two"), login("c", "GitHub", "three")], true, false, 8_000).unwrap();
    assert_eq!(back.restored, 1);
    assert!(!keys.provenance(&b).unwrap().tombstoned());
    // Gone again, and past the 7-day grace: let go.
    reconcile(&keys, &src, SALT, &[login("a", "GitHub", "mine"), login("c", "GitHub", "three")], true, false, 9_000).unwrap();
    let pruned = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "mine"), login("c", "GitHub", "three")], true, false, 9_000 + v::VAULT_TOMBSTONE_GRACE_MS).unwrap();
    assert_eq!(pruned.pruned, vec![b.clone()]);
    assert!(!keys.secret_kept(&b));
}

/// A scope narrows what is taken; a pull-only source's items are read
/// only; an item with nothing to keep is skipped; a login's TOTP key rides
/// with it, its code computed on the hub.
#[test]
fn a_pull_keeps_scope_read_only_and_a_logins_totp() {
    let dir = scratch("scope");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let mut src = source(SyncDirection::PullOnly);
    src.scope.allow_domains = vec!["github.com".into(), "gitlab.com".into()];
    src.scope.deny_domains = vec!["gitlab.com".into()];
    let mut with_totp = login("a", "GitHub", "one");
    with_totp.totp_uri = Some(format!("otpauth://totp/GitHub:alice?secret={SEED}&issuer=GitHub"));
    let outside = login("x", "Other", "pw").with(|i| i.urls = vec!["https://other.org".into()]);
    let empty = ExternalItem::new("e", "Note").with(|i| i.urls = vec!["https://notes.github.com".into()]);
    let done = reconcile(&keys, &src, SALT, &[with_totp, login("b", "GitLab", "two"), outside, empty], true, false, 1_000).unwrap();
    assert_eq!((done.added, done.skipped), (1, 3), "{done:?}");
    let name = keys.synced_name_of("vs_test", "a").unwrap();
    assert!(keys.provenance(&name).unwrap().read_only);
    let typed = keys.secret_typed(&name).unwrap();
    assert_eq!(typed.meta.as_ref().unwrap()["has_totp"], json!(true));
    assert_eq!(typed.meta.as_ref().unwrap()["domains"], json!(["github.com"]));
    let sealed = keys.try_secret_raw(&name).unwrap().unwrap().0;
    let (code, valid) = crate::vault::password_totp_code(&sealed, 1_700_000_000_000).unwrap();
    assert_eq!(code.len(), 6);
    assert!(valid <= 30);
    assert!(!typed.meta.unwrap().to_string().contains(SEED), "the seed is never metadata");
}

/// `Password` v1 and v2 payloads both read, a login's fields open one at a
/// time, and its TOTP code is the same one its key gives on its own.
#[test]
fn password_v1_and_v2_with_an_embedded_totp() {
    let v1 = crate::vault::parse(SecretKind::Password, r#"{"username":"me","password":"hunter2","url":"https://example.com"}"#, None, &[]).unwrap();
    assert!(v1.value.contains(r#""v":2"#), "kept as v2");
    assert_eq!(&*crate::vault::login_field(&v1.value, v::LoginField::Password, 0).unwrap(), "hunter2");
    assert_eq!(&*crate::vault::login_field(r#"{"v":1,"kind":"password","username":"me","password":"old","url":"https://example.com"}"#, v::LoginField::Password, 0).unwrap(), "old", "a v1 sealed login still opens");
    assert!(crate::vault::login_field(&v1.value, v::LoginField::Totp, 0).is_err(), "no TOTP key kept");
    let raw = json!({ "username": "me", "password": "pw", "urls": ["https://github.com", "api.github.com"], "totp_uri": format!("otpauth://totp/GitHub:me?secret={SEED}") }).to_string();
    let v2 = crate::vault::parse(SecretKind::Password, &raw, Some("GitHub"), &[]).unwrap();
    let meta = v2.typed.meta.clone().unwrap();
    assert_eq!(meta["urls"], json!(["https://github.com/", "https://api.github.com/"]));
    assert_eq!(meta["domains"], json!(["github.com"]));
    assert_eq!(meta["has_totp"], json!(true));
    let totp = crate::vault::parse(SecretKind::Totp, SEED, None, &[]).unwrap();
    let at = 1_700_000_000_000;
    assert_eq!(crate::vault::password_totp_code(&v2.value, at).unwrap(), crate::vault::totp_code(&totp.value, at).unwrap());
    assert_eq!(*crate::vault::login_field(&v2.value, v::LoginField::Totp, at).unwrap(), crate::vault::totp_code(&totp.value, at).unwrap().0);
    assert!(crate::vault::parse(SecretKind::Password, r#"{"password":"pw","totp_uri":"otpauth://hotp/x?secret=AAAA"}"#, None, &[]).is_err(), "a bad TOTP key is refused");
    assert!(crate::vault::parse(SecretKind::Password, r#"{"password":"pw","urls":["javascript:alert(1)"]}"#, None, &[]).is_err());
}

// ------------------------------------------------------------ on a hub

struct Hub {
    hub: crate::Hub,
    member: Actor,
    clock: std::sync::Arc<crate::ManualClock>,
    _dir: std::path::PathBuf,
}

impl Hub {
    async fn start(name: &str) -> Hub {
        Hub::start_with(name, None).await
    }

    /// Told `features` (`PILL_HUB_FEATURES`).
    async fn start_with(name: &str, features: Option<&str>) -> Hub {
        let dir = scratch(name);
        let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.master_key = Some(crate::keys::Kek::from_hex(&"02".repeat(32)).unwrap());
        config.features_override = features.map(str::to_owned);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        Hub { hub, clock, member: Actor::Member { member: owner }, _dir: dir }
    }

    async fn send(&self, actor: &Actor, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(actor.clone(), None, name, args, vec![]).await
    }

    async fn owner(&self, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.send(&self.member, name, args).await
    }

    async fn workspace(&self) -> Workspace {
        self.hub.way.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap()
    }

    async fn list(&self, args: Value) -> Value {
        self.list_as(&self.member, args).await
    }

    async fn list_as(&self, actor: &Actor, args: Value) -> Value {
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: Some(self.hub.way.as_ref()), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        crate::reads::read(&self.hub.way.record, &with, actor, "secrets.list", args).await.unwrap()
    }
}

/// The whole path on a hub, through the hub's own adapter (an in-memory
/// manager standing in for Bitwarden): connected by the owner alone, its
/// credential sealed and never in the record; synced, listed with its
/// provenance and narrowed; a login's TOTP code; a local change written
/// back; a conflict settled each way; an upstream delete tombstoned and
/// refused at once; disconnected with its items.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_source_syncs_writes_back_and_settles_without_a_value_in_the_record() {
    let adapter = adapters().bitwarden.clone();
    let h = Hub::start("hub-path").await;

    // Owner-only, before anything is read.
    let project = match h.owner("project.create", json!({ "name": "Trips" })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let thread = match h.owner("thread.create", json!({ "project": project, "title": "Log in" })).await.unwrap().output {
        Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    let agent = Actor::Thread { thread: thread.clone() };
    let refused = h.send(&agent, "vault.source_add", json!({ "provider": "bitwarden", "label": "Mine", "locality": "hub" })).await.expect_err("never a thread's");
    assert!(!format!("{refused:?}").is_empty());

    let added = h
        .owner("vault.source_add", json!({ "provider": "bitwarden", "label": "Bitwarden", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "credential": "bw-api-key-0123456789" }))
        .await
        .unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!("{:?}", added.output) };
    assert!(v::source_id_ok(&id), "{id}");
    let ws = h.workspace().await;
    let row = serde_json::to_string(&ws).unwrap();
    assert!(!row.contains("bw-api-key"), "no credential in the record: {row}");
    assert!(ws.vault_sources[0].has_credential);
    assert!(h.hub.way.keys.secret_kept(&v::source_secret_name(&id)));
    let listed = h.list(json!({})).await;
    assert!(!listed.to_string().contains("pill.vault_source."), "a source's key is never listed: {listed}");

    // Upstream has two logins; a pull keeps them.
    let opened = open_source(&h.hub.way.keys, &id).unwrap();
    assert_eq!(opened.credential.as_deref().map(|c| c.as_str()), Some("bw-api-key-0123456789"));
    let mut gh = login("a", "GitHub", "upstream-one");
    gh.totp_uri = Some(format!("otpauth://totp/GitHub:alice?secret={SEED}"));
    adapter.put_upstream(&opened.salt, gh);
    adapter.put_upstream(&opened.salt, login("b", "GitLab", "upstream-two"));
    let synced = h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    match synced.output {
        Output::VaultSynced { pulled, changed, error, .. } => assert_eq!((pulled, changed, error), (2, 2, None)),
        other => panic!("{other:?}"),
    }
    let ws = h.workspace().await;
    let status = &ws.vault_sources[0].status;
    assert_eq!(status.item_count, 2);
    assert!(status.last_pull_at.is_some() && status.last_error_code.is_none());
    let row = serde_json::to_string(&ws).unwrap();
    assert!(!row.contains("upstream-one") && !row.contains(SEED), "no value in the record");

    // Listed with provenance, narrowed by domain, query, source and kind.
    let listed = h.list(json!({ "domain": "gist.github.com" })).await;
    let entries = listed["secrets"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{listed}");
    assert_eq!(entries[0]["name"], json!("bw/github"));
    assert_eq!(entries[0]["source_id"], json!(id));
    assert_eq!(entries[0]["provider"], json!("bitwarden"));
    assert_eq!(entries[0]["sync_state"], json!("synced"));
    assert_eq!(entries[0]["read_only"], json!(false));
    assert!(!listed.to_string().contains("upstream-one"));
    assert_eq!(h.list(json!({ "source_id": id, "limit": 1 })).await["next_cursor"], json!("bw/github"));
    assert_eq!(h.list(json!({ "query": "gitlab" })).await["secrets"].as_array().unwrap().len(), 1);

    // A login's own TOTP key gives its code: to the owner.
    let code = h.owner("secret.totp_code", json!({ "name": "bw/github" })).await.unwrap();
    assert!(matches!(code.output, Output::TotpCode { ref code, .. } if code.len() == 6), "{:?}", code.output);
    // A thread reaching it is refused its code without a grant (a second
    // factor is granted as the login is, VS-1 P1-3), and given it on one.
    let refused = h.send(&agent, "secret.totp_code", json!({ "name": "bw/github" })).await.expect_err("no grant");
    assert!(format!("{refused:?}").contains("approved ask"), "{refused:?}");
    h.owner("secret.set_policy", json!({ "secret": "bw/github", "projects": { project.as_str(): { "mode": "blanket" } } })).await.unwrap();
    let granted = h.send(&agent, "secret.totp_code", json!({ "name": "bw/github" })).await.unwrap();
    assert!(matches!(granted.output, Output::TotpCode { ref code, .. } if code.len() == 6), "{:?}", granted.output);
    h.owner("secret.set_policy", json!({ "secret": "bw/github" })).await.unwrap();

    // A name in a manager's namespace is never kept by hand.
    let refused = h.owner("secret.save", json!({ "name": "bw/new-one", "kind": "password", "value": "{\"password\":\"x\"}" })).await.expect_err("namespace");
    assert!(format!("{refused:?}").contains("namespace"), "{refused:?}");

    // A local change of a synced login is owed, then written back.
    let local = json!({ "username": "alice@example.com", "password": "local-change", "urls": ["https://gitlab.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": "bw/gitlab", "kind": "password", "value": local, "replace": true })).await.unwrap();
    assert_eq!(h.hub.way.keys.provenance("bw/gitlab").unwrap().sync_state, SyncState::Pending);
    assert_eq!(h.workspace().await.vault_sources[0].status.pending_writebacks, 1);
    let pushed = h.owner("vault.source_sync", json!({ "id": id, "mode": "push" })).await.unwrap();
    assert!(matches!(pushed.output, Output::VaultSynced { pushed: 1, .. }), "{:?}", pushed.output);
    assert_eq!(adapter.vault.lock().unwrap().items["b"].password, "local-change");
    assert_eq!(h.hub.way.keys.provenance("bw/gitlab").unwrap().sync_state, SyncState::Synced);
    assert_eq!(h.workspace().await.vault_sources[0].status.pending_writebacks, 0);

    // Changed on both sides: a conflict, settled by keeping upstream's.
    let local = json!({ "username": "alice@example.com", "password": "local-two", "urls": ["https://gitlab.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": "bw/gitlab", "kind": "password", "value": local, "replace": true })).await.unwrap();
    adapter.put_upstream(&opened.salt, login("b", "GitLab", "upstream-three"));
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    assert_eq!(h.hub.way.keys.provenance("bw/gitlab").unwrap().sync_state, SyncState::Conflict);
    assert_eq!(h.workspace().await.vault_sources[0].status.conflict_count, 1);
    // A push leaves a conflict alone: upstream is never written over.
    h.owner("vault.source_sync", json!({ "id": id, "mode": "push" })).await.unwrap();
    assert_eq!(adapter.vault.lock().unwrap().items["b"].password, "upstream-three");
    h.owner("vault.conflict_resolve", json!({ "name": "bw/gitlab", "resolution": "keep_upstream" })).await.unwrap();
    assert!(h.hub.way.keys.try_secret_raw("bw/gitlab").unwrap().unwrap().0.contains("upstream-three"));
    assert_eq!(h.hub.way.keys.provenance("bw/gitlab").unwrap().sync_state, SyncState::Synced);

    // Again, settled by pushing the local one over it.
    let local = json!({ "username": "alice@example.com", "password": "local-wins", "urls": ["https://gitlab.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": "bw/gitlab", "kind": "password", "value": local, "replace": true })).await.unwrap();
    adapter.put_upstream(&opened.salt, login("b", "GitLab", "upstream-four"));
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    assert_eq!(h.hub.way.keys.provenance("bw/gitlab").unwrap().sync_state, SyncState::Conflict);
    h.owner("vault.conflict_resolve", json!({ "name": "bw/gitlab", "resolution": "push_local" })).await.unwrap();
    assert_eq!(adapter.vault.lock().unwrap().items["b"].password, "local-wins");
    assert_eq!(h.hub.way.keys.provenance("bw/gitlab").unwrap().sync_state, SyncState::Synced);

    // Deleted upstream: tombstoned, refused at once, hidden from threads.
    adapter.remove_upstream("a");
    let synced = h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    assert!(matches!(synced.output, Output::VaultSynced { tombstoned: 1, .. }), "{:?}", synced.output);
    let refused = h.owner("secret.totp_code", json!({ "name": "bw/github" })).await.expect_err("tombstoned");
    assert!(format!("{refused:?}").contains("no TOTP key"), "{refused:?}");
    let seen = h.list_as(&agent, json!({})).await;
    assert!(!seen.to_string().contains("bw/github"), "a thread is never told of a tombstoned item: {seen}");
    assert_eq!(h.list(json!({ "source_id": id })).await["secrets"][0]["sync_state"], json!("tombstoned"));

    // A login fill of a thread with no grant is refused before any machine.
    let refused = h.send(&agent, "secret.login_fill", json!({ "login": "bw/gitlab", "field": "password", "target": "T1" })).await.expect_err("no grant");
    assert!(format!("{refused:?}").contains("approved ask") || format!("{refused:?}").contains("reaches"), "{refused:?}");

    // Disconnected: its items and key go.
    let gone = h.owner("vault.source_delete", json!({ "id": id })).await.unwrap();
    assert!(matches!(gone.output, Output::VaultSourceDeleted { items_dropped: 2, .. }), "{:?}", gone.output);
    assert!(!h.hub.way.keys.secret_kept("bw/gitlab") && !h.hub.way.keys.secret_kept(&v::source_secret_name(&id)));
    assert!(h.workspace().await.vault_sources.is_empty());
}

/// A machine-pool source whose machines are all away: its due pull waits,
/// owed the moment one comes back (`due_when_online`), counted as missed,
/// never run on a cloud sandbox or on the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_all_away_owes_its_pull_until_a_machine_comes_back() {
    let h = Hub::start("pool-away").await;
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ef".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let added = h
        .owner("vault.source_add", json!({ "provider": "keepassxc", "label": "KeePassXC", "locality": "machine_pool", "machine_pool": [node], "schedule": { "every": "6h" }, "credential": "db-pass" }))
        .await
        .unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    // KeePassXC runs on a machine, never the hub.
    let refused = h.owner("vault.source_add", json!({ "provider": "keepassxc", "label": "On the hub", "locality": "hub" })).await.expect_err("machine only");
    assert!(format!("{refused:?}").contains("machine"), "{refused:?}");
    // Due at once (never pulled): the tick finds every machine away.
    h.hub.way.vault_sync_tick().await;
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert!(status.due_when_online, "{status:?}");
    assert_eq!(status.missed_pulls, 1);
    assert!(status.pull_behind_since.is_some());
    assert_eq!(status.last_error_code.as_deref(), Some("machine_away"));
    // Owed, not missed again, until another slot passes.
    h.hub.way.vault_sync_tick().await;
    assert_eq!(h.workspace().await.vault_sources[0].status.missed_pulls, 1);
    // The owner's own sync says the same, never on another place.
    let synced = h.owner("vault.source_sync", json!({ "id": id })).await.unwrap();
    assert!(matches!(synced.output, Output::VaultSynced { error: Some(ref e), .. } if e == "machine_away"), "{:?}", synced.output);
}


/// VS-1 P2-3: a provider's revision moved with nothing Pill keeps changed
/// is adopted (so the next write-back is checked against it); an item
/// edited here and deleted there is a conflict, never a silent drop; and a
/// complete pull missing most of a large source's items tombstones none
/// unless the owner says it may.
#[test]
fn revisions_are_adopted_edits_meet_deletes_as_conflicts_and_mass_deletes_are_held() {
    let dir = scratch("conflicts");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let src = source(SyncDirection::TwoWay);
    let rev = |item: ExternalItem, revision: &str| item.with(|i| i.external_hash = revision.into());
    reconcile(&keys, &src, SALT, &[rev(login("a", "GitHub", "one"), "r1"), login("b", "GitLab", "two")], true, false, 1_000).unwrap();
    let a = keys.synced_name_of("vs_test", "a").unwrap();
    assert_eq!(keys.provenance(&a).unwrap().external_hash.as_deref(), Some("r1"));
    let same = reconcile(&keys, &src, SALT, &[rev(login("a", "GitHub", "one"), "r2"), login("b", "GitLab", "two")], true, false, 2_000).unwrap();
    assert_eq!(same.unchanged, 2);
    assert_eq!(keys.provenance(&a).unwrap().external_hash.as_deref(), Some("r2"), "the new revision is adopted");
    // Edited here, deleted there.
    let b = keys.synced_name_of("vs_test", "b").unwrap();
    let mut pending = keys.provenance(&b).unwrap();
    pending.sync_state = SyncState::Pending;
    keys.set_provenance(&b, &pending).unwrap();
    keys.queue_writeback("vs_test", &b, "upsert", None, 2_500).unwrap();
    let gone = reconcile(&keys, &src, SALT, &[rev(login("a", "GitHub", "one"), "r2")], true, false, 3_000).unwrap();
    assert_eq!((gone.conflicts, gone.tombstoned), (1, 0));
    let prov = keys.provenance(&b).unwrap();
    assert_eq!(prov.sync_state, SyncState::Conflict);
    assert!(prov.external_hash.is_none() && !prov.tombstoned(), "a conflict with an upstream delete, the local edit kept");
    // A large source, nearly all missing at once: held.
    let many: Vec<ExternalItem> = (0..30).map(|n| login(&format!("m{n}"), &format!("Site {n}"), "pw")).collect();
    let mut big = source(SyncDirection::PullOnly);
    big.id = "vs_big".into();
    reconcile(&keys, &big, SALT, &many, true, false, 4_000).unwrap();
    let held = reconcile(&keys, &big, SALT, &many[..2], true, false, 5_000).unwrap();
    assert!(held.guarded && held.tombstoned == 0, "{held:?}");
    assert_eq!(counts(&keys, "vs_big").0, 30);
    let asked = reconcile(&keys, &big, SALT, &many[..2], true, true, 6_000).unwrap();
    assert_eq!((asked.guarded, asked.tombstoned), (false, 28), "the owner's word lifts it");
}

/// VS-1 P2-4: a write-back names the fields changed since the last sync
/// alone; with none kept, every one.
#[test]
fn a_writeback_names_only_the_fields_changed() {
    let item = login("a", "GitHub", "one");
    let kept = field_hashes(SALT, &item);
    assert!(changed_fields(SALT, &item, Some(&kept)).is_empty());
    let changed = item.clone().with(|i| i.password = "two".into());
    assert_eq!(changed_fields(SALT, &changed, Some(&kept)).into_iter().collect::<Vec<_>>(), vec![v::ItemField::Password]);
    let reordered = item.clone().with(|i| i.urls = vec!["https://GitHub.com/login".into()]);
    assert!(changed_fields(SALT, &reordered, Some(&kept)).is_empty(), "the same urls normalized are no change");
    assert_eq!(changed_fields(SALT, &item, None).len(), v::ItemField::ALL.len());
    assert!(!kept.contains("one"), "no value in the fingerprints");
}

/// VS-1 P2-1: a v1 login (one `url`, no `urls`) has its origin, and a
/// policy's narrowing keeps out what it does not name.
#[test]
fn a_v1_logins_origin_and_a_policys_narrowing() {
    let v1 = json!({ "username": "me", "url": "https://example.com" });
    assert_eq!(crate::vault::login_origins(Some(&v1), &[]), vec!["https://example.com".to_owned()]);
    let v2 = json!({ "urls": ["https://accounts.example.com/", "http://plain.example.com/", "https://www.example.com/"] });
    assert_eq!(crate::vault::login_origins(Some(&v2), &[]), vec!["https://accounts.example.com".to_owned(), "https://www.example.com".to_owned()], "an http url is never one");
    assert_eq!(crate::vault::login_origins(Some(&v2), &["accounts.example.com".to_owned()]), vec!["https://accounts.example.com".to_owned()]);
    assert!(crate::vault::login_origins(None, &[]).is_empty());
}

/// VS-1 P1-2: a source whose runs fail backs off instead of running every
/// minute, and one failing on what only the owner can mend halts until he
/// changes it or syncs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_source_backs_off_and_a_refused_credential_halts() {
    let _one = ONE_AT_A_TIME.lock().await;
    let proton = adapters().proton.clone();
    let h = Hub::start("backoff").await;
    let added = h.owner("vault.source_add", json!({ "provider": "proton_pass", "label": "Proton", "locality": "hub", "schedule": { "every": "6h" }, "credential": "pat-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    proton.vault.lock().unwrap().fail_with = Some(pill_vault_sync::SyncError::Locked);
    let pulls = || proton.vault.lock().unwrap().pulls;
    let before = pulls();
    // Due at once: one run, which fails and backs off.
    h.hub.way.vault_sync_tick().await;
    let status = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().status.clone();
    assert_eq!((status.consecutive_failures, status.halted, status.last_error_code.as_deref()), (1, false, Some("provider_locked")), "{status:?}");
    assert!(status.next_pull_at.unwrap() > 1_900_000_000_000, "put off by its backoff");
    assert_eq!(pulls(), before, "the locked manager refused before counting a pull");
    // The next tick does not run it again.
    h.hub.way.vault_sync_tick().await;
    let again = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().status.clone();
    assert_eq!(again, status, "no run, nothing written, on the next tick");
    // A refused credential halts it.
    proton.vault.lock().unwrap().fail_with = Some(pill_vault_sync::SyncError::BadCredential);
    let synced = h.owner("vault.source_sync", json!({ "id": id })).await.unwrap();
    assert!(matches!(synced.output, Output::VaultSynced { error: Some(ref e), .. } if e == "bad_credential"), "{:?}", synced.output);
    let status = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().status.clone();
    assert!(status.halted && status.consecutive_failures == 2, "{status:?}");
    // The owner mends it: halt and failures cleared, due again.
    proton.vault.lock().unwrap().fail_with = None;
    h.owner("vault.source_update", json!({ "id": id, "credential": "pat-new-0123456789" })).await.unwrap();
    let status = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().status.clone();
    assert!(!status.halted && status.consecutive_failures == 0, "{status:?}");
    h.hub.way.vault_sync_tick().await;
    let status = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().status.clone();
    assert!(status.last_pull_at.is_some() && status.last_error_code.is_none(), "{status:?}");
}


/// VS-1R R2-1: an item edited here and deleted upstream stays a conflict
/// on every later pull, its local edit still owed, never tombstoned.
#[test]
fn an_edit_versus_delete_conflict_stays_one_across_pulls() {
    let dir = scratch("sticky-conflict");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let src = source(SyncDirection::TwoWay);
    reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one"), login("b", "GitLab", "two")], true, false, 1_000).unwrap();
    let b = keys.synced_name_of("vs_test", "b").unwrap();
    let mut pending = keys.provenance(&b).unwrap();
    pending.sync_state = SyncState::Pending;
    keys.set_provenance(&b, &pending).unwrap();
    keys.queue_writeback("vs_test", &b, "upsert", None, 1_500).unwrap();
    for at in [2_000, 3_000, 4_000] {
        let done = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one")], true, false, at).unwrap();
        assert_eq!(done.tombstoned, 0, "pull at {at}");
        let prov = keys.provenance(&b).unwrap();
        assert_eq!(prov.sync_state, SyncState::Conflict, "pull at {at}");
        assert!(prov.external_hash.is_none() && !prov.tombstoned());
        assert!(keys.writeback_of("vs_test", &b).is_some(), "its edit still owed at {at}");
    }
    // An ordinary conflict deleted upstream later stays one too.
    let a = keys.synced_name_of("vs_test", "a").unwrap();
    let mut conflict = keys.provenance(&a).unwrap();
    conflict.sync_state = SyncState::Conflict;
    keys.set_provenance(&a, &conflict).unwrap();
    for at in [5_000, 6_000] {
        reconcile(&keys, &src, SALT, &[], true, false, at).unwrap();
        let prov = keys.provenance(&a).unwrap();
        assert_eq!((prov.sync_state, prov.external_hash.is_none(), prov.tombstoned()), (SyncState::Conflict, true, false), "pull at {at}");
    }
}

/// VS-1R R2-3: backoff runs from the last failure, never from the next
/// slot, and a pool that goes away clears a stale failure count, so the
/// pull owed on its return runs.
#[test]
fn backoff_runs_from_the_failure_and_never_holds_back_a_return() {
    const MIN: Millis = 60 * 1000;
    let now = 1_900_000_000_000;
    let failed = VaultSourceStatus { consecutive_failures: 1, last_error_at: Some(now - 2 * MIN), next_pull_at: Some(now + 6 * 60 * MIN), ..Default::default() };
    assert!(backing_off(&failed, now), "within 5 minutes of its failure");
    let later = VaultSourceStatus { last_error_at: Some(now - 10 * MIN), ..failed.clone() };
    assert!(!backing_off(&later, now), "past its backoff, whatever its next slot");
    let owed = VaultSourceStatus { due_when_online: true, ..later };
    assert!(pull_due(&owed, now), "owed on return once the backoff passed");
    assert!(!pull_due(&VaultSourceStatus { due_when_online: true, ..failed }, now));
    // A write-back that timed out waits that many attempts' backoff.
    let timed = VaultSourceStatus { last_error_code: Some("timed_out".into()), last_error_at: Some(now - MIN), ..Default::default() };
    assert!(!push_due(&timed, &[(1, 0)], 0, now));
    assert!(push_due(&timed, &[(1, 0)], 0, now + 5 * MIN));
    assert!(!push_due(&timed, &[(2, 0)], 0, now + 5 * MIN), "two attempts: 15 minutes");
    assert!(!push_due(&VaultSourceStatus::default(), &[], 0, now), "nothing owed");
    assert!(push_due(&VaultSourceStatus::default(), &[(0, 0)], 0, now));
}

/// VS-1R R2-3 on a hub: a source that failed, whose pool is away at its
/// slot, is owed its pull with its failures cleared (so it runs the
/// moment a machine is back, not at its next slot).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_away_clears_a_stale_backoff_for_its_return() {
    let h = Hub::start("wake-after-failure").await;
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ab".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let added = h.owner("vault.source_add", json!({ "provider": "keepassxc", "label": "KeePassXC", "locality": "machine_pool", "machine_pool": [node], "schedule": { "every": "6h" } })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let now = h.hub.way.clock.now();
    let failed = VaultSourceStatus { consecutive_failures: 2, last_error_code: Some("provider_locked".into()), last_error_at: Some(now - 60 * 60 * 1000), next_pull_at: Some(now - 1), ..Default::default() };
    h.hub.way.record.hub("seed-status", Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.clone(), status: failed, if_locality: None })).await.unwrap();
    h.hub.way.vault_sync_tick().await;
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert!(status.due_when_online && status.consecutive_failures == 0, "{status:?}");
    assert!(pull_due(&status, now + 1), "owed the moment a machine is back");
}

/// A hub-only manager is never kept on a machine pool, added or moved
/// there; one kept so from before is refused its pull, its write-back and
/// its live fetch before its credential leaves the hub, and can still be
/// changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_only_manager_never_syncs_on_a_machine() {
    adapters();
    let h = Hub::start("hub-only").await;
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "cd".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let refused = h.owner("vault.source_add", json!({ "provider": "keeper", "label": "Keeper", "locality": "machine_pool", "machine_pool": [node] })).await.expect_err("hub only");
    assert!(format!("{refused:?}").contains("`locality: hub`"), "{refused:?}");
    assert!(h.workspace().await.vault_sources.is_empty());

    let added = h.owner("vault.source_add", json!({ "provider": "keeper", "label": "Keeper", "locality": "hub", "schedule": { "every": "manual" }, "credential": "ksm-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let refused = h.owner("vault.source_update", json!({ "id": id, "locality": "machine_pool", "machine_pool": [node] })).await.expect_err("nor moved there");
    assert!(format!("{refused:?}").contains("`locality: hub`"), "{refused:?}");
    assert_eq!(h.workspace().await.vault_sources[0].locality, SyncLocality::Hub);

    // Kept so from before it was refused: past the hub's own check.
    let moved = v::VaultSourceUpdate { id: id.clone(), locality: Some(SyncLocality::MachinePool), machine_pool: Some(vec![NodeId::parse(&node).unwrap()]), ..Default::default() };
    h.hub.way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceUpdate(moved))).await.unwrap();
    let source = h.workspace().await.vault_sources[0].clone();
    assert_eq!(source.locality, SyncLocality::MachinePool);
    let opened = open_source(&h.hub.way.keys, &id).unwrap();
    // `machine_away` would say it went looking for the machine.
    assert_eq!(h.hub.way.pull_items(&source, &opened).await.err(), Some(NotRun::new("provider_unavailable")));
    let push = Push { op: WritebackOp::Upsert, item: login("k1", "Bank", "local"), base: None, changed: Default::default() };
    assert_eq!(h.hub.way.push_to_machine(&source, &opened, &None, push).await.err(), Some(NotRun::new("provider_unavailable")));
    let prov = crate::keys::synced::Provenance { source_id: id.clone(), external_id: "k1".into(), ..Default::default() };
    assert_eq!(h.hub.way.jit_fetch_item(&source, &prov).await.err(), Some(NotRun::new("provider_unavailable")), "nor a live fetch (VS-1R3 X2)");
    h.owner("vault.source_update", json!({ "id": id, "label": "Work" })).await.expect("still renamed");
    h.owner("vault.source_update", json!({ "id": id, "locality": "hub" })).await.expect("and moved back");
}

/// A hub-only source kept on a machine pool from before that was refused,
/// with an edit owed: halted at its first run for what it is, its machine
/// away or not, its key never opened and no try of the edit spent, so the
/// edit goes once the owner moves it to the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_misplaced_source_halts_and_spends_no_try_of_what_it_owes() {
    adapters();
    let h = Hub::start("misplaced").await;
    let way = &h.hub.way;
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ac".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let added = h.owner("vault.source_add", json!({ "provider": "keeper", "label": "Keeper", "locality": "hub", "direction": "two_way", "schedule": { "every": "6h" }, "credential": "ksm-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let opened = open_source(&way.keys, &id).unwrap();
    let source = h.workspace().await.vault_sources[0].clone();
    reconcile(&way.keys, &source, &opened.salt, &[login("k1", "Bank", "upstream")], true, false, way.clock.now()).unwrap();
    let name = way.keys.synced_name_of(&id, "k1").unwrap();
    let local = json!({ "username": "alice@example.com", "password": "local", "urls": ["https://bank.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": name, "kind": "password", "value": local, "replace": true })).await.unwrap();
    // Past the hub's own check, as one kept from before it.
    let moved = v::VaultSourceUpdate { id: id.clone(), locality: Some(SyncLocality::MachinePool), machine_pool: Some(vec![NodeId::parse(&node).unwrap()]), ..Default::default() };
    way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceUpdate(moved))).await.unwrap();
    // Opening it would say `source_key_missing`.
    let sealed = way.keys.try_secret_raw(&v::source_secret_name(&id)).unwrap().unwrap().0;
    assert!(way.keys.drop_secret(&v::source_secret_name(&id)).unwrap());

    for tick in 1..=WRITEBACK_TRIES_MOST + 1 {
        way.vault_sync_tick().await;
        let status = h.workspace().await.vault_sources[0].status.clone();
        assert_eq!((status.halted, status.last_error_code.as_deref(), status.consecutive_failures), (true, Some(LOCALITY_MISMATCH), 1), "tick {tick}: {status:?}");
        assert!(!status.due_when_online && status.missed_pulls == 0, "it waits for no machine: {status:?}");
    }
    let misplaced = h.workspace().await.vault_sources[0].clone();
    for mode in ["push", "both"] {
        let asked = h.owner("vault.source_sync", json!({ "id": id, "mode": mode })).await.unwrap();
        assert!(matches!(asked.output, Output::VaultSynced { error: Some(ref e), .. } if e == LOCALITY_MISMATCH), "{:?}", asked.output);
    }
    let owed = || way.keys.writebacks(&id).iter().map(|queued| (queued.name.clone(), queued.attempts, queued.last_error.clone())).collect::<Vec<_>>();
    assert_eq!(owed(), [(name.clone(), 0, None)], "still owed, no try spent");
    assert_eq!(way.keys.provenance(&name).unwrap().sync_state, SyncState::Pending);

    // Moved to the hub: it runs again, its edit due.
    way.keys.put_secret(&v::source_secret_name(&id), &sealed, way.clock.now()).unwrap();
    h.owner("vault.source_update", json!({ "id": id, "locality": "hub" })).await.unwrap();
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert!(!status.halted && push_due(&status, &[(0, 0)], 0, way.clock.now()), "{status:?}");
    // A tick that read it before the move does not halt it again.
    let report = way.run_source(&misplaced, v::SyncRunMode::Both, Asked::Owner { allow_mass: false }, None).await;
    assert_eq!(report.error.as_deref(), Some(LOCALITY_MISMATCH));
    assert_eq!(h.workspace().await.vault_sources[0].status, status, "the move stands");
    assert_eq!(owed(), [(name, 0, None)]);

    // Moved back, on another schedule: halted by the source as it is kept
    // now, not by a reading from before (every 6 hours, on the hub).
    let before = h.workspace().await.vault_sources[0].clone();
    let back = v::VaultSourceUpdate { id: id.clone(), locality: Some(SyncLocality::MachinePool), machine_pool: Some(vec![NodeId::parse(&node).unwrap()]), schedule: Some(v::SyncSchedule::Manual), ..Default::default() };
    way.apply_now(Envelope::new("moved-back", h.member.clone(), Command::VaultSourceUpdate(back))).await.unwrap();
    way.note_misplaced(&before).await;
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert_eq!((status.halted, status.last_error_code.as_deref(), status.next_pull_at), (true, Some(LOCALITY_MISMATCH), None), "{status:?}");
}

/// The owner's move landing between the reading a halt is judged on and its
/// write stands: the source is not halted for where it no longer syncs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_landing_as_a_misplaced_source_is_halted_stands() {
    adapters();
    let h = Hub::start("misplaced-race").await;
    let way = &h.hub.way;
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ad".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let added = h.owner("vault.source_add", json!({ "provider": "keeper", "label": "Keeper", "locality": "hub", "schedule": { "every": "6h" }, "credential": "ksm-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    // Past the hub's own check, as one kept from before it.
    let away = v::VaultSourceUpdate { id: id.clone(), locality: Some(SyncLocality::MachinePool), machine_pool: Some(vec![NodeId::parse(&node).unwrap()]), ..Default::default() };
    way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceUpdate(away))).await.unwrap();

    let halt = |kept: &VaultSource, status: &mut VaultSourceStatus| {
        assert!(misplaced(kept.provider, kept.locality));
        failed(status, kept, LOCALITY_MISMATCH, true, way.clock.now());
        true
    };
    way.note_kept(&id, |kept, status| {
        let halted = halt(kept, status);
        let home = v::VaultSourceUpdate { id: id.clone(), locality: Some(SyncLocality::Hub), ..Default::default() };
        let home = Envelope::new("moved-meanwhile", h.member.clone(), Command::VaultSourceUpdate(home));
        tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(way.apply_now(home))).unwrap();
        halted
    })
    .await;
    let source = h.workspace().await.vault_sources[0].clone();
    assert_eq!(source.locality, SyncLocality::Hub);
    assert!(!source.status.halted && source.status.last_error_code.is_none(), "{:?}", source.status);

    // With no move meanwhile, the same halt is kept.
    let away = v::VaultSourceUpdate { id: id.clone(), locality: Some(SyncLocality::MachinePool), ..Default::default() };
    way.apply_now(Envelope::new("moved-back", h.member.clone(), Command::VaultSourceUpdate(away))).await.unwrap();
    way.note_kept(&id, halt).await;
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert_eq!((status.halted, status.last_error_code.as_deref()), (true, Some(LOCALITY_MISMATCH)), "{status:?}");
}

/// VS-1R R2-4: a manual source that fails is never retried unattended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_manual_source_is_never_retried_on_its_own() {
    let keeper = adapters().keeper.clone();
    let h = Hub::start("manual-no-retry").await;
    let added = h.owner("vault.source_add", json!({ "provider": "keeper", "label": "Keeper", "locality": "hub", "schedule": { "every": "manual" }, "credential": "ksm-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    keeper.vault.lock().unwrap().fail_with = Some(pill_vault_sync::SyncError::Locked);
    h.owner("vault.source_sync", json!({ "id": id })).await.unwrap();
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert_eq!((status.consecutive_failures, status.next_pull_at), (1, None), "{status:?}");
    assert!(!pull_due(&status, h.hub.way.clock.now() + 365 * 24 * 60 * 60 * 1000), "never due on its own");
    h.hub.way.vault_sync_tick().await;
    assert_eq!(h.workspace().await.vault_sources[0].status, status, "the tick leaves it alone");
}

/// VS-1R R2-2: a write-back that times out is counted and backed off, its
/// error told in the source's status, never resent on the next tick.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_that_times_out_is_counted_and_backed_off() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dashlane = adapters().dashlane.clone();
    let h = Hub::start_with("push-timeout", Some(DASHLANE_FEATURE)).await;
    let added = h.owner("vault.source_add", json!({ "provider": "dashlane", "label": "Dashlane", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "credential": "dcli-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let opened = open_source(&h.hub.way.keys, &id).unwrap();
    dashlane.put_upstream(&opened.salt, login("d1", "Bank", "upstream"));
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    let local = json!({ "username": "alice@example.com", "password": "local", "urls": ["https://bank.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": "dl/bank", "kind": "password", "value": local, "replace": true })).await.unwrap();
    set_hub_adapter_wait_for_tests(300);
    dashlane.vault.lock().unwrap().push_delay = Some(std::time::Duration::from_secs(3));
    let pushed = h.owner("vault.source_sync", json!({ "id": id, "mode": "push" })).await.unwrap();
    assert!(matches!(pushed.output, Output::VaultSynced { error: Some(ref e), .. } if e == "timed_out"), "{:?}", pushed.output);
    let owed = h.hub.way.keys.writebacks(&id);
    assert_eq!((owed.len(), owed[0].attempts, owed[0].last_error.as_deref()), (1, 1, Some("timed_out")));
    let status = h.workspace().await.vault_sources[0].status.clone();
    assert_eq!(status.last_error_code.as_deref(), Some("timed_out"), "{status:?}");
    assert!(!push_due(&status, &[(1, 0)], 0, h.hub.way.clock.now()), "backed off");
    h.hub.way.vault_sync_tick().await;
    assert_eq!(h.hub.way.keys.writebacks(&id)[0].attempts, 1, "never resent on the next tick");
    dashlane.vault.lock().unwrap().push_delay = None;
    set_hub_adapter_wait_for_tests(0);
}

/// VS-1R: an item kept when its source was disconnected (`keep_items`) is
/// the owner's own: editable by hand again, no longer a synced item.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_kept_from_a_disconnected_source_is_editable_again() {
    let onepassword = adapters().onepassword.clone();
    let h = Hub::start("keep-items").await;
    let added = h.owner("vault.source_add", json!({ "provider": "onepassword", "label": "1Password", "locality": "hub", "schedule": { "every": "manual" }, "credential": "ops-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let opened = open_source(&h.hub.way.keys, &id).unwrap();
    onepassword.put_upstream(&opened.salt, login("o1", "Mail", "upstream"));
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    let name = h.hub.way.keys.synced_name_of(&id, "o1").unwrap();
    // Pull only: refused while synced.
    let refused = h.owner("secret.save", json!({ "name": name, "kind": "password", "value": "{\"password\":\"mine-0123\"}", "replace": true })).await.expect_err("pull only");
    assert!(format!("{refused:?}").contains("pull only"), "{refused:?}");
    h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    assert!(h.hub.way.keys.provenance(&name).is_none(), "no longer synced");
    h.owner("secret.save", json!({ "name": name, "kind": "password", "value": "{\"password\":\"mine-0123\"}", "replace": true })).await.expect("editable by hand");
    assert!(h.hub.way.keys.try_secret_raw(&name).unwrap().unwrap().0.contains("mine-0123"));
    // A new name in the namespace is still never kept by hand.
    let refused = h.owner("secret.save", json!({ "name": "1p/brand-new", "kind": "password", "value": "{\"password\":\"x-0123\"}" })).await.expect_err("namespace");
    assert!(format!("{refused:?}").contains("namespace"), "{refused:?}");
}


/// VS-1R P2-1: a machine's `timed_out` is the hub's timeout (counted,
/// backed off, told), never a provider's error; and P2-3: the shared
/// runner scrubs exactly what the hub never passes on.
#[test]
fn a_machines_timeout_is_a_timeout_and_the_runner_scrubs_the_master_key() {
    assert_eq!(NotRun::said(Some("timed_out"), None).status_code(), "timed_out");
    assert_eq!(NotRun::said(Some("provider_locked"), None).status_code(), "provider_locked");
    assert_eq!(NotRun::said(None, None).status_code(), "provider_error");
    // VS-1R3 X4: a refusal's fixed detail is what the status tells, and one
    // that cannot change by trying again is told so.
    let refused = NotRun::said(Some("invalid"), Some("op_edit_unsafe_passkeys"));
    assert_eq!((refused.0, refused.status_code().as_str(), refused.permanent()), ("invalid", "op_edit_unsafe_passkeys", true));
    assert!(!NotRun::said(Some("provider_locked"), Some("whatever")).permanent());
    assert_eq!(pill_vault_sync::cli::PILL_SECRET_ENV, crate::keys::kek::SECRET_ENV);
    let runner = pill_vault_sync::cli::SystemCommandRunner::default();
    for name in crate::keys::kek::SECRET_ENV {
        assert!(runner.env_remove.iter().any(|kept| kept == name), "{name}");
    }
}

/// VS-1R P2-4: a login deleted upstream while edited here is kept as a
/// conflict (its value and its owed write-back), but filled and read for
/// no one until the owner settles it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_deleted_upstream_while_edited_is_used_by_no_one() {
    let onepassword = adapters().onepassword.clone();
    let h = Hub::start("upstream-deleted-conflict").await;
    let added = h.owner("vault.source_add", json!({ "provider": "onepassword", "label": "1Password", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" } })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let opened = open_source(&h.hub.way.keys, &id).unwrap();
    let mut bank = login("a1", "Bank", "upstream");
    bank.totp_uri = Some(format!("otpauth://totp/Bank:alice?secret={SEED}"));
    onepassword.put_upstream(&opened.salt, bank);
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    assert!(h.owner("secret.totp_code", json!({ "name": "1p/bank" })).await.is_ok(), "live: its code is read");
    let local = json!({ "username": "alice@example.com", "password": "local-edit", "urls": ["https://bank.com/login"], "totp_uri": format!("otpauth://totp/Bank:alice?secret={SEED}") }).to_string();
    h.owner("secret.save", json!({ "name": "1p/bank", "kind": "password", "value": local, "replace": true })).await.unwrap();
    onepassword.remove_upstream("a1");
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    let prov = h.hub.way.keys.provenance("1p/bank").unwrap();
    assert_eq!((prov.sync_state, prov.external_hash.is_none()), (SyncState::Conflict, true));
    let refused = h.owner("secret.totp_code", json!({ "name": "1p/bank" })).await.expect_err("gone upstream");
    assert!(format!("{refused:?}").contains("no TOTP key is kept"), "{refused:?}");
    let refused = h.owner("secret.login_fill", json!({ "login": "1p/bank", "field": "password", "target": "T1", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).await.expect_err("gone upstream");
    assert!(format!("{refused:?}").contains("no login is kept"), "{refused:?}");
    assert!(h.hub.way.keys.try_secret_raw("1p/bank").unwrap().unwrap().0.contains("local-edit"), "its value kept");
    assert!(h.hub.way.keys.writeback_of(&id, "1p/bank").is_some(), "its edit still owed");
}

/// Review 1 P2-1: a run or a disconnect that holds the vault's key as the
/// password is changed with a new recovery key: what it owes upstream stays
/// owed and goes with the new key, and `keep_items` lets nothing go, rather
/// than keep a live-fetch marker as if it were an item.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vault_key_changed_under_a_run_drops_nothing_it_owes() {
    use crate::keys::vault_lock::{LockRow, Proof};
    let onepassword = adapters().onepassword.clone();
    let h = Hub::start("rekey-under-run").await;
    let keys = &h.hub.way.keys;
    let added = h.owner("vault.source_add", json!({ "provider": "onepassword", "label": "1Password", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" } })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let opened = open_source(keys, &id).unwrap();
    onepassword.put_upstream(&opened.salt, login("r1", "Rekeyed", "upstream"));
    h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await.unwrap();
    let name = keys.synced_name_of(&id, "r1").unwrap();
    let local = json!({ "username": "alice@example.com", "password": "local-edit", "urls": ["https://rekeyed.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": name, "kind": "password", "value": local, "replace": true })).await.unwrap();
    assert!(keys.writeback_of(&id, &name).is_some(), "the premise: owed");

    // Each run below was given `old` as it began; the lock is another by the
    // time it opens anything.
    let (lock, old, _) = LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    let was = keys.vault_lock_row().unwrap().unwrap();
    let (next, _) = was.rewrap(&old, "another password", true, 2).unwrap();
    keys.vault_lock_change(&was, &next, &old).unwrap();
    let new = keys.vault_lock_row().unwrap().unwrap().open(&Proof::Password(Zeroizing::new("another password".into()))).unwrap();

    let source = h.hub.way.vault_source(&id).await.unwrap();
    let report = h.hub.way.run_source(&source, v::SyncRunMode::Push, Asked::Owner { allow_mass: false }, Some(&old)).await;
    assert_eq!((report.pushed, report.failed), (0, 0));
    let owed = keys.writeback_of(&id, &name).expect("still owed");
    assert_eq!((owed.attempts, keys.provenance(&name).unwrap().sync_state), (0, SyncState::Pending), "and no try of it spent");

    let delete = || v::VaultSourceDelete { id: id.clone(), keep_items: true, ..serde_json::from_value(json!({ "id": id })).unwrap() };
    let gone = |n: u8| Envelope::new(format!("rekey-delete-{n}"), h.member.clone(), Command::VaultSourceDelete(delete()));
    let refused = h.hub.way.vault_source_delete(gone(1), delete(), Some(&old)).await.expect_err("the vault is locked to it");
    assert_eq!(refused, Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED));
    assert!(keys.provenance(&name).is_some() && keys.writeback_of(&id, &name).is_some(), "nothing let go");

    let report = h.hub.way.run_source(&source, v::SyncRunMode::Push, Asked::Owner { allow_mass: false }, Some(&new)).await;
    assert_eq!((report.pushed, report.failed), (1, 0), "{:?}", report.error);
    assert!(keys.writeback_of(&id, &name).is_none());
    h.hub.way.vault_source_delete(gone(2), delete(), Some(&new)).await.expect("unlocked");
    assert!(keys.provenance(&name).is_none() && keys.secret_for_upkeep(&name, Some(&new)).unwrap().unwrap().contains("local-edit"));
}

// ---------------------------------------------------------------- VS-4R1

/// A two-way 1Password source on the hub of the vault `vault` alone, holding
/// `labels` (each its own id), pulled once: its id, and its names in order.
async fn synced_vault(h: &Hub, vault: &str, labels: &[&str]) -> (String, Vec<String>) {
    let onepassword = adapters().onepassword.clone();
    let added = h
        .owner("vault.source_add", json!({ "provider": "onepassword", "label": vault, "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "scope": { "vaults": [vault] } }))
        .await
        .unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let opened = open_source(&h.hub.way.keys, &id).unwrap();
    for label in labels {
        onepassword.put_upstream(&opened.salt, login(&format!("{vault}-{label}"), label, "upstream").with(|i| i.vault = Some(vault.to_owned())));
    }
    sync(h, &id, "pull").await;
    let names = labels.iter().map(|label| h.hub.way.keys.synced_name_of(&id, &format!("{vault}-{label}")).unwrap()).collect();
    (id, names)
}

async fn sync(h: &Hub, id: &str, mode: &str) -> Value {
    serde_json::to_value(h.owner("vault.source_sync", json!({ "id": id, "mode": mode })).await.unwrap().output).unwrap()
}

async fn edit(h: &Hub, name: &str, password: &str) -> Result<Applied, Rejected> {
    let local = json!({ "username": "alice@example.com", "password": password, "urls": ["https://example.com/login"] }).to_string();
    h.owner("secret.save", json!({ "name": name, "kind": "password", "value": local, "replace": true })).await
}

async fn set(h: &Hub, id: &str, settings: Value) {
    h.owner("vault.source_update", json!({ "id": id, "settings": settings })).await.unwrap();
}

async fn status(h: &Hub, id: &str) -> VaultSourceStatus {
    h.workspace().await.vault_sources.iter().find(|source| source.id == id).unwrap().status.clone()
}

/// Each write-back owed: its name and tries.
fn owed(h: &Hub, id: &str) -> Vec<(String, u32)> {
    h.hub.way.keys.writebacks(id).into_iter().map(|queued| (queued.name, queued.attempts)).collect()
}

/// VS-4R1 #3: live fetch only from a manager that fetches an item by itself,
/// whether a source is added so or changed to it; one kept so from before is
/// still renamed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_fetch_source_needs_a_manager_that_fetches_live() {
    adapters();
    let h = Hub::start("jit-gate").await;
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ae".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let add = |provider: &str, mode: &str| {
        let on = if provider == "keepassxc" { json!("machine_pool") } else { json!("hub") };
        let pool = if provider == "keepassxc" { json!([node]) } else { json!([]) };
        json!({ "provider": provider, "label": provider, "locality": on, "machine_pool": pool, "mode": mode, "schedule": { "every": "manual" }, "credential": "a-credential-0123" })
    };
    let refused = h.owner("vault.source_add", add("keepassxc", "jit_metadata")).await.expect_err("a database file fetches nothing live");
    assert!(format!("{refused:?}").contains("mode: mirror"), "{refused:?}");
    assert!(h.workspace().await.vault_sources.is_empty(), "nothing kept");
    let added = h.owner("vault.source_add", add("keepassxc", "mirror")).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let refused = h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.expect_err("nor once changed to it");
    assert!(format!("{refused:?}").contains("mode: mirror"), "{refused:?}");
    let kept = || async { h.workspace().await.vault_sources.iter().find(|source| source.id == id).map(|source| (source.mode, source.label.clone())).unwrap() };
    assert_eq!(kept().await.0, SyncMode::Mirror);
    // Past the hub's own check, as one kept from before it.
    let before = v::VaultSourceUpdate { id: id.clone(), mode: Some(SyncMode::JitMetadata), ..Default::default() };
    h.hub.way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "label": "Renamed" })).await.expect("still renamed");
    assert_eq!(kept().await, (SyncMode::JitMetadata, "Renamed".to_owned()));

    for provider in ["bitwarden", "onepassword", "keeper"] {
        h.owner("vault.source_add", add(provider, "jit_metadata")).await.unwrap_or_else(|why| panic!("{provider} fetches live: {why:?}"));
        let added = h.owner("vault.source_add", add(provider, "mirror")).await.unwrap();
        let Output::VaultSourceKept { id } = added.output else { panic!() };
        h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap_or_else(|why| panic!("{provider} changed to it: {why:?}"));
    }
}

/// VS-4R1 #4: a vault found read alone (a KDBX 3 file, one with
/// attachments), whether by a write-back or by a pull, takes no more change
/// or delete here, and what was given up on is let go by keeping upstream's:
/// an edit, and a delete. Written back again, it takes them once pulled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vault_found_read_alone_takes_no_change_and_what_failed_is_let_go() {
    use pill_vault_sync::memory::MEMORY_FILE;
    let h = Hub::start("read-alone").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "ReadAlone", &["Edited", "Deleted", "Other"]).await;
    let [edited, deleted, other] = &names[..] else { panic!("{names:?}") };
    assert!(status(&h, &id).await.supports_writeback);
    edit(&h, edited, "local-edit").await.unwrap();
    h.owner("secret.delete", json!({ "name": deleted })).await.unwrap();

    // Its file is one only read by the time they are sent.
    set(&h, &id, json!({ MEMORY_FILE: "read_only" })).await;
    let pushed = sync(&h, &id, "push").await;
    assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64()), (Some(0), Some(2)), "{pushed}");
    let now = status(&h, &id).await;
    assert_eq!((now.supports_writeback, now.failed_writebacks, now.last_error_code.as_deref(), now.halted), (false, 2, Some("read_only"), false), "{now:?}");
    assert!(owed(&h, &id).iter().all(|(_, tries)| *tries == WRITEBACK_TRIES_MOST), "never tried again unasked");
    for refused in [edit(&h, other, "one more").await, h.owner("secret.delete", json!({ "name": other })).await] {
        let refused = format!("{:?}", refused.expect_err("nothing more is kept here"));
        assert!(refused.contains("read alone") || refused.contains("pull only"), "{refused}");
    }
    assert_eq!(owed(&h, &id).len(), 2, "nothing more owed");

    // A pull that runs says the same of it, and never hides what failed.
    sync(&h, &id, "pull").await;
    let now = status(&h, &id).await;
    assert_eq!((now.supports_writeback, now.failed_writebacks, now.last_error_code.as_deref()), (false, 2, Some("read_only")), "{now:?}");
    assert!(names.iter().all(|name| keys.provenance(name).unwrap().read_only), "told on each item");

    // The owner lets each go: upstream's, there again.
    let refused = h.owner("vault.conflict_resolve", json!({ "name": edited, "resolution": "push_local" })).await.expect_err("in no conflict");
    assert!(format!("{refused:?}").contains("no conflict"), "{refused:?}");
    for name in [edited, deleted] {
        assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Failed);
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
        let prov = keys.provenance(name).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned(), prov.read_only), (SyncState::Synced, false, true), "{name}");
        assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains("upstream"), "{name}");
    }
    let refused = h.owner("vault.conflict_resolve", json!({ "name": other, "resolution": "keep_upstream" })).await.expect_err("nothing failed");
    assert!(format!("{refused:?}").contains("no conflict"), "{refused:?}");
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.pending_writebacks, now.last_error_code), (0, 0, None));

    // Two-way named again is no word of what the file takes.
    for direction in ["pull_only", "two_way"] {
        h.owner("vault.source_update", json!({ "id": id, "direction": direction })).await.unwrap();
        assert!(keys.provenance(other).unwrap().read_only, "{direction}");
    }
    set(&h, &id, json!({})).await;
    sync(&h, &id, "pull").await;
    assert!(status(&h, &id).await.supports_writeback && !keys.provenance(other).unwrap().read_only);
    edit(&h, other, "now-taken").await.unwrap();
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
}

/// VS-4R1 #4: a conflict on a vault read alone is settled by upstream's
/// side only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_on_a_vault_read_alone_is_never_pushed() {
    use pill_vault_sync::memory::MEMORY_FILE;
    let h = Hub::start("read-alone-conflict").await;
    let (id, names) = synced_vault(&h, "ReadAloneConflict", &["Both"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    let salt = open_source(&h.hub.way.keys, &id).unwrap().salt;
    adapters().onepassword.put_upstream(&salt, login("ReadAloneConflict-Both", "Both", "upstream-two").with(|i| i.vault = Some("ReadAloneConflict".into())));
    set(&h, &id, json!({ MEMORY_FILE: "read_only" })).await;
    sync(&h, &id, "pull").await;
    let prov = h.hub.way.keys.provenance(&names[0]).unwrap();
    assert_eq!((prov.sync_state, prov.read_only), (SyncState::Conflict, true));
    let refused = h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.expect_err("nothing is written there");
    assert!(format!("{refused:?}").contains("read alone"), "{refused:?}");
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
    assert!(h.hub.way.keys.try_secret_raw(&names[0]).unwrap().unwrap().0.contains("upstream-two"));
}

/// VS-4R1 #6: a bulk edit goes to the hub's adapter as batches, not a call
/// each; a server that takes no more logins stops it there, told on the
/// source, the rest owed with no try of theirs spent, and backed off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_edit_goes_in_batches_and_a_rate_limit_spends_one_try() {
    use pill_vault_sync::memory::MEMORY_RATE_LIMIT_AFTER;
    let h = Hub::start("push-batch").await;
    let labels: Vec<String> = (0..30).map(|n| format!("Bulk-{n:02}")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let (id, names) = synced_vault(&h, "BulkEdit", &labels).await;
    for name in &names {
        edit(&h, name, "local-bulk").await.unwrap();
    }
    let batches = || adapters().onepassword.vault.lock().unwrap().batches.iter().filter(|(source, _)| *source == id).map(|(_, n)| *n).collect::<Vec<_>>();

    set(&h, &id, json!({ MEMORY_RATE_LIMIT_AFTER: "5" })).await;
    let pushed = sync(&h, &id, "push").await;
    assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64(), pushed["error"].as_str()), (Some(5), Some(0), Some("rate_limited")), "{pushed}");
    assert_eq!(batches(), [PUSH_BATCH_MOST], "one call, and none after the limit");
    let expected: Vec<(String, u32)> = names[5..].iter().enumerate().map(|(n, name)| (name.clone(), u32::from(n == 0))).collect();
    assert_eq!(owed(&h, &id), expected, "the one refused counted, the rest never tried");
    let limited = status(&h, &id).await;
    assert_eq!((limited.last_error_code.as_deref(), limited.failed_writebacks, limited.pending_writebacks), (Some("rate_limited"), 0, 25), "{limited:?}");
    assert!(limited.last_error_at.is_some() && limited.last_push_at.is_some() && !limited.halted);
    h.hub.way.vault_sync_tick().await;
    assert_eq!((batches().len(), owed(&h, &id)), (1, expected), "backed off, not tried again a minute later");

    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 25);
    assert_eq!(batches(), [25, 25]);
    let now = status(&h, &id).await;
    assert_eq!((now.last_error_code, now.pending_writebacks), (None, 0), "over once they go through");
    for name in &names {
        edit(&h, name, "local-again").await.unwrap();
    }
    assert_eq!(sync(&h, &id, "push").await["pushed"], 30);
    assert_eq!(batches(), [25, 25, 25, 5], "no more than so many open at once");
}

/// VS-4R1 #6: a write-back that runs out of tries says why on its source, as
/// long as it is failed; a credential refused for an item halts nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_writeback_is_never_without_its_error() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("push-failed-code").await;
    let (id, names) = synced_vault(&h, "FailedCode", &["One", "Two"]).await;
    for name in &names {
        edit(&h, name, "local-edit").await.unwrap();
    }
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "bw_failed" })).await;
    for tries in 1..=WRITEBACK_TRIES_MOST {
        sync(&h, &id, "push").await;
        assert!(owed(&h, &id).iter().all(|(_, tried)| *tried == tries), "an error of one item stops no other: {:?}", owed(&h, &id));
        let now = status(&h, &id).await;
        assert_eq!(now.failed_writebacks > 0, tries == WRITEBACK_TRIES_MOST);
        assert!(now.failed_writebacks == 0 || (now.last_error_code.as_deref() == Some("bw_failed") && now.last_error_at.is_some()), "{now:?}");
    }
    sync(&h, &id, "pull").await;
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("bw_failed"), "a pull that ran does not hide it");
    // One let go, the other still says why; both gone, nothing does.
    for (name, said) in [(&names[0], Some("bw_failed")), (&names[1], None)] {
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
        assert_eq!(status(&h, &id).await.last_error_code.as_deref(), said);
    }

    for name in &names {
        edit(&h, name, "local-two").await.unwrap();
    }
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "bad_credential" })).await;
    sync(&h, &id, "push").await;
    let now = status(&h, &id).await;
    assert_eq!((now.halted, now.last_error_code.as_deref()), (false, Some("bad_credential")), "{now:?}");
    assert_eq!(owed(&h, &id).iter().map(|(_, tries)| *tries).collect::<Vec<_>>(), [1, 1], "it may be of one item: each is tried");
    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 2);
    let now = status(&h, &id).await;
    assert_eq!((now.halted, now.last_error_code), (false, None));
}

#[test]
fn a_batchs_time_grows_with_it_to_a_bound() {
    let secs = std::time::Duration::from_secs;
    let starts = |n: usize| BatchTime::of(HUB_ADAPTER_WAIT, n).start;
    assert_eq!([0, 1, 2, 10, PUSH_BATCH_MOST, usize::MAX].map(starts), [180, 180, 195, 315, 540, 720].map(secs));
    for n in 1..=PUSH_BATCH_MOST {
        let time = BatchTime::of(HUB_ADAPTER_WAIT, n);
        assert!(time.item >= time.start + vs::PUSH_CALL_MOST, "{n}: a call begun at the last moment has its whole time");
        assert!(time.whole >= time.item + vs::PUSH_CLOSE_MOST, "{n}: and the session its own to close");
    }
}

#[test]
fn write_backs_are_due_once_backed_off_and_a_new_edit_at_once() {
    const AT: Millis = 1_000_000;
    let told = |code: &str, failures: u32| VaultSourceStatus { last_error_code: Some(code.into()), last_error_at: Some(AT), consecutive_failures: failures, ..Default::default() };
    let soon = AT + 60_000;
    for code in ["timed_out", "rate_limited", "needs_permission", "kdbx_not_found"] {
        let status = told(code, 0);
        assert!(!push_due(&status, &[(1, 0), (0, 0)], 0, soon) && push_due(&status, &[(1, 0), (0, 0)], 0, AT + v::retry_backoff_ms(1)), "{code} waits its backoff");
        assert!(!push_due(&status, &[(3, 0)], 0, AT + v::retry_backoff_ms(2)) && push_due(&status, &[(3, 0)], 0, AT + v::retry_backoff_ms(3)), "{code}: longer the more it was tried");
        assert!(push_due(&status, &[(3, 0), (0, AT + 1)], 0, soon), "{code}: an edit made since waits for no other");
        assert!(!push_due(&status, &[(1, 0), (0, AT), (0, AT + 1)], 0, soon), "{code}: unless the run stopped before one as old");
    }
    // A pull's own error is no write-back's to wait on; its backoff is.
    assert!(push_due(&told("mass_tombstone_guard", 0), &[(1, 0)], 0, soon) && push_due(&told("machine_away", 0), &[(0, 0)], 0, soon));
    assert!(!push_due(&told("server_unreachable", 1), &[(0, AT + 1)], 0, soon));
    // Mended by the owner, a pull's error is still told until the next one.
    for code in ["bad_credential", LOCALITY_MISMATCH] {
        assert!(push_due(&told(code, 0), &[(0, 0)], 0, soon), "{code}: no write-back was tried");
    }
    assert!(push_due(&VaultSourceStatus::default(), &[(1, 0)], 0, soon), "no error told: the next minute");
    // It grows with the runs, each stopped at another item, and holds though
    // the last pull failed too.
    for failures in [0, 1] {
        let status = told("rate_limited", failures);
        for runs in 1..=4 {
            let at = AT + v::retry_backoff_ms(runs);
            assert!(!push_due(&status, &[(1, 0), (0, 0)], runs, at - 1) && push_due(&status, &[(1, 0), (0, 0)], runs, at), "{failures} {runs}");
        }
        assert!(!push_due(&status, &[(3, 0)], 1, AT + v::retry_backoff_ms(2)), "never less than the most tried one's");
        assert!(!push_due(&status, &[(0, 0)], 2, AT + v::retry_backoff_ms(1)), "the one tried given up on: the run failed all the same");
    }
}

const HOUR: Millis = 60 * 60 * 1000;

/// The password an item of [`synced_vault`]'s has upstream.
fn upstream_password(vault: &str, label: &str) -> String {
    adapters().onepassword.vault.lock().unwrap().items[&format!("{vault}-{label}")].password.clone()
}

/// How many batches the stand-in was asked for by the source.
fn batches_of(id: &str) -> usize {
    adapters().onepassword.vault.lock().unwrap().batches.iter().filter(|(source, _)| source == id).count()
}

/// VS-4R1 P1-1: one login its manager refuses (in a vault the account only
/// reads) holds back no other's write-back, no pull, and no edit made later,
/// on the schedule and on the owner's own sync.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_items_refusal_holds_back_no_other() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_PUSH_FAILS_ON};
    for code in ["needs_permission", "bad_credential"] {
        let vault = format!("Refused {code}").replace('_', " ");
        let h = Hub::start(&format!("one-refused-{code}")).await;
        let (id, names) = synced_vault(&h, &vault, &["A-Refused", "B-Fine", "C-Fine"]).await;
        h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "6h" }, "settings": { MEMORY_PUSH_FAILS: code, MEMORY_PUSH_FAILS_ON: "A-Refused" } })).await.unwrap();
        for name in &names {
            edit(&h, name, "local-edit").await.unwrap();
        }
        h.hub.way.vault_sync_tick().await;
        assert_eq!((upstream_password(&vault, "A-Refused"), upstream_password(&vault, "B-Fine"), upstream_password(&vault, "C-Fine")), ("upstream".into(), "local-edit".into(), "local-edit".into()));
        assert_eq!(owed(&h, &id), [(names[0].clone(), 1)]);
        let now = status(&h, &id).await;
        assert_eq!((now.halted, now.last_error_code.as_deref(), now.last_error_at), (false, Some(code), Some(h.hub.way.clock.now())), "{now:?}");
        // Backed off; an edit made since is not.
        h.clock.advance(60_000);
        h.hub.way.vault_sync_tick().await;
        assert_eq!(owed(&h, &id), [(names[0].clone(), 1)], "not a minute later");
        edit(&h, &names[1], "local-later").await.unwrap();
        h.hub.way.vault_sync_tick().await;
        assert_eq!(upstream_password(&vault, "B-Fine"), "local-later");
        // Three days of its schedule: every pull runs.
        for _ in 0..12 {
            h.clock.advance(6 * HOUR);
            h.hub.way.vault_sync_tick().await;
            let now = status(&h, &id).await;
            assert_eq!((now.halted, now.last_pull_at), (false, Some(h.hub.way.clock.now())), "{now:?}");
        }
        let now = status(&h, &id).await;
        assert_eq!((now.failed_writebacks, now.last_error_code.as_deref()), (1, Some(code)), "given up on, and told: {now:?}");
        edit(&h, &names[2], "local-last").await.unwrap();
        let pushed = sync(&h, &id, "push").await;
        assert_eq!((pushed["pushed"].as_u64(), pushed["error"].as_str()), (Some(1), None), "{pushed}");
        assert_eq!(upstream_password(&vault, "C-Fine"), "local-last");
    }
}

/// VS-4R1 P1-1: the owner's own sync sends what was never tried before what
/// was given up on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_sync_sends_fresh_edits_before_failed_ones() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_RATE_LIMIT_AFTER};
    let h = Hub::start("fresh-first").await;
    let (id, names) = synced_vault(&h, "FreshFirst", &["A-Old", "B-Fresh"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
    sync(&h, &id, "push").await;
    assert_eq!(owed(&h, &id), [(names[0].clone(), WRITEBACK_TRIES_MOST)]);
    h.clock.advance(1);
    edit(&h, &names[1], "local-edit").await.unwrap();
    // Room for one before the manager takes no more.
    set(&h, &id, json!({ MEMORY_RATE_LIMIT_AFTER: "1" })).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    assert_eq!(owed(&h, &id), [(names[0].clone(), 1)], "the fresh one went");
    assert_eq!(upstream_password("FreshFirst", "B-Fresh"), "local-edit");
}

/// VS-4R1 audit P2-1: where the manager cannot be opened at all, no item is
/// to blame: the error is told and backed off from, longer each time, and
/// nothing owed is ever given up on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_manager_that_cannot_be_opened_fails_no_item() {
    use pill_vault_sync::memory::MEMORY_SESSION_FAILS;
    let h = Hub::start("session-fails").await;
    let (id, names) = synced_vault(&h, "SessionFails", &["One", "Two", "Three"]).await;
    for (fails, code) in [("appdata_unavailable", "appdata_unavailable"), ("bad_credential", "bad_credential"), ("invalid:credential_incomplete", "credential_incomplete"), ("invalid:server_url_https_required", "server_url_https_required")] {
        for name in &names {
            edit(&h, name, code).await.unwrap();
        }
        set(&h, &id, json!({ MEMORY_SESSION_FAILS: fails })).await;
        let began = batches_of(&id);
        let pushed = sync(&h, &id, "push").await;
        assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64(), pushed["error"].as_str()), (Some(0), Some(0), Some(code)), "{pushed}");
        let now = status(&h, &id).await;
        assert_eq!((now.halted, now.last_error_code.as_deref(), now.last_error_at), (false, Some(code), Some(h.hub.way.clock.now())), "{now:?}");
        h.hub.way.vault_sync_tick().await;
        assert_eq!(batches_of(&id), began + 1, "{code}: backed off");
        // Three days of ticks: 5 minutes, 15, an hour, then every 4.
        if code == "server_url_https_required" {
            for _ in 0..(3 * 24 * 4) {
                h.clock.advance(HOUR / 4);
                h.hub.way.vault_sync_tick().await;
            }
            assert!((15..=25).contains(&(batches_of(&id) - began)), "{}", batches_of(&id) - began);
        }
        let now = status(&h, &id).await;
        assert_eq!((now.failed_writebacks, now.pending_writebacks, now.halted), (0, 3, false), "{code}: {now:?}");
        assert!(names.iter().all(|name| h.hub.way.keys.provenance(name).unwrap().sync_state == SyncState::Pending));
        // Mended: all of it goes, and nothing is told.
        set(&h, &id, json!({})).await;
        assert_eq!(sync(&h, &id, "push").await["pushed"], 3);
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code, now.pending_writebacks), (None, 0));
    }
}

/// VS-4R1 audit P2-4a: a write-back that goes through lifts a halt, though
/// another in the same run was refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_that_goes_through_lifts_a_halt() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_PUSH_FAILS_ON};
    let h = Hub::start("push-lifts-halt").await;
    let (id, names) = synced_vault(&h, "LiftsHalt", &["Fine", "Refused"]).await;
    for name in &names {
        edit(&h, name, "local-edit").await.unwrap();
    }
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused", MEMORY_PUSH_FAILS_ON: "Refused" })).await;
    let halted = VaultSourceStatus { halted: true, consecutive_failures: 1, last_error_code: Some("bad_credential".into()), last_error_at: Some(h.hub.way.clock.now()), ..status(&h, &id).await };
    h.hub.way.record.hub("seed-halt", Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.clone(), status: halted, if_locality: None })).await.unwrap();
    let pushed = sync(&h, &id, "push").await;
    assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64()), (Some(1), Some(1)), "{pushed}");
    let now = status(&h, &id).await;
    assert_eq!((now.halted, now.last_error_code.as_deref()), (false, Some("memory_refused")), "{now:?}");
}

/// VS-4R1 P2-1: a batch cut off part way keeps what it wrote: an edit is
/// synced, never a conflict with itself, and a login made again upstream is
/// made once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_cut_off_keeps_what_it_wrote() {
    use pill_vault_sync::memory::MEMORY_HANGS_ON;
    let h = Hub::start("batch-cut-off").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "CutOff", &["A-Edit", "B-Create", "C-Edit", "Z-Hangs"]).await;
    // Deleted upstream while it was edited here.
    edit(&h, &names[1], "local-create").await.unwrap();
    adapters().onepassword.remove_upstream("CutOff-B-Create");
    sync(&h, &id, "pull").await;
    let prov = keys.provenance(&names[1]).unwrap();
    assert_eq!((prov.sync_state, prov.external_hash), (SyncState::Conflict, None));
    for n in [0, 2, 3] {
        edit(&h, &names[n], "local-edit").await.unwrap();
    }
    set(&h, &id, json!({ MEMORY_HANGS_ON: "Z-Hangs" })).await;
    set_hub_adapter_wait_for_tests(200);
    h.owner("vault.conflict_resolve", json!({ "name": names[1], "resolution": "push_local" })).await.unwrap();
    set_hub_adapter_wait_for_tests(0);
    for name in &names[..3] {
        assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Synced, "{name}");
    }
    assert!(keys.provenance(&names[1]).unwrap().external_id.starts_with("mem-"), "known by its new id");
    assert_eq!(owed(&h, &id), [(names[3].clone(), 1)]);
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("timed_out"));

    set(&h, &id, json!({})).await;
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["pushed"].as_u64(), ran["conflicts"].as_u64(), ran["error"].as_str()), (Some(1), Some(0), None), "{ran}");
    let made = adapters().onepassword.vault.lock().unwrap().items.values().filter(|item| item.vault.as_deref() == Some("CutOff") && item.label == "B-Create").count();
    assert_eq!(made, 1, "never made twice");
    assert_eq!(keys.synced_items(&id).len(), 4, "nor pulled as another");
}

/// VS-4R1 audit P2-3: what waits on a run that finds the vault read alone (a
/// save, a delete, a change of the source) goes by what it found.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_waits_on_a_run_goes_by_what_it_found() {
    use pill_vault_sync::memory::{MEMORY_FILE, MEMORY_PUSH_MS};
    let later = |ms: u64| tokio::time::sleep(std::time::Duration::from_millis(ms));
    let h = Hub::start("found-under-a-run").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "FoundUnderRun", &["Edited", "Saved", "Deleted"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_FILE: "read_only", MEMORY_PUSH_MS: "800" })).await;
    let (_, saved, deleted, updated) = tokio::join!(
        sync(&h, &id, "push"),
        async {
            later(250).await;
            assert!(status(&h, &id).await.supports_writeback, "the premise: not found yet");
            edit(&h, &names[1], "too late").await
        },
        async {
            later(250).await;
            h.owner("secret.delete", json!({ "name": names[2] })).await
        },
        async {
            later(250).await;
            h.owner("vault.source_update", json!({ "id": id, "direction": "two_way" })).await
        },
    );
    updated.unwrap();
    for refused in [saved, deleted] {
        let refused = format!("{:?}", refused.expect_err("nothing is kept for it"));
        assert!(refused.contains("pull only") || refused.contains("read alone"), "{refused}");
    }
    assert_eq!(owed(&h, &id), [(names[0].clone(), WRITEBACK_TRIES_MOST)]);
    assert!(!status(&h, &id).await.supports_writeback);
    assert!(names.iter().all(|name| keys.provenance(name).unwrap().read_only), "on each item, and no change of the source undoes it");

    // Set to pull only while the save waited.
    let h = Hub::start("set-under-a-run").await;
    let (id, names) = synced_vault(&h, "SetUnderRun", &["Edited", "Saved"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_MS: "800" })).await;
    let (_, saved, updated) = tokio::join!(
        sync(&h, &id, "push"),
        async {
            later(250).await;
            edit(&h, &names[1], "too late").await
        },
        async {
            later(450).await;
            h.owner("vault.source_update", json!({ "id": id, "direction": "pull_only" })).await
        },
    );
    updated.unwrap();
    assert!(format!("{:?}", saved.expect_err("pull only by then")).contains("pull only"));
    assert!(owed(&h, &id).is_empty());
}

/// VS-4R1 audit P2-4b and Minor 1: a write-back's error is told no more once
/// what it was of is let go, or edited again and written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writebacks_error_goes_with_it() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("stale-code").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "StaleCode", &["Gone", "Again"]).await;
    // Gone upstream, and refused when made again: let go.
    edit(&h, &names[0], "local-edit").await.unwrap();
    adapters().onepassword.remove_upstream("StaleCode-Gone");
    sync(&h, &id, "pull").await;
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.unwrap();
    let prov = keys.provenance(&names[0]).unwrap();
    assert_eq!((prov.sync_state, prov.external_hash), (SyncState::Failed, None));
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("memory_refused"));
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
    assert!(keys.provenance(&names[0]).unwrap().tombstoned());
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.last_error_code, now.last_error_at), (0, None, None));

    // Refused, edited again (its own error forgotten), and written.
    edit(&h, &names[1], "local-edit").await.unwrap();
    sync(&h, &id, "push").await;
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("memory_refused"));
    edit(&h, &names[1], "local-again").await.unwrap();
    assert_eq!(keys.writeback_of(&id, &names[1]).unwrap().last_error, None, "the premise");
    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.last_error_code, now.last_error_at), (0, None, None));
}

/// VS-4R1 #7: a source kept two-way from before its manager stopped writing
/// back takes a change of the owner's and is pull only by it; what it owed is
/// never sent, never left failed, and upstream's again at the next pull.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_whose_manager_writes_back_no_more_is_made_pull_only() {
    use pill_vault_sync::memory::{MEMORY_MODE, MEMORY_PUSH_FAILS, MEMORY_PUSH_FAILS_ON};
    let h = Hub::start("writes-back-no-more").await;
    let keys = &h.hub.way.keys;
    for by in ["a change", "a run"] {
        let vault = format!("NoMore {by}");
        let (id, names) = synced_vault(&h, &vault, &["Edited", "Deleted", "Failed", "Other"]).await;
        edit(&h, &names[2], "local-edit").await.unwrap();
        set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused", MEMORY_PUSH_FAILS_ON: "Failed" })).await;
        sync(&h, &id, "push").await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        h.owner("secret.delete", json!({ "name": names[1] })).await.unwrap();
        let sent = batches_of(&id);
        // Past the hub's own check, as one kept from before it.
        let before = v::VaultSourceUpdate { id: id.clone(), settings: Some([(MEMORY_MODE.to_owned(), "read_only".to_owned())].into()), ..Default::default() };
        h.hub.way.apply_now(Envelope::new(format!("kept-before {by}"), h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();

        let direction = || async { h.workspace().await.vault_sources.iter().find(|source| source.id == id).unwrap().direction };
        if by == "a change" {
            h.owner("vault.source_update", json!({ "id": id, "settings": { MEMORY_MODE: "read_only", "note": "changed" } })).await.expect("never refused for what it already was");
            assert_eq!(direction().await, SyncDirection::PullOnly);
            assert!(names.iter().all(|name| keys.provenance(name).unwrap().read_only));
        } else {
            let ran = sync(&h, &id, "push").await;
            assert_eq!((ran["pushed"].as_u64(), ran["failed"].as_u64(), ran["error"].as_str()), (Some(0), Some(0), None), "{ran}");
            assert_eq!(direction().await, SyncDirection::TwoWay, "a run changes no setting of the owner's");
        }
        let now = status(&h, &id).await;
        assert_eq!((now.pending_writebacks, now.failed_writebacks, now.last_error_code), (0, 0, None), "{by}");
        for name in &names[..3] {
            let prov = keys.provenance(name).unwrap();
            assert_eq!((prov.sync_state, prov.read_only, prov.tombstoned()), (SyncState::Synced, true, false), "{by}: {name}");
        }
        sync(&h, &id, "both").await;
        for name in &names {
            assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains("upstream"), "{by}: {name} is upstream's");
        }
        assert_eq!((batches_of(&id), status(&h, &id).await.conflict_count), (sent, 0), "{by}: nothing sent");
    }

    // Set up to write back again by the same change, it stays two-way and
    // owes what it did.
    let (id, names) = synced_vault(&h, "NoMore again", &["Edited"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    let before = v::VaultSourceUpdate { id: id.clone(), settings: Some([(MEMORY_MODE.to_owned(), "read_only".to_owned())].into()), ..Default::default() };
    h.hub.way.apply_now(Envelope::new("kept-before again", h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();
    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    assert_eq!(upstream_password("NoMore again", "Edited"), "local-edit");
}

/// `id`'s status as `change` leaves it, put past the hub.
async fn seed(h: &Hub, id: &str, change: impl FnOnce(&mut VaultSourceStatus)) {
    let mut seeded = status(h, id).await;
    change(&mut seeded);
    let n = crate::keys::random_hex(4).unwrap();
    h.hub.way.record.hub(format!("seed-{n}"), Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.to_owned(), status: seeded, if_locality: None })).await.unwrap();
}

/// Its last pull failed now, as one of a manual source, with no other to come.
async fn pull_failed(h: &Hub, id: &str) {
    let now = h.hub.way.clock.now();
    seed(h, id, |status| {
        status.consecutive_failures = 1;
        status.last_error_code = Some("provider_locked".into());
        status.last_error_at = Some(now);
    })
    .await;
}

/// The minutes of the next day `id`'s write-backs are sent at.
async fn sent_in_a_day(h: &Hub, id: &str) -> Vec<u32> {
    let mut sent = Vec::new();
    for minute in (0..24 * 60).step_by(5) {
        let before = batches_of(id);
        h.hub.way.vault_sync_tick().await;
        if batches_of(id) > before {
            sent.push(minute);
        }
        h.clock.advance(5 * 60 * 1000);
    }
    sent
}

/// VS-4R1 Review 2, P2-1: a source's write-backs wait 5 minutes, 15, an hour,
/// then 4, however many are owed, whichever of them a run stops at, and
/// whether or not its last pull failed too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_runs_are_ever_further_apart() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_RATE_LIMIT_AFTER, MEMORY_SESSION_FAILS};
    const RUNS: [u32; 9] = [0, 5, 20, 80, 320, 560, 800, 1040, 1280];
    // From the end of the failed pull's own 5 minutes.
    let after_a_failed_pull: Vec<u32> = RUNS.iter().map(|minute| minute + 5).collect();
    let h = Hub::start("runs-apart").await;

    // 1: its manager cannot be opened, after a pull that failed.
    let (id, names) = synced_vault(&h, "ApartNotOpened", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_SESSION_FAILS: "bad_credential" })).await;
    pull_failed(&h, &id).await;
    assert_eq!(sent_in_a_day(&h, &id).await, after_a_failed_pull);
    assert_eq!(status(&h, &id).await.failed_writebacks, 0, "no item's doing");

    // 2: its server is not there for one item, after a pull that failed:
    // given up on at the fifth.
    let (id, names) = synced_vault(&h, "ApartOne", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "server_unreachable" })).await;
    pull_failed(&h, &id).await;
    assert_eq!(sent_in_a_day(&h, &id).await, after_a_failed_pull[..5]);
    assert_eq!(status(&h, &id).await.failed_writebacks, 1);

    // 3: more owed than one batch holds, its login limited.
    let labels: Vec<String> = (0..60).map(|n| format!("Many-{n:02}")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let (id, names) = synced_vault(&h, "ApartMany", &labels).await;
    for name in &names {
        edit(&h, name, "local-edit").await.unwrap();
    }
    set(&h, &id, json!({ MEMORY_SESSION_FAILS: "rate_limited" })).await;
    assert_eq!(sent_in_a_day(&h, &id).await, RUNS);
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.pending_writebacks), (0, 60));

    // 4: two owed, a run stopping now at the one, now at the other.
    for (n, (setting, stops)) in [(MEMORY_PUSH_FAILS, "provider_locked"), (MEMORY_PUSH_FAILS, "timed_out"), (MEMORY_RATE_LIMIT_AFTER, "0")].into_iter().enumerate() {
        let (id, names) = synced_vault(&h, &format!("ApartTwo {n}"), &["One", "Two"]).await;
        for name in &names {
            edit(&h, name, "local-edit").await.unwrap();
        }
        set(&h, &id, json!({ setting: stops })).await;
        assert_eq!(sent_in_a_day(&h, &id).await, RUNS, "{setting}: {stops}");
    }
}

/// VS-4R1 Review 2, P2-1: a run's backoff begins as it ends, however long it
/// took; and one that goes through begins the next anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_runs_backoff_begins_as_it_ends() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_PUSH_MS};
    let h = Hub::start("long-run").await;
    let (id, names) = synced_vault(&h, "LongRun", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    let failing = json!({ MEMORY_PUSH_FAILS: "server_unreachable", MEMORY_PUSH_MS: "600" });
    set(&h, &id, failing.clone()).await;
    let began = h.hub.way.clock.now();
    tokio::join!(sync(&h, &id, "push"), async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        h.clock.advance(10 * 60 * 1000);
    });
    assert_eq!(status(&h, &id).await.last_error_at, Some(began + 10 * 60 * 1000));
    let sent = batches_of(&id);
    h.hub.way.vault_sync_tick().await;
    assert_eq!(batches_of(&id), sent, "not at once again");

    sync(&h, &id, "push").await;
    assert_eq!(failed_runs_of(&id), 2);
    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    assert_eq!(failed_runs_of(&id), 0);
    edit(&h, &names[0], "local-again").await.unwrap();
    set(&h, &id, failing).await;
    sync(&h, &id, "push").await;
    assert_eq!(failed_runs_of(&id), 1);
    h.owner("vault.source_delete", json!({ "id": id })).await.unwrap();
    assert_eq!(failed_runs_of(&id), 0, "nor is anything kept of one let go");
}

/// VS-4R1 Review 2, P2-1: after a pull that failed, a write-back that goes
/// through ends a write-back's error, edited again since or not, and never the
/// pull's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writebacks_error_ends_though_the_last_pull_failed() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("error-ends-after-pull").await;
    let (id, names) = synced_vault(&h, "ErrorEnds", &["One"]).await;
    for again in [false, true] {
        edit(&h, &names[0], "local-edit").await.unwrap();
        set(&h, &id, json!({ MEMORY_PUSH_FAILS: "server_unreachable" })).await;
        sync(&h, &id, "push").await;
        assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("server_unreachable"));
        if again {
            edit(&h, &names[0], "local-again").await.unwrap();
        }
        // Mended, its settings changed, but as if that lifted no failure.
        set(&h, &id, json!({})).await;
        seed(&h, &id, |status| status.consecutive_failures = 1).await;
        assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code, now.last_error_at), (None, None), "{again}");
    }
    pull_failed(&h, &id).await;
    edit(&h, &names[0], "local-later").await.unwrap();
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    let now = status(&h, &id).await;
    assert_eq!((now.last_error_code.as_deref(), now.consecutive_failures), (Some("provider_locked"), 1), "the pull's stays");
}

/// VS-4R1 Review 2, Minor 1: an edit of a login gone upstream is not let go
/// with its source's write-backs: with no version there to take, it stays the
/// owner's to settle, past the days one deleted upstream is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edit_with_nothing_upstream_is_never_let_go_unasked() {
    use pill_vault_sync::memory::{MEMORY_MODE, MEMORY_PUSH_FAILS};
    let h = Hub::start("nothing-upstream").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "NothingUpstream", &["Gone"]).await;
    edit(&h, &names[0], "local-only").await.unwrap();
    adapters().onepassword.remove_upstream("NothingUpstream-Gone");
    sync(&h, &id, "pull").await;
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.unwrap();
    assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Failed);

    // Past the hub's own check, as one kept from before it.
    let before = v::VaultSourceUpdate { id: id.clone(), settings: Some([(MEMORY_MODE.to_owned(), "read_only".to_owned())].into()), ..Default::default() };
    h.hub.way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "settings": { MEMORY_MODE: "read_only", "note": "changed" } })).await.unwrap();
    for _ in 0..3 {
        sync(&h, &id, "both").await;
        let prov = keys.provenance(&names[0]).unwrap();
        assert_eq!((prov.sync_state, prov.read_only, prov.tombstoned()), (SyncState::Conflict, true, false));
        assert!(keys.try_secret_raw(&names[0]).unwrap().unwrap().0.contains("local-only"));
        h.clock.advance(v::VAULT_TOMBSTONE_GRACE_MS);
    }
    let now = status(&h, &id).await;
    assert_eq!((now.conflict_count, now.pending_writebacks, now.failed_writebacks, now.last_error_code), (1, 0, 0, None));
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
    assert!(keys.provenance(&names[0]).unwrap().tombstoned(), "gone once the owner says so");
}

// ---------------------------------------------------------------- VS-4R3

fn proton_source() -> VaultSource {
    VaultSource { provider: VaultProvider::ProtonPass, label: "Proton Pass".into(), ..source(SyncDirection::TwoWay) }
}

fn in_vault(vault: &str, id: &str, label: &str, password: &str) -> ExternalItem {
    login(id, label, password).with(|i| i.vault = Some(vault.to_owned()))
}

fn external_ids(keys: &Keys) -> Vec<(String, String)> {
    keys.synced_items("vs_test").into_iter().map(|(name, prov)| (name, prov.external_id)).collect()
}

/// A Proton Pass source synced before its ids were a vault's, its token
/// changed or not: each item is the one kept, by its own name, whatever it was
/// in the middle of; nothing is tombstoned, added or let go.
#[test]
fn proton_items_kept_by_their_share_are_moved_to_their_vaults_id_in_place() {
    let dir = scratch("proton-migrate");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let src = proton_source();
    let labels = ["Same", "Upstream", "Edited", "Both", "Agreed", "Deleted", "Bare", "Unread", "Failed", "Back"];
    let old = |label: &str| if label == "Bare" { "i-Bare".to_owned() } else { format!("shareOld==:i-{label}") };
    let first: Vec<ExternalItem> = labels.iter().map(|label| in_vault("Work", &old(label), label, "one")).collect();
    assert_eq!(reconcile(&keys, &src, SALT, &first, true, false, 1_000).unwrap().added, 10);
    let names: Vec<String> = labels.iter().map(|label| keys.synced_name_of("vs_test", &old(label)).unwrap()).collect();
    let name = |label: &str| names[labels.iter().position(|one| *one == label).unwrap()].as_str();
    let edit = |label: &str, state: SyncState, op: &str| {
        let prov = keys.provenance(name(label)).unwrap();
        let typed = keys.secret_typed(name(label)).unwrap();
        let sealed = normalize(&login("x", label, "local")).unwrap().sealed;
        let deleted = (op == "delete").then_some(1_500);
        keys.put_synced_secret(name(label), &sealed, 1_500, &typed, &Provenance { sync_state: state, tombstoned_at: deleted, ..prov }).unwrap();
        keys.queue_writeback("vs_test", name(label), op, None, 1_500).unwrap();
    };
    edit("Edited", SyncState::Pending, "upsert");
    edit("Both", SyncState::Pending, "upsert");
    edit("Agreed", SyncState::Pending, "upsert");
    edit("Failed", SyncState::Failed, "upsert");
    edit("Deleted", SyncState::Pending, "delete");
    let gone = keys.provenance(name("Back")).unwrap();
    keys.set_provenance(name("Back"), &Provenance { sync_state: SyncState::Tombstoned, tombstoned_at: Some(1_500), ..gone }).unwrap();

    let new = |label: &str| format!("vWork==:i-{label}");
    let pulled: Vec<ExternalItem> = labels
        .iter()
        .map(|label| {
            let password = match *label {
                "Upstream" | "Both" => "two",
                "Agreed" => "local",
                "Unread" => "",
                _ => "one",
            };
            in_vault("Work", &new(label), label, password)
        })
        .collect();
    let done = reconcile(&keys, &src, SALT, &pulled, true, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned, done.pruned.len(), done.skipped), (0, 0, 0, 1), "{done:?}");
    assert_eq!((done.changed, done.conflicts, done.restored), (1, 1, 1), "{done:?}");
    let mut expected: Vec<(String, String)> = labels.iter().map(|label| (name(label).to_owned(), new(label))).collect();
    expected.sort();
    assert_eq!(external_ids(&keys), expected, "each under the name it had");
    let state = |label: &str| keys.provenance(name(label)).unwrap().sync_state;
    for (label, was) in [
        ("Same", SyncState::Synced), ("Upstream", SyncState::Synced), ("Edited", SyncState::Pending), ("Both", SyncState::Conflict), ("Agreed", SyncState::Synced),
        ("Deleted", SyncState::Pending), ("Bare", SyncState::Synced), ("Unread", SyncState::Synced), ("Failed", SyncState::Failed), ("Back", SyncState::Synced),
    ] {
        assert_eq!(state(label), was, "{label}");
    }
    let owed: BTreeSet<String> = keys.writebacks("vs_test").into_iter().map(|queued| queued.name).collect();
    assert_eq!(owed, ["Edited", "Both", "Failed", "Deleted"].iter().map(|label| name(label).to_owned()).collect(), "what was owed still is");
    assert!(keys.provenance(name("Deleted")).unwrap().tombstoned());
    assert!(keys.try_secret_raw(name("Edited")).unwrap().unwrap().0.contains("local"));
    // Once moved, nothing more is.
    let again = reconcile(&keys, &src, SALT, &pulled, true, false, 3_000).unwrap();
    assert_eq!((again.added, again.tombstoned, again.changed), (0, 0, 0), "{again:?}");
    assert_eq!(external_ids(&keys), expected);
}

/// An item id that tells no one item from another moves nothing.
#[test]
fn proton_items_are_never_moved_on_a_guess() {
    let at = |name: &str| {
        let dir = scratch(&format!("proton-guess-{name}"));
        Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()
    };
    let src = proton_source();

    // Two in the pull end with it.
    let keys = at("two-new");
    reconcile(&keys, &src, SALT, &[in_vault("Work", "sOld:x", "Mail", "one")], true, false, 1_000).unwrap();
    let both = [in_vault("Work", "vA:x", "Mail", "one"), in_vault("Home", "vB:x", "Mail", "two")];
    let done = reconcile(&keys, &src, SALT, &both, true, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned), (2, 1), "{done:?}");
    assert_eq!(keys.provenance("pp/mail").unwrap().external_id, "sOld:x", "left as it was, and let go");

    // Two kept do, both live.
    let keys = at("two-kept");
    reconcile(&keys, &src, SALT, &[in_vault("Work", "sA:x", "Mail", "one"), in_vault("Home", "sB:x", "Mail", "two")], true, false, 1_000).unwrap();
    let done = reconcile(&keys, &src, SALT, &[in_vault("Work", "vA:x", "Mail", "one")], true, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned), (1, 2), "{done:?}");

    // Two kept, one of them gone since an earlier change of token: the live
    // one is the item.
    let keys = at("one-gone");
    reconcile(&keys, &src, SALT, &[in_vault("Work", "sA:x", "Mail", "one")], true, false, 1_000).unwrap();
    let bw = VaultSource { provider: VaultProvider::Bitwarden, ..src.clone() };
    reconcile(&keys, &bw, SALT, &[in_vault("Work", "sB:x", "Mail", "one")], true, false, 2_000).unwrap();
    let live = keys.synced_name_of("vs_test", "sB:x").unwrap();
    let done = reconcile(&keys, &src, SALT, &[in_vault("Work", "vA:x", "Mail", "one")], true, false, 3_000).unwrap();
    assert_eq!((done.added, done.tombstoned, done.unchanged), (0, 0, 1), "{done:?}");
    assert_eq!(keys.synced_name_of("vs_test", "vA:x").unwrap(), live);

    // The one left behind was edited here, so in conflict and never let go:
    // the one still upstream is the item, and keeps its name.
    let keys = at("one-in-conflict");
    reconcile(&keys, &bw, SALT, &[in_vault("Work", "sA:x", "Mail", "one")], true, false, 1_000).unwrap();
    let edited = keys.synced_name_of("vs_test", "sA:x").unwrap();
    let prov = keys.provenance(&edited).unwrap();
    keys.set_provenance(&edited, &Provenance { sync_state: SyncState::Pending, ..prov }).unwrap();
    keys.queue_writeback("vs_test", &edited, "upsert", None, 1_500).unwrap();
    reconcile(&keys, &bw, SALT, &[in_vault("Work", "sB:x", "Mail", "one")], true, false, 2_000).unwrap();
    let live = keys.synced_name_of("vs_test", "sB:x").unwrap();
    let done = reconcile(&keys, &src, SALT, &[in_vault("Work", "vA:x", "Mail", "one")], true, false, 3_000).unwrap();
    assert_eq!((done.added, done.tombstoned, done.unchanged), (0, 0, 1), "{done:?}");
    assert_eq!(keys.synced_name_of("vs_test", "vA:x").unwrap(), live);
    let left = keys.provenance(&edited).unwrap();
    assert_eq!((left.external_id.as_str(), left.sync_state), ("sA:x", SyncState::Conflict), "the owner's to settle, as before");
    assert!(keys.writeback_of("vs_test", &edited).is_some());

    // One in the pull by its own id is no other's.
    let keys = at("exact");
    reconcile(&keys, &src, SALT, &[in_vault("Work", "vA:x", "Mail", "one")], true, false, 1_000).unwrap();
    let done = reconcile(&keys, &src, SALT, &[in_vault("Work", "vA:x", "Mail", "one"), in_vault("Home", "vB:x", "Mail", "two")], true, false, 2_000).unwrap();
    assert_eq!((done.added, done.unchanged, done.tombstoned), (1, 1, 0), "{done:?}");

    // A pull that left a vault out says nothing of what is in it.
    let keys = at("hidden");
    reconcile(&keys, &src, SALT, &[in_vault("Work", "vA:x", "Mail", "one")], true, false, 1_000).unwrap();
    let done = reconcile(&keys, &src, SALT, &[in_vault("Home", "vB:x", "Mail", "two")], false, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned), (1, 0), "{done:?}");
    assert_eq!(keys.provenance("pp/mail").unwrap().external_id, "vA:x");

    // No other manager's ids are read so.
    let keys = at("bitwarden");
    reconcile(&keys, &bw, SALT, &[in_vault("Work", "sOld:x", "Mail", "one")], true, false, 1_000).unwrap();
    let done = reconcile(&keys, &bw, SALT, &[in_vault("Work", "vA:x", "Mail", "one")], true, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned), (1, 1), "{done:?}");
}

/// A two-way Proton Pass source of `vault` alone, connected and holding
/// `items`, pulled once.
async fn synced_proton(h: &Hub, vault: &str, items: Vec<ExternalItem>) -> String {
    let added = h
        .owner("vault.source_add", json!({ "provider": "proton_pass", "label": vault, "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "scope": { "vaults": [vault] }, "credential": "pst_0123456789" }))
        .await
        .unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    let salt = open_source(&h.hub.way.keys, &id).unwrap().salt;
    for item in items {
        adapters().proton.put_upstream(&salt, item.with(|i| i.vault = Some(vault.to_owned())));
    }
    sync(h, &id, "pull").await;
    id
}

async fn save(h: &Hub, name: &str, label: &str, value: Value) -> Result<Applied, Rejected> {
    h.owner("secret.save", json!({ "name": name, "kind": "password", "label": label, "value": value.to_string(), "replace": true })).await
}

/// On a hub, a changed token: a login keeps its name, the access the owner
/// gave it, its code and the edit it owes, which goes to the item it is now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_proton_token_keeps_each_logins_access_and_edits() {
    let _one = ONE_AT_A_TIME.lock().await;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-rotate").await;
    let keys = &h.hub.way.keys;
    let bank = |id: &str| login(id, "Bank", "upstream").with(|i| i.totp_uri = Some(format!("otpauth://totp/Bank:alice?secret={SEED}")));
    let id = synced_proton(&h, "Rotate", vec![bank("shareOld:r1")]).await;
    let name = keys.synced_name_of(&id, "shareOld:r1").unwrap();
    h.owner("secret.set_policy", json!({ "secret": name, "assistant": { "mode": "ask_each_time" }, "allow_domains": ["bank.com"] })).await.unwrap();
    let policy = || async { serde_json::to_value(h.workspace().await.vault_policies.iter().find(|policy| policy.secret == name).unwrap()).unwrap() };
    let before = policy().await;
    save(&h, &name, "Bank (joint)", json!({ "username": "alice@example.com", "password": "upstream", "urls": ["https://bank.com/login"] })).await.unwrap();

    proton.remove_upstream("shareOld:r1");
    let salt = open_source(keys, &id).unwrap().salt;
    proton.put_upstream(&salt, bank("vRotate:r1").with(|i| i.vault = Some("Rotate".into())));
    h.owner("vault.source_update", json!({ "id": id, "credential": "pst_another_0123" })).await.unwrap();
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["pushed"].as_u64(), ran["tombstoned"].as_u64(), ran["conflicts"].as_u64()), (Some(1), Some(0), Some(0)), "{ran}");
    let rows = keys.synced_items(&id);
    assert_eq!(rows.iter().map(|(name, prov)| (name.as_str(), prov.external_id.as_str(), prov.sync_state)).collect::<Vec<_>>(), [(name.as_str(), "vRotate:r1", SyncState::Synced)]);
    assert_eq!(proton.vault.lock().unwrap().items["vRotate:r1"].label, "Bank (joint)");
    assert_eq!(policy().await, before);
    assert!(h.owner("secret.totp_code", json!({ "name": name })).await.is_ok(), "its code is still read");
}

/// A change Proton Pass would refuse is refused as it is saved, by its code
/// and in words, and nothing of it is kept or owed; a name and a website added
/// go. One given up on from before is let go by keeping upstream's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_proton_never_writes_is_refused_as_it_is_saved() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("proton-refused").await;
    let keys = &h.hub.way.keys;
    let id = synced_proton(&h, "Refused", vec![login("vRefused:s1", "Shop", "upstream").with(|i| i.notes = Some("kept there".into()))]).await;
    let name = keys.synced_name_of(&id, "vRefused:s1").unwrap();
    let before = (keys.provenance(&name), keys.try_secret_raw(&name).unwrap());
    let value = |password: &str, urls: &[&str]| json!({ "username": "alice@example.com", "password": password, "urls": urls });
    const SITE: &str = "https://shop.com/login";
    let with = |field: &str, text: &str| {
        let mut value = value("upstream", &[SITE]);
        value[field] = json!(text);
        value
    };
    for (change, code) in [
        (value("another-0123", &[SITE]), "pass_cli_cannot_update_secret_fields"),
        (with("username", "bob"), "pass_cli_cannot_update_secret_fields"),
        (with("notes", "a new note"), "pass_cli_cannot_update_secret_fields"),
        (with("totp_uri", &format!("otpauth://totp/Shop?secret={SEED}")), "pass_cli_cannot_update_secret_fields"),
        (value("upstream", &["https://other.shop.com"]), "pass_cli_cannot_remove_urls"),
    ] {
        let refused = format!("{:?}", save(&h, &name, "Renamed too", change).await.expect_err(code));
        assert!(refused.contains(code) && refused.contains("Proton Pass takes") && !refused.contains("another-0123"), "{refused}");
        assert_eq!((keys.provenance(&name), keys.try_secret_raw(&name).unwrap()), before, "nothing kept");
        assert_eq!(keys.secret_typed(&name).unwrap().label.as_deref(), Some("Shop"));
        assert!(owed(&h, &id).is_empty(), "nothing owed");
    }
    save(&h, &name, "Shop (new)", value("upstream", &[SITE, "https://pay.shop.com"])).await.expect("a name and a website added, its note kept unshown");
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    let there = adapters().proton.vault.lock().unwrap().items["vRefused:s1"].clone();
    assert_eq!((there.label.as_str(), there.urls.len(), there.notes.as_deref()), ("Shop (new)", 2, Some("kept there")));

    // Kept from before it was refused: failed for good.
    let both = [SITE, "https://pay.shop.com"];
    let stuck = login("x", "Shop (new)", "stuck-local").with(|i| {
        i.urls = both.map(str::to_owned).to_vec();
        i.notes = Some("kept there".into());
    });
    let sealed = normalize(&stuck).unwrap();
    let prov = keys.provenance(&name).unwrap();
    keys.put_synced_secret(&name, &sealed.sealed, 1, &sealed.typed, &Provenance { sync_state: SyncState::Pending, ..prov }).unwrap();
    keys.queue_writeback(&id, &name, "upsert", None, 1).unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:pass_cli_cannot_update_secret_fields" })).await;
    sync(&h, &id, "push").await;
    assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Failed);
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("pass_cli_cannot_update_secret_fields"));
    // A new name on it goes no further: its password is still not upstream's.
    let refused = format!("{:?}", save(&h, &name, "Shop (again)", value("stuck-local", &both)).await.expect_err("still stuck"));
    assert!(refused.contains("pass_cli_cannot_update_secret_fields"), "{refused}");
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
    assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Synced);
    assert!(keys.try_secret_raw(&name).unwrap().unwrap().0.contains("upstream"));
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.pending_writebacks, now.last_error_code), (0, 0, None));
}

/// A login edited here and deleted in Proton Pass is made there again only
/// where it can be: one with a note is refused as the owner says so, still in
/// conflict, and let go by keeping upstream's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_proton_cannot_make_again_stays_in_conflict() {
    let _one = ONE_AT_A_TIME.lock().await;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-again").await;
    let keys = &h.hub.way.keys;
    let id = synced_proton(&h, "Again", vec![login("vAgain:n1", "Noted", "upstream").with(|i| i.notes = Some("a note".into())), login("vAgain:p1", "Plain", "upstream")]).await;
    let names = ["vAgain:n1", "vAgain:p1"].map(|external| keys.synced_name_of(&id, external).unwrap());
    for (name, site) in names.iter().zip(["noted", "plain"]) {
        save(&h, name, "Renamed", json!({ "username": "alice@example.com", "password": "upstream", "urls": [format!("https://{site}.com/login")] })).await.unwrap();
    }
    proton.remove_upstream("vAgain:n1");
    proton.remove_upstream("vAgain:p1");
    sync(&h, &id, "pull").await;
    let [noted, plain] = &names;
    let refused = format!("{:?}", h.owner("vault.conflict_resolve", json!({ "name": noted, "resolution": "push_local" })).await.expect_err("no note is made there"));
    assert!(refused.contains("pass_cli_cannot_write_notes"), "{refused}");
    assert_eq!(keys.provenance(noted).unwrap().sync_state, SyncState::Conflict);
    h.owner("vault.conflict_resolve", json!({ "name": plain, "resolution": "push_local" })).await.unwrap();
    assert_eq!(keys.provenance(plain).unwrap().sync_state, SyncState::Synced);
    assert!(keys.provenance(plain).unwrap().external_id.starts_with("mem-"), "made there again");
    h.owner("vault.conflict_resolve", json!({ "name": noted, "resolution": "keep_upstream" })).await.unwrap();
    assert!(keys.provenance(noted).unwrap().tombstoned());
}

/// Where the hub does not say `vault_sync_dashlane`, Dashlane is not found,
/// added or synced, by the owner or on a schedule; one kept from before is
/// still there to read, and to disconnect.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dashlane_waits_for_its_feature() {
    let _one = ONE_AT_A_TIME.lock().await;
    let dashlane = adapters().dashlane.clone();
    let probed = |applied: Applied| {
        let Output::VaultSourcesProbed { found } = applied.output else { panic!() };
        found.into_iter().map(|seen| seen.provider).collect::<BTreeSet<_>>()
    };
    let add = json!({ "provider": "dashlane", "label": "Dashlane", "locality": "hub", "mode": "jit_metadata", "schedule": { "every": "6h" }, "scope": { "vaults": ["Gated"] }, "credential": "dls_0123456789" });

    let on = Hub::start_with("dashlane-on", Some("vault_sync_ui,vault_sync_dashlane")).await;
    let looked = || DASHLANE_PROBES.load(std::sync::atomic::Ordering::Relaxed);
    let before = looked();
    let offered = |dashlane: bool| -> BTreeSet<_> { VaultProvider::ALL.into_iter().filter(|provider| *provider != VaultProvider::ApplePasswords && (dashlane || *provider != VaultProvider::Dashlane)).collect() };
    assert_eq!(probed(on.owner("vault.source_probe", json!({})).await.unwrap()), offered(true));
    assert_eq!(looked(), before + 1, "the premise: a look is counted");
    assert_eq!(probed(on.owner("vault.source_probe", json!({ "provider": "dashlane" })).await.unwrap()), [VaultProvider::Dashlane].into());
    on.owner("vault.source_add", add.clone()).await.expect("on: added");
    let unknown = json!({ "provider": "lastpass", "label": "Another", "locality": "hub" });
    assert!(format!("{:?}", on.owner("vault.source_add", unknown.clone()).await.expect_err("no manager of ours")).contains("dashlane"));

    // Password manager sync itself does not bring it.
    let h = Hub::start_with("dashlane-off", Some("vault_sync_ui")).await;
    let keys = &h.hub.way.keys;
    let before = looked();
    assert_eq!(probed(h.owner("vault.source_probe", json!({})).await.unwrap()), offered(false), "every other is told as ever");
    assert!(probed(h.owner("vault.source_probe", json!({ "provider": "dashlane" })).await.unwrap()).is_empty());
    assert_eq!(probed(h.owner("vault.source_probe", json!({ "provider": "keeper" })).await.unwrap()), [VaultProvider::Keeper].into());
    assert_eq!(looked(), before, "its CLI is never run to look for it");
    let refused = h.owner("vault.source_add", add.clone()).await.expect_err("not yet");
    assert_eq!(refused, Rejected::invalid("Dashlane is not available yet"));
    assert!(h.workspace().await.vault_sources.is_empty());
    assert!(!format!("{:?}", h.owner("vault.source_add", unknown).await.expect_err("no manager of ours")).contains("dashlane"));

    // Past the hub's own check, as one kept from a hub that said it.
    let id = "vs_00000000000000d1".to_owned();
    let mut before: v::VaultSourceAdd = serde_json::from_value(add).unwrap();
    before.id = Some(id.clone());
    before.credential = None;
    before.has_credential = true;
    seal_source(keys, &id, Some("dls_0123456789"), 1).unwrap();
    h.hub.way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceAdd(before))).await.unwrap();
    let typed = Typed { kind: SecretKind::Password, label: Some("Old".into()), meta: None };
    keys.put_synced_secret("dl/gated/old", JIT_SEALED, 1, &typed, &Provenance { source_id: id.clone(), external_id: "g1".into(), vault: Some("Gated".into()), ..Default::default() }).unwrap();
    let pulls = dashlane.vault.lock().unwrap().pulls;
    let source = h.hub.way.vault_source(&id).await.unwrap();
    assert!(pull_due(&source.status, h.hub.way.clock.now()), "the premise: due");
    for _ in 0..2 {
        h.hub.way.vault_sync_tick().await;
        h.clock.advance(24 * 3600 * 1000);
    }
    assert_eq!(h.owner("vault.source_sync", json!({ "id": id })).await.expect_err("not yet"), Rejected::invalid("Dashlane is not available yet"));
    let report = h.hub.way.run_source(&source, v::SyncRunMode::Both, Asked::Owner { allow_mass: false }, None).await;
    assert_eq!(report.error.as_deref(), Some("provider_unavailable"));
    assert_eq!(dashlane.vault.lock().unwrap().pulls, pulls, "never run");
    assert_eq!(h.workspace().await.vault_sources[0].status, source.status, "and nothing said against it");
    assert!(h.list(json!({})).await.to_string().contains("dl/gated/old"), "still listed");
    let gone = h.owner("vault.source_delete", json!({ "id": id })).await.expect("still disconnected");
    assert!(matches!(gone.output, Output::VaultSourceDeleted { items_dropped: 1, .. }), "{:?}", gone.output);
    assert!(h.workspace().await.vault_sources.is_empty() && keys.provenance("dl/gated/old").is_none());
}

/// Apple Passwords is not found, added or synced, by the owner or on a
/// schedule, whatever the hub's features; a source kept from before is still
/// there to read, and to disconnect with its items.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn apple_passwords_is_never_synced_and_one_kept_is_let_go() {
    const OFF: &str = "Apple Passwords is not offered for Vault sync";
    let _one = ONE_AT_A_TIME.lock().await;
    let apple = adapters().apple.clone();
    let h = Hub::start_with("apple-kept", Some("vault_sync_ui,vault_sync_dashlane")).await;
    let keys = &h.hub.way.keys;
    let Output::VaultSourcesProbed { found } = h.owner("vault.source_probe", json!({ "provider": "apple_passwords" })).await.unwrap().output else { panic!() };
    assert!(found.is_empty(), "{found:?}");
    let node = match h.owner("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "af".repeat(32)) })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let add = json!({ "provider": "apple_passwords", "label": "Apple Passwords", "locality": "machine_pool", "machine_pool": [node], "schedule": { "every": "6h" }, "settings": { "mode": "bridge" }, "scope": { "allow_domains": ["example.com"] } });
    assert_eq!(h.owner("vault.source_add", add.clone()).await.expect_err("never offered"), Rejected::invalid(OFF));
    assert!(h.workspace().await.vault_sources.is_empty());
    let unknown = format!("{:?}", h.owner("vault.source_add", json!({ "provider": "lastpass", "label": "Another", "locality": "hub" })).await.expect_err("no manager of ours"));
    assert!(unknown.contains("onepassword") && !unknown.contains("apple_passwords"), "{unknown}");

    // Past the hub's own check, as one kept from a hub that synced it.
    let id = "vs_00000000000000a1".to_owned();
    let mut before: v::VaultSourceAdd = serde_json::from_value(add).unwrap();
    before.id = Some(id.clone());
    seal_source(keys, &id, None, 1).unwrap();
    h.hub.way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceAdd(before))).await.unwrap();
    let typed = Typed { kind: SecretKind::Password, label: Some("Old".into()), meta: None };
    keys.put_synced_secret("apw/old", JIT_SEALED, 1, &typed, &Provenance { source_id: id.clone(), external_id: "a1".into(), ..Default::default() }).unwrap();
    let pulls = apple.vault.lock().unwrap().pulls;
    let source = h.hub.way.vault_source(&id).await.unwrap();
    assert!(pull_due(&source.status, h.hub.way.clock.now()), "the premise: due");
    for _ in 0..2 {
        h.hub.way.vault_sync_tick().await;
        h.clock.advance(24 * 3600 * 1000);
    }
    assert_eq!(h.owner("vault.source_sync", json!({ "id": id })).await.expect_err("never synced"), Rejected::invalid(OFF));
    let report = h.hub.way.run_source(&source, v::SyncRunMode::Both, Asked::Owner { allow_mass: false }, None).await;
    assert_eq!(report.error.as_deref(), Some("provider_unavailable"));
    assert_eq!(apple.vault.lock().unwrap().pulls, pulls, "never run");
    assert_eq!(h.workspace().await.vault_sources[0].status, source.status, "and nothing said against it");
    assert!(h.list(json!({})).await.to_string().contains("apw/old"), "still listed");
    let gone = h.owner("vault.source_delete", json!({ "id": id })).await.expect("still disconnected");
    assert!(matches!(gone.output, Output::VaultSourceDeleted { items_dropped: 1, .. }), "{:?}", gone.output);
    assert!(h.workspace().await.vault_sources.is_empty() && keys.provenance("apw/old").is_none());
}

/// What `resolution` of `name`'s conflict is refused with.
async fn unsettled(h: &Hub, name: &str, resolution: &str) -> String {
    format!("{:?}", h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": resolution })).await.expect_err("refused"))
}

const PAY: &str = "https://pay.example.com/";
const HELP: &str = "https://help.example.com/";
const COMMA: &str = "https://example.com/a,b";

fn with_urls(id: &str, label: &str, password: &str, urls: &[&str]) -> ExternalItem {
    login(id, label, password).with(|i| i.urls = urls.iter().map(|url| (*url).to_owned()).collect())
}

fn value_with(password: &str, urls: &[&str]) -> Value {
    json!({ "username": "alice@example.com", "password": password, "urls": urls })
}

/// A login Proton Pass still has, in conflict: what cannot be written over it
/// is refused as the owner says to, told by upstream's own websites, still in
/// conflict with nothing more owed; what can be goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_proton_cannot_take_is_refused_as_it_is_settled() {
    const SITE: &str = "https://example.com/login";
    let _one = ONE_AT_A_TIME.lock().await;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-settle").await;
    let keys = &h.hub.way.keys;
    let ids = ["secret", "both", "comma", "unknown", "fine"].map(|one| format!("vSettle:{one}"));
    let items = ids.iter().map(|id| with_urls(id, &id[8..], "one", &[SITE])).collect();
    let id = synced_proton(&h, "Settle", items).await;
    let salt = open_source(keys, &id).unwrap().salt;
    let names = ids.clone().map(|external| keys.synced_name_of(&id, &external).unwrap());
    let [secret, both, comma, unknown, fine] = &names;
    let there = |n: usize, password: &str, urls: &[&str]| proton.put_upstream(&salt, with_urls(&ids[n], &ids[n][8..], password, urls).with(|i| i.vault = Some("Settle".into())));

    // A password changed here from before that was refused, and there too.
    let sealed = normalize(&with_urls("x", "secret", "local-0123", &[SITE])).unwrap();
    let prov = keys.provenance(secret).unwrap();
    keys.put_synced_secret(secret, &sealed.sealed, 1, &sealed.typed, &Provenance { sync_state: SyncState::Pending, ..prov }).unwrap();
    keys.queue_writeback(&id, secret, "upsert", None, 1).unwrap();
    there(0, "two", &[SITE]);
    // A website added on both sides: ours has not theirs.
    save(&h, both, "both", value_with("one", &[SITE, PAY])).await.unwrap();
    there(1, "one", &[SITE, HELP]);
    // Renamed here and gone there; then, with nothing there to ask of, a
    // website no patch writes added; and back there, changed.
    save(&h, comma, "comma (new)", value_with("one", &[SITE])).await.unwrap();
    proton.remove_upstream(&ids[2]);
    save(&h, unknown, "unknown", value_with("one", &[SITE, PAY])).await.unwrap();
    there(3, "two", &[SITE]);
    save(&h, fine, "fine", value_with("one", &[SITE, PAY])).await.unwrap();
    there(4, "two", &[SITE, "android://com.example"]);
    sync(&h, &id, "pull").await;
    save(&h, comma, "comma (new)", value_with("one", &[SITE, COMMA])).await.unwrap();
    there(2, "two", &[SITE]);
    sync(&h, &id, "pull").await;
    // One in conflict since before upstream's side was noted.
    let prov = keys.provenance(unknown).unwrap();
    keys.set_provenance(unknown, &Provenance { upstream_meta: None, ..prov }).unwrap();

    for (name, code) in [(secret, "pass_cli_cannot_update_secret_fields"), (both, "pass_cli_cannot_remove_urls"), (comma, "url_with_comma"), (unknown, "pass_cli_cannot_remove_urls")] {
        let before = keys.provenance(name).unwrap();
        assert_eq!((before.sync_state, before.external_hash.is_some()), (SyncState::Conflict, true), "{name}: the premise");
        let queued = keys.writeback_of(&id, name);
        let refused = unsettled(&h, name, "push_local").await;
        assert!(refused.contains(code), "{name}: {refused}");
        assert_eq!((keys.provenance(name).unwrap(), keys.writeback_of(&id, name)), (before, queued), "{name}: as it was");
    }
    let pushes = proton.vault.lock().unwrap().pushes;
    h.owner("vault.conflict_resolve", json!({ "name": fine, "resolution": "push_local" })).await.expect("a website added is taken");
    assert_eq!(keys.provenance(fine).unwrap().sync_state, SyncState::Synced);
    {
        let vault = proton.vault.lock().unwrap();
        assert_eq!(vault.pushes, pushes + 1, "and no other");
        assert!(vault.items[&ids[4]].urls.iter().any(|url| url == PAY) && vault.items[&ids[4]].password == "two");
    }
    // With theirs added to ours, it goes too.
    save(&h, both, "both", value_with("one", &[SITE, PAY, HELP])).await.expect("nothing of theirs left out");
    h.owner("vault.conflict_resolve", json!({ "name": both, "resolution": "push_local" })).await.expect("taken");
    for name in [secret, comma, unknown] {
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
        assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains("two"), "{name}: upstream's");
    }
    let now = status(&h, &id).await;
    assert_eq!((now.conflict_count, now.failed_writebacks, now.pending_writebacks), (0, 0, 0));
}

/// Websites changed again before the first change is sent are told against
/// what Proton Pass has, not against what is kept here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn websites_changed_again_are_told_against_protons() {
    const SITE: &str = "https://example.com/login";
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("proton-websites").await;
    let keys = &h.hub.way.keys;
    let ids = ["again", "lost", "comma", "theirs"].map(|one| format!("vWeb:{one}"));
    let mut items: Vec<ExternalItem> = ids.iter().map(|id| with_urls(id, &id[5..], "one", &[SITE, HELP])).collect();
    items[3].urls.push(COMMA.into());
    let id = synced_proton(&h, "Web", items).await;
    let names = ids.clone().map(|external| keys.synced_name_of(&id, &external).unwrap());
    let [again, lost, comma, theirs] = &names;

    // One added, then another in its place: upstream never had the first.
    save(&h, again, "again", value_with("one", &[SITE, HELP, PAY])).await.unwrap();
    save(&h, again, "again", value_with("one", &[SITE, HELP, "https://shop.example.com/"])).await.expect("nothing upstream has is let go");
    let refused = format!("{:?}", save(&h, again, "again", value_with("one", &[SITE, PAY])).await.expect_err("one it has is"));
    assert!(refused.contains("pass_cli_cannot_remove_urls"), "{refused}");

    // Kept from before it was refused, neither goes further by a new name.
    for (name, label, urls, code) in [(lost, "lost", vec![SITE], "pass_cli_cannot_remove_urls"), (comma, "comma", vec![SITE, HELP, COMMA], "url_with_comma")] {
        let sealed = normalize(&with_urls("x", label, "one", &urls)).unwrap();
        let prov = keys.provenance(name).unwrap();
        keys.put_synced_secret(name, &sealed.sealed, 1, &sealed.typed, &Provenance { sync_state: SyncState::Failed, ..prov }).unwrap();
        let refused = format!("{:?}", save(&h, name, "Renamed", value_with("one", &urls)).await.expect_err(code));
        assert!(refused.contains(code), "{name}: {refused}");
        save(&h, name, "Renamed", value_with("one", &[SITE, HELP])).await.expect("put right, it goes");
    }
    // One upstream has already is no website added.
    save(&h, theirs, "theirs", value_with("one", &[SITE, HELP, COMMA, PAY])).await.expect("its comma is Proton's own");
    save(&h, theirs, "Renamed", value_with("one", &[SITE, HELP, COMMA, PAY])).await.expect("and still, once changed here");
    let pushed = sync(&h, &id, "push").await;
    assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64()), (Some(4), Some(0)), "{pushed}");
}

/// Of more websites than are looked among, or with one of them missing, what
/// was last synced is not told.
#[test]
fn urls_as_last_synced_are_told_by_their_fingerprint() {
    let urls = |n: std::ops::Range<usize>| n.map(|n| format!("https://h{n:02}.example.com/")).collect::<Vec<_>>();
    let synced = |urls: Vec<String>| field_hashes(SALT, &ExternalItem::new("a", "A").with(|i| i.urls = urls));
    assert_eq!(urls_as_synced(SALT, &urls(0..5), &synced(urls(1..3))), Some(urls(1..3)));
    assert_eq!(urls_as_synced(SALT, &urls(0..5), &synced(Vec::new())), Some(Vec::new()));
    assert_eq!(urls_as_synced(SALT, &["HTTPS://H01.example.com".to_owned()], &synced(urls(1..2))), Some(urls(1..2)));
    assert_eq!(urls_as_synced(SALT, &urls(0..5), &synced(urls(4..6))), None, "one is missing");
    assert_eq!(urls_as_synced(SALT, &urls(0..40), &synced(urls(20..21))), None);
    assert_eq!(urls_as_synced(b"another key", &urls(0..5), &synced(urls(1..3))), None);
    assert_eq!(urls_as_synced(SALT, &urls(0..5), "not kept"), None);
}

/// 1Password, which changes no item it has, refuses its side of a conflict
/// written over as it is settled, as it refuses the change itself; a manager
/// that takes any change takes one whose other side was never noted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_manager_that_edits_nothing_refuses_a_conflict_pushed_over_it() {
    use pill_vault_sync::memory::{EDITS_REFUSED, MEMORY_EDITS};
    let h = Hub::start("settle-1password").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "Settle1p", &["Both"]).await;
    let name = &names[0];
    edit(&h, name, "local-edit").await.unwrap();
    let salt = open_source(keys, &id).unwrap().salt;
    adapters().onepassword.put_upstream(&salt, login("Settle1p-Both", "Both", "upstream-two").with(|i| i.vault = Some("Settle1p".into())));
    sync(&h, &id, "pull").await;
    set(&h, &id, json!({ MEMORY_EDITS: "never" })).await;
    let before = (keys.provenance(name).unwrap(), keys.writeback_of(&id, name));
    assert_eq!(before.0.sync_state, SyncState::Conflict);
    let refused = unsettled(&h, name, "push_local").await;
    assert!(refused.contains(EDITS_REFUSED), "{refused}");
    assert_eq!((keys.provenance(name).unwrap(), keys.writeback_of(&id, name)), before, "still in conflict, never failed");

    set(&h, &id, json!({})).await;
    keys.set_provenance(name, &Provenance { upstream_meta: None, ..before.0 }).unwrap();
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.expect("taken");
    assert_eq!(adapters().onepassword.vault.lock().unwrap().items["Settle1p-Both"].password, "local-edit");
    assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Synced);
}

// ---------------------------------------------------------------- VS-4R4

fn keys_at(name: &str) -> Keys {
    let dir = scratch(&format!("vs4r4-{name}"));
    Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()
}

/// Everything kept of a source's items: what must not change of those in a
/// vault that is lost.
fn rows_of(keys: &Keys, vault: &str) -> Vec<(String, Provenance, Option<QueuedWriteback>, String)> {
    let of_vault = |prov: &Provenance| prov.external_id.split_once(':').is_some_and(|(id, _)| id == vault);
    keys.synced_items("vs_test").into_iter().filter(|(_, prov)| of_vault(prov)).map(|(name, prov)| (name.clone(), prov, keys.writeback_of("vs_test", &name), keys.try_secret_raw(&name).unwrap().unwrap().0)).collect()
}

/// An item kept, changed here: `state`, its write-back owed.
fn changed_here(keys: &Keys, id: &str, label: &str, state: SyncState) -> String {
    let name = keys.synced_name_of("vs_test", id).unwrap();
    let prov = keys.provenance(&name).unwrap();
    let kept = item_of(&keys.try_secret_raw(&name).unwrap().unwrap().0, id, &keys.secret_typed(&name).unwrap()).unwrap();
    let renamed = normalize(&kept.with(|i| i.label = label.into())).unwrap();
    keys.put_synced_secret(&name, &renamed.sealed, 1_500, &renamed.typed, &Provenance { sync_state: state, ..prov }).unwrap();
    keys.queue_writeback("vs_test", &name, "upsert", None, 1_500).unwrap();
    name
}

/// A vault the token opens no more: each of its logins is left exactly as it
/// was, whatever it was in the middle of, while the other vaults' go on being
/// synced. Back, or let go by the owner, the source is well again.
#[test]
fn a_lost_vaults_logins_are_left_as_they_are() {
    let src = proton_source();
    let work = || in_vault("Work", "vWork:w1", "Mail", "one");
    let home: Vec<ExternalItem> = ["Bank", "Edited", "Failed", "Both"].iter().map(|label| in_vault("Home", &format!("vHome:{label}"), label, "one")).collect();
    let start = |name: &str| {
        let keys = keys_at(name);
        let all: Vec<ExternalItem> = [work(), in_vault("Work", "vWork:w2", "Wiki", "one")].into_iter().chain(home.clone()).collect();
        assert_eq!(reconcile_listed(&keys, &src, &all, &["vWork", "vHome"], false, 1_000).added, 6);
        changed_here(&keys, "vHome:Edited", "Edited (mine)", SyncState::Pending);
        changed_here(&keys, "vHome:Failed", "Failed (mine)", SyncState::Failed);
        changed_here(&keys, "vHome:Both", "Both (mine)", SyncState::Conflict);
        keys
    };

    // One of two, and every one.
    for (case, items, listed, tombstoned) in [("one", vec![work().with(|i| i.password = "two".into())], &["vWork", "shareWork=="][..], 1), ("all", vec![], &[][..], 0)] {
        let keys = start(&format!("lost-{case}"));
        let before = (rows_of(&keys, "vHome"), rows_of(&keys, "vWork"));
        for at in [2_000, 3_000, 4_000 + v::VAULT_TOMBSTONE_GRACE_MS / 2] {
            let done = reconcile_listed(&keys, &src, &items, listed, false, at);
            assert!(done.missing_vault && !done.guarded && done.pruned.is_empty(), "{case} at {at}: {done:?}");
            assert_eq!((done.tombstoned, done.conflicts), (if at == 2_000 { tombstoned } else { 0 }, 0), "{case} at {at}");
            assert_eq!(rows_of(&keys, "vHome"), before.0, "{case} at {at}");
        }
        if case == "all" {
            assert_eq!(rows_of(&keys, "vWork"), before.1);
        } else {
            assert!(keys.try_secret_raw("pp/mail").unwrap().unwrap().0.contains("two"), "a vault it does open is synced");
            assert!(keys.provenance("pp/wiki").unwrap().tombstoned(), "one deleted there is let go");
        }
        // Back: as if it had never been away.
        let all: Vec<ExternalItem> = [work()].into_iter().chain(home.clone()).collect();
        let done = reconcile_listed(&keys, &src, &all, &["vWork", "vHome"], false, 5_000 + v::VAULT_TOMBSTONE_GRACE_MS / 2);
        assert!(!done.missing_vault && done.added == 0, "{case}: {done:?}");
        let states: Vec<SyncState> = ["bank", "edited", "failed", "both"].iter().map(|slug| keys.provenance(&format!("pp/{slug}")).unwrap().sync_state).collect();
        assert_eq!(states, [SyncState::Synced, SyncState::Pending, SyncState::Failed, SyncState::Pending], "{case}");
        assert_eq!(keys.writebacks("vs_test").len(), 3, "{case}: still owed");
    }

    // Deleted for good, and the owner says so: let go as any, an edit made
    // here his to settle; and none of it halts a later pull.
    let keys = start("allowed");
    let done = reconcile_listed(&keys, &src, &[work()], &["vWork"], true, 2_000);
    assert_eq!((done.missing_vault, done.guarded, done.tombstoned, done.conflicts), (false, false, 2, 2), "{done:?}");
    assert!(keys.provenance("pp/bank").unwrap().tombstoned() && keys.writeback_of("vs_test", "pp/edited").is_some());
    for at in [3_000, 4_000] {
        let done = reconcile_listed(&keys, &src, &[work()], &["vWork"], false, at);
        assert_eq!((done.missing_vault, done.tombstoned), (false, 0), "at {at}: {done:?}");
        for slug in ["edited", "failed", "both"] {
            assert!(gone_in_conflict(&keys.provenance(&format!("pp/{slug}")).unwrap()), "{slug} at {at}");
        }
    }

    // A pull that is not whole, or of a manager that lists no vaults, says
    // nothing of a lost one.
    let keys = start("untold");
    let before = rows_of(&keys, "vHome");
    let listed = BTreeSet::from(["vWork".to_owned()]);
    let partial = PulledItems { salt: SALT, items: &[], complete: false, writeback: true, vaults_listed: Some(&listed) };
    let done = super::reconcile(&keys, &src, &partial, false, None, 2_000).unwrap();
    assert_eq!((done.missing_vault, done.tombstoned), (false, 0));
    assert_eq!(rows_of(&keys, "vHome"), before);
    assert!(!reconcile(&keys, &src, SALT, &[work()], true, false, 3_000).unwrap().missing_vault);
    assert!(keys.provenance("pp/bank").unwrap().tombstoned(), "as every other manager's");

    // An id that names no vault is lost only with every one of them.
    let keys = keys_at("bare");
    reconcile(&keys, &src, SALT, &[in_vault("Work", "bare", "Mail", "one")], true, false, 1_000).unwrap();
    assert!(reconcile_listed(&keys, &src, &[], &[], false, 2_000).missing_vault);
    let done = reconcile_listed(&keys, &src, &[], &["vWork"], false, 3_000);
    assert_eq!((done.missing_vault, done.tombstoned), (false, 1), "{done:?}");
}

/// The mass guard counts the vaults the token opens: a lost one never sets it
/// off nor hides what it is for.
#[test]
fn a_lost_vault_neither_sets_off_nor_hides_the_mass_guard() {
    let src = proton_source();
    let many = |vault: &str, n: usize| -> Vec<ExternalItem> { (0..n).map(|i| in_vault(vault, &format!("v{vault}:{i}"), &format!("{vault} {i}"), "pw")).collect() };
    let (work, home) = (many("Work", 30), many("Home", 40));
    let all: Vec<ExternalItem> = work.iter().chain(&home).cloned().collect();
    for (case, left, guarded, tombstoned) in [("lost alone", 30, false, 0), ("a few gone", 28, false, 2), ("nearly all gone", 2, true, 0)] {
        let keys = keys_at(&format!("guard-{left}"));
        reconcile_listed(&keys, &src, &all, &["vWork", "vHome"], false, 1_000);
        let done = reconcile_listed(&keys, &src, &work[..left], &["vWork"], false, 2_000);
        assert_eq!((done.missing_vault, done.guarded, done.tombstoned), (true, guarded, tombstoned), "{case}: {done:?}");
        assert_eq!(counts(&keys, "vs_test").0, 70 - tombstoned, "{case}");
        // Both vaults there, all but a few gone from both: held as ever.
        let done = reconcile_listed(&keys, &src, &all[..2], &["vWork", "vHome"], false, 3_000);
        assert_eq!((done.missing_vault, done.guarded, done.tombstoned), (false, true, 0), "{case}: {done:?}");
        let done = reconcile_listed(&keys, &src, &work[..2], &["vWork"], true, 4_000);
        assert_eq!((done.missing_vault, done.guarded, done.tombstoned), (false, false, 68 - tombstoned), "{case}: the owner's word lifts both");
    }
    // A source is as large as all it keeps, lost or not; how much of it is
    // gone is told of the vaults still open.
    for (lost, open, left, guarded) in [(4, 19, 0, true), (15, 10, 0, true), (30, 30, 0, true), (4, 19, 18, false), (4, 15, 0, false), (24, 0, 0, false)] {
        let keys = keys_at(&format!("floor-{lost}-{open}-{left}"));
        let (work, home) = (many("Work", open), many("Home", lost));
        let all: Vec<ExternalItem> = work.iter().chain(&home).cloned().collect();
        reconcile_listed(&keys, &src, &all, &["vWork", "vHome"], false, 1_000);
        let done = reconcile_listed(&keys, &src, &work[..left], &["vWork"], false, 2_000);
        let gone = if guarded { 0 } else { (open - left) as u32 };
        assert_eq!((done.missing_vault, done.guarded, done.tombstoned), (true, guarded, gone), "{lost} lost, {left} of {open} left: {done:?}");
        assert_eq!(rows_of(&keys, "vHome").iter().filter(|(_, prov, _, _)| !prov.tombstoned()).count(), lost);
    }
}

/// A vault the owner himself took out of the source is not a lost one: its
/// logins are let go at once, as they always were.
#[test]
fn a_vault_left_out_by_the_owner_is_let_go_not_lost() {
    let all = [in_vault("Work", "vWork:w", "Mail", "one"), in_vault("Home", "vHome:h", "Bank", "one")];
    let scoped = |names: &[&str]| VaultSource { scope: VaultSourceScope { vaults: names.iter().map(|name| (*name).to_owned()).collect(), ..Default::default() }, ..proton_source() };
    let set = |vault: &str| VaultSource { settings: [("vault".to_owned(), vault.to_owned())].into(), ..proton_source() };
    for (n, narrowed) in [scoped(&[" work "]), set("WORK"), set("vWork"), set("shareWork==")].into_iter().enumerate() {
        let keys = keys_at(&format!("left-out-{n}"));
        reconcile_listed(&keys, &proton_source(), &all, &["vWork", "vHome"], false, 1_000);
        let done = reconcile_listed(&keys, &narrowed, &all[..1], &["vWork", "shareWork=="], false, 2_000);
        assert_eq!((done.missing_vault, done.tombstoned), (false, 1), "{n}: {done:?}");
        assert!(keys.provenance("pp/bank").unwrap().tombstoned(), "{n}");
    }
    // Still asked for, or not known to be another: lost.
    for (n, (source, vault)) in [(scoped(&["Work", "home"]), Some("Home")), (scoped(&[" "]), Some("Home")), (set("Home"), Some("Home")), (set("vHome"), Some("Home")), (scoped(&["Work"]), None)].into_iter().enumerate() {
        let keys = keys_at(&format!("still-asked-{n}"));
        reconcile_listed(&keys, &proton_source(), &all, &["vWork", "vHome"], false, 1_000);
        let prov = keys.provenance("pp/bank").unwrap();
        let prov = Provenance { vault: vault.map(str::to_owned), ..prov };
        keys.set_provenance("pp/bank", &prov).unwrap();
        let done = reconcile_listed(&keys, &source, &[], &[], false, 2_000);
        assert!(done.missing_vault, "{n}: {done:?}");
        assert_eq!(keys.provenance("pp/bank").unwrap(), prov, "{n}");
    }
}

/// A login moved to another vault gets a new id there: it is the one kept, by
/// its own name, with what it owes; mirrored or fetched live.
#[test]
fn a_login_moved_between_vaults_is_the_one_kept() {
    let both = ["vWork", "vHome"];
    for mode in [SyncMode::Mirror, SyncMode::JitMetadata] {
        let src = VaultSource { mode, ..proton_source() };
        let keys = keys_at(&format!("moved-{mode:?}"));
        let stays = in_vault("Work", "vWork:s", "Stays", "one");
        reconcile_listed(&keys, &src, &[stays.clone(), in_vault("Work", "vWork:m1", "Mover", "one")], &both, false, 1_000);
        let done = reconcile_listed(&keys, &src, &[stays, in_vault("Home", "vHome:m2", "Mover", "one")], &both, false, 2_000);
        assert_eq!((done.added, done.tombstoned, done.unchanged, done.missing_vault), (0, 0, 2, false), "{mode:?}: {done:?}");
        let prov = keys.provenance("pp/mover").unwrap();
        assert_eq!((prov.external_id.as_str(), prov.vault.as_deref(), prov.sync_state), ("vHome:m2", Some("Home"), SyncState::Synced), "{mode:?}");
        assert_eq!(external_ids(&keys).len(), 2, "{mode:?}: no second row");
    }

    // Two vaults of one name are two all the same, where the pull says which
    // it read; where it does not, nothing tells them from one.
    for (told, id) in [(true, "vHome:m2"), (false, "vWork:m1")] {
        let src = proton_source();
        let keys = keys_at(&format!("moved-namesake-{told}"));
        reconcile_listed(&keys, &src, &[in_vault("Same", "vWork:m1", "Mover", "one")], &both, false, 1_000);
        let there = [in_vault("Same", "vHome:m2", "Mover", "one")];
        let done = if told { reconcile_listed(&keys, &src, &there, &both, false, 2_000) } else { reconcile(&keys, &src, SALT, &there, true, false, 2_000).unwrap() };
        assert_eq!((done.added, done.tombstoned), if told { (0, 0) } else { (1, 1) }, "{done:?}");
        assert_eq!(keys.provenance("pp/mover").unwrap().external_id, id);
    }

    // Changed here meanwhile: still owed, against what is there now.
    for (state, then) in [(SyncState::Pending, SyncState::Pending), (SyncState::Failed, SyncState::Failed), (SyncState::Conflict, SyncState::Pending)] {
        let src = proton_source();
        let keys = keys_at(&format!("moved-{state:?}"));
        reconcile_listed(&keys, &src, &[in_vault("Work", "vWork:m1", "Mover", "one")], &both, false, 1_000);
        let name = changed_here(&keys, "vWork:m1", "Mover (mine)", state);
        let moved = in_vault("Home", "vHome:m2", "Mover", "one").with(|i| i.external_hash = "there-now".into());
        let done = reconcile_listed(&keys, &src, &[moved], &both, false, 2_000);
        assert_eq!((done.added, done.tombstoned, done.conflicts), (0, 0, 0), "{state:?}: {done:?}");
        let prov = keys.provenance(&name).unwrap();
        assert_eq!((prov.external_id.as_str(), prov.vault.as_deref(), prov.external_hash.as_deref(), prov.sync_state), ("vHome:m2", Some("Home"), Some("there-now"), then), "{state:?}");
        assert_eq!(keys.secret_typed(&name).unwrap().label.as_deref(), Some("Mover (mine)"));
        assert!(keys.writeback_of("vs_test", &name).is_some(), "{state:?}");
    }
}

/// Nothing is taken for a login moved that may be another.
#[test]
fn a_login_is_never_taken_as_moved_on_a_guess() {
    let src = proton_source();
    let both = ["vWork", "vHome"];
    let at = |vault: &str, id: &str| in_vault(vault, &format!("v{vault}:{id}"), "Mail", "one");
    let after = |case: &str, src: &VaultSource, first: &[ExternalItem], then: &[ExternalItem], listed: &[&str]| {
        let keys = keys_at(&format!("guess-{case}"));
        reconcile_listed(&keys, src, first, &both, false, 1_000);
        let done = reconcile_listed(&keys, src, then, listed, false, 2_000);
        (keys, done)
    };
    // Two gone alike, two new alike, and both.
    for (case, first, then, added, tombstoned) in [
        ("two-gone", vec![at("Work", "a"), at("Work", "b")], vec![at("Home", "c")], 1, 2),
        ("two-new", vec![at("Work", "a")], vec![at("Home", "c"), at("Home", "d")], 2, 1),
        ("two-both", vec![at("Work", "a"), at("Work", "b")], vec![at("Home", "c"), at("Home", "d")], 2, 2),
        ("changed-too", vec![at("Work", "a")], vec![at("Home", "c").with(|i| i.password = "two".into())], 1, 1),
        ("same-vault", vec![at("Work", "a")], vec![at("Work", "c")], 1, 1),
        ("a-copy", vec![at("Work", "a")], vec![at("Work", "a"), at("Home", "c")], 1, 0),
    ] {
        let (_, done) = after(case, &src, &first, &then, &both);
        assert_eq!((done.added, done.tombstoned), (added, tombstoned), "{case}: {done:?}");
    }
    // Its old vault not read: it may be there still, and this one a copy.
    let (keys, done) = after("lost-vault", &src, &[at("Work", "a")], &[at("Home", "c")], &["vHome"]);
    assert_eq!((done.added, done.tombstoned, done.missing_vault), (1, 0, true), "{done:?}");
    assert_eq!(keys.provenance("pp/mail").unwrap().external_id, "vWork:a");
    // A new one out of the source's scope is none of its own.
    let scoped = VaultSource { scope: VaultSourceScope { vaults: vec!["Work".into()], ..Default::default() }, ..src.clone() };
    let (_, done) = after("out-of-scope", &scoped, &[at("Work", "a")], &[at("Home", "c")], &["vWork"]);
    assert_eq!((done.added, done.tombstoned, done.skipped), (0, 1, 1), "{done:?}");
    // Nor any other manager's.
    let bw = VaultSource { provider: VaultProvider::Bitwarden, ..src.clone() };
    let (_, done) = after("bitwarden", &bw, &[at("Work", "a")], &[at("Home", "c")], &both);
    assert_eq!((done.added, done.tombstoned), (1, 1), "{done:?}");

    // One known to be gone, edited here, takes no new login for its own; nor
    // does one let go already.
    let keys = keys_at("guess-gone");
    reconcile_listed(&keys, &src, &[at("Work", "a"), in_vault("Work", "vWork:b", "Bank", "one")], &both, false, 1_000);
    changed_here(&keys, "vWork:a", "Mail (mine)", SyncState::Pending);
    let done = reconcile_listed(&keys, &src, &[], &both, false, 2_000);
    assert_eq!((done.conflicts, done.tombstoned), (1, 1), "{done:?}");
    let done = reconcile_listed(&keys, &src, &[at("Home", "c"), in_vault("Home", "vHome:d", "Bank", "one")], &both, false, 3_000);
    assert_eq!((done.added, done.restored), (2, 0), "{done:?}");
    assert_eq!(keys.provenance("pp/mail").unwrap().external_id, "vWork:a");

    // While the pull is not whole, one not in it may only be hidden.
    let keys = keys_at("guess-partial");
    reconcile_listed(&keys, &src, &[at("Work", "a")], &both, false, 1_000);
    let done = reconcile(&keys, &src, SALT, &[at("Home", "c")], false, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned), (1, 0), "{done:?}");
    assert_eq!(keys.provenance("pp/mail").unwrap().external_id, "vWork:a");
}

/// A two-way Proton Pass source of every vault its token lists (`lists`),
/// due every 6 hours, holding `items` (each with its vault), pulled once.
async fn proton_of_every_vault(h: &Hub, mode: &str, lists: &[&str], items: Vec<ExternalItem>) -> String {
    proton_lists(Some(lists));
    let direction = if mode == "mirror" { "two_way" } else { "pull_only" };
    let add = json!({ "provider": "proton_pass", "label": "Every vault", "locality": "hub", "direction": direction, "mode": mode, "schedule": { "every": "6h" }, "credential": "pst_0123456789" });
    let Output::VaultSourceKept { id } = h.owner("vault.source_add", add).await.unwrap().output else { panic!() };
    let salt = open_source(&h.hub.way.keys, &id).unwrap().salt;
    for item in items {
        adapters().proton.put_upstream(&salt, item);
    }
    let ran = sync(h, &id, "both").await;
    assert!(ran["error"].is_null(), "{ran}");
    id
}

async fn policy_of(h: &Hub, name: &str) -> Value {
    serde_json::to_value(h.workspace().await.vault_policies.iter().find(|policy| policy.secret == name).expect("its policy is kept")).unwrap()
}

/// On a hub: a vault the token lost halts its source, says so, and costs no
/// login, policy or edit; its return, or the owner's word that it is gone,
/// mends it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_proton_vault_halts_its_source_and_costs_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-lost").await;
    let keys = &h.hub.way.keys;
    let both = ["vLostA", "vLostB"];
    let a = |id: &str, label: &str, password: &str| in_vault("LostA", &format!("vLostA:{id}"), label, password);
    let b = |id: &str, label: &str| in_vault("LostB", &format!("vLostB:{id}"), label, "one");
    let id = proton_of_every_vault(&h, "mirror", &both, vec![a("1", "Mail", "one"), a("2", "Wiki", "one"), b("1", "Bank"), b("2", "Shop")]).await;
    h.owner("secret.set_policy", json!({ "secret": "pp/bank", "assistant": { "mode": "ask_each_time" }, "allow_domains": ["bank.com"] })).await.unwrap();
    let policy = policy_of(&h, "pp/bank").await;
    let kept = |name: &str| keys.provenance(name).unwrap();
    let bank = kept("pp/bank");
    let halted = |status: &VaultSourceStatus| (status.halted, status.last_error_code.clone());
    let lost = (true, Some("share_not_found".to_owned()));
    let as_was = |was: &str| json!({ "username": "alice@example.com", "password": "one", "urls": [format!("https://{was}.com/login")] });

    // Its next scheduled pull finds it, and is the last.
    let salt = open_source(keys, &id).unwrap().salt;
    proton.put_upstream(&salt, a("1", "Mail", "two"));
    proton_lists(Some(&both[..1]));
    let pulls = || proton.vault.lock().unwrap().pulls;
    h.clock.advance(7 * 3600 * 1000);
    let before = pulls();
    h.hub.way.vault_sync_tick().await;
    assert_eq!(pulls(), before + 1, "the premise: it was due");
    let found = status(&h, &id).await;
    assert_eq!((halted(&found), found.item_count, found.consecutive_failures), (lost.clone(), 4, 0), "{found:?}");
    assert_eq!(found.last_error_at, found.last_pull_at);
    assert!(keys.try_secret_raw("pp/mail").unwrap().unwrap().0.contains("two"), "the vault it opens is synced");
    assert_eq!((kept("pp/bank"), policy_of(&h, "pp/bank").await), (bank.clone(), policy.clone()));
    h.clock.advance(24 * 3600 * 1000);
    h.hub.way.vault_sync_tick().await;
    assert_eq!(pulls(), before + 1, "halted: not tried again unasked");

    // A write-back to the vault it opens says nothing of the other, whether
    // it is refused for now or goes through after.
    save(&h, "pp/wiki", "Wiki (mine)", as_was("wiki")).await.unwrap();
    for code in ["rate_limited", "pass_cli_failed"] {
        proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::Provider(code.into()));
        let ran = sync(&h, &id, "push").await;
        proton.vault.lock().unwrap().fail_with = None;
        assert_eq!(ran["pushed"].as_u64(), Some(0), "{code}: {ran}");
        assert_eq!(keys.writeback_of(&id, "pp/wiki").unwrap().last_error.as_deref(), Some(code), "the premise: it was refused");
        assert_eq!(halted(&status(&h, &id).await), lost, "{code}: why it halted is still said");
    }
    let ran = sync(&h, &id, "push").await;
    assert_eq!((ran["pushed"].as_u64(), ran["error"].is_null()), (Some(1), true), "{ran}");
    assert_eq!(halted(&status(&h, &id).await), lost, "still to mend");

    // Asked for, it says so, whichever vaults are left; what is owed waits,
    // no try of it spent.
    save(&h, "pp/shop", "Shop (mine)", as_was("shop")).await.unwrap();
    for lists in [&both[..1], &both[..0]] {
        proton_lists(Some(lists));
        let ran = sync(&h, &id, "both").await;
        assert_eq!((ran["error"].as_str(), ran["tombstoned"].as_u64(), ran["pushed"].as_u64(), ran["conflicts"].as_u64()), (Some("share_not_found"), Some(0), Some(0), Some(0)), "{lists:?}: {ran}");
        assert_eq!(halted(&status(&h, &id).await), lost, "{lists:?}");
        assert_eq!(owed(&h, &id), [("pp/shop".to_owned(), 0)], "{lists:?}");
        assert_eq!(kept("pp/bank"), bank, "{lists:?}");
    }

    // Back: all as it was, and the edit goes.
    proton_lists(Some(&both));
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64(), ran["pushed"].as_u64()), (true, Some(0), Some(1)), "{ran}");
    let well = status(&h, &id).await;
    assert_eq!((halted(&well), well.item_count), ((false, None), 4), "{well:?}");
    assert_eq!(proton.vault.lock().unwrap().items["vLostB:2"].label, "Shop (mine)");
    assert_eq!(policy_of(&h, "pp/bank").await, policy);

    // Refused by the manager itself (a vault its scope names): halted too.
    proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::Provider(SHARE_NOT_FOUND.into()));
    let ran = sync(&h, &id, "pull").await;
    proton.vault.lock().unwrap().fail_with = None;
    assert_eq!((ran["error"].as_str(), halted(&status(&h, &id).await)), (Some("share_not_found"), lost), "{ran}");
    // One that halts it by itself is said: it is as much the owner's to mend.
    save(&h, "pp/wiki", "Wiki (again)", as_was("wiki")).await.unwrap();
    proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::BadCredential);
    sync(&h, &id, "push").await;
    proton.vault.lock().unwrap().fail_with = None;
    assert_eq!(halted(&status(&h, &id).await), (true, Some("bad_credential".to_owned())));

    // Gone for good, as the owner says: let go, and the source well.
    proton_lists(Some(&both[..1]));
    let ran = serde_json::to_value(h.owner("vault.source_sync", json!({ "id": id, "mode": "both", "allow_mass": true })).await.unwrap().output).unwrap();
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64()), (true, Some(2)), "{ran}");
    assert!(kept("pp/bank").tombstoned() && kept("pp/shop").tombstoned() && !kept("pp/mail").tombstoned());
    assert_eq!(halted(&status(&h, &id).await), (false, None));
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["error"].is_null(), halted(&status(&h, &id).await)), (true, (false, None)), "{ran}");
}

/// On a hub: a login moved to another vault keeps its name and the access the
/// owner gave it, and the rename it owes goes to where it is now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moved_proton_login_keeps_its_access_and_its_edit() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    for mode in ["mirror", "jit_metadata"] {
        let h = Hub::start(&format!("proton-moved-{mode}")).await;
        let keys = &h.hub.way.keys;
        let (was, now) = (format!("vFrom-{mode}"), format!("vTo-{mode}"));
        let mover = |vault: &str, id: String| in_vault(vault, &id, "Mover", "one").with(|i| i.totp_uri = Some(format!("otpauth://totp/Mover:alice?secret={SEED}")));
        let id = proton_of_every_vault(&h, mode, &[&was, &now], vec![mover("From", format!("{was}:1"))]).await;
        h.owner("secret.set_policy", json!({ "secret": "pp/mover", "assistant": { "mode": "ask_each_time" }, "allow_domains": ["mover.com"] })).await.unwrap();
        let policy = policy_of(&h, "pp/mover").await;
        if mode == "mirror" {
            save(&h, "pp/mover", "Mover (mine)", json!({ "username": "alice@example.com", "password": "one", "urls": ["https://mover.com/login"] })).await.unwrap();
        }
        proton.remove_upstream(&format!("{was}:1"));
        let salt = open_source(keys, &id).unwrap().salt;
        proton.put_upstream(&salt, mover("To", format!("{now}:2")));
        let ran = sync(&h, &id, "both").await;
        let pushed = u64::from(mode == "mirror");
        assert_eq!((ran["error"].is_null(), ran["pushed"].as_u64(), ran["tombstoned"].as_u64(), ran["conflicts"].as_u64()), (true, Some(pushed), Some(0), Some(0)), "{mode}: {ran}");
        let rows: Vec<(String, String, Option<String>, SyncState)> = keys.synced_items(&id).into_iter().map(|(name, prov)| (name, prov.external_id, prov.vault, prov.sync_state)).collect();
        assert_eq!(rows, [("pp/mover".to_owned(), format!("{now}:2"), Some("To".to_owned()), SyncState::Synced)], "{mode}");
        assert_eq!(policy_of(&h, "pp/mover").await, policy, "{mode}");
        let there = proton.vault.lock().unwrap().items[&format!("{now}:2")].label.clone();
        assert_eq!(there, if mode == "mirror" { "Mover (mine)" } else { "Mover" }, "{mode}");
        assert!(h.owner("secret.totp_code", json!({ "name": "pp/mover" })).await.is_ok(), "{mode}: its code is still read");
    }
}
