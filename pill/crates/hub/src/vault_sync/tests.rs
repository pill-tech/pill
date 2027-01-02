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
    super::reconcile(keys, source, &PulledItems { salt, items, complete, writeback: true, vaults_listed: None, vaults_open: None, vaults_gone: None }, allow_mass, None, now)
}

/// [`reconcile`] of a whole pull that read the vaults `listed`.
fn reconcile_listed(keys: &Keys, source: &VaultSource, items: &[ExternalItem], listed: &[&str], allow_mass: bool, now: Millis) -> Reconciled {
    let listed = listed.iter().map(|id| (*id).to_owned()).collect();
    super::reconcile(keys, source, &PulledItems { salt: SALT, items, complete: true, writeback: true, vaults_listed: Some(&listed), vaults_open: None, vaults_gone: None }, allow_mass, None, now).unwrap()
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
        reach: 0,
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
        for adapter in [&made.bitwarden, &made.keeper, &made.apple] {
            registry.register(Box::new(adapter.clone()));
        }
        for adapter in [&made.proton, &made.dashlane, &made.onepassword] {
            registry.register(Box::new(StandIn(adapter.clone())));
        }
        set_hub_registry_for_tests(registry);
        made
    })
}

type Later<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// How often Dashlane was looked for.
static DASHLANE_PROBES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The sources whose pulls are never of every login there.
static IN_PART: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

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
/// adapter does, Dashlane's, counting how often it is looked for, and
/// 1Password's, whose pulls are of a part where a test says ([`IN_PART`]).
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
            batch.complete &= !IN_PART.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&req.source_id);
            let listed = PROTON_LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(listed) = listed.filter(|_| self.0.provider == VaultProvider::ProtonPass) {
                batch.items.retain(|item| item.external_id.split_once(':').is_some_and(|(vault, _)| listed.contains(vault)));
                batch.vaults_open = Some(listed.clone());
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

    fn push_batch<'a, 'b, 'c, 'd>(&'a self, reqs: &'b [vs::PushRequest], answers: &'c vs::PushAnswers) -> Later<'d, Result<(), vs::SyncError>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        self.0.push_batch(reqs, answers)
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
/// stand-in, or has the Keeper one refuse every call: one locks its manager
/// for every other, and one counts its pulls and probes.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The bound on the hub's adapter calls is every test's here: read by each
/// whose manager takes its time, so none is cut off by a test that shortens
/// it ([`bounded`]).
static BOUND: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// The hub's adapter calls bounded to what [`bounded`] was given, until it
/// goes.
struct Bounded {
    _alone: tokio::sync::RwLockWriteGuard<'static, ()>,
}

/// Bounds the hub's adapter calls to `ms`, once no test holds [`BOUND`].
async fn bounded(ms: u64) -> Bounded {
    let alone = BOUND.write().await;
    set_hub_adapter_wait_for_tests(ms);
    Bounded { _alone: alone }
}

impl Drop for Bounded {
    fn drop(&mut self) {
        set_hub_adapter_wait_for_tests(0);
    }
}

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
        let config = Hub::config(&dir, features);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        // The start's own sweep finds nothing here: done before the test
        // leaves something behind, it never takes that for a stopped hub's.
        let mut swept = hub.way.start_swept.subscribe();
        tokio::time::timeout(std::time::Duration::from_secs(60), swept.wait_for(|done| *done)).await.expect("the start's sweep ends").unwrap();
        Hub { hub, clock, member: Actor::Member { member: owner }, _dir: dir }
    }

    fn config(dir: &std::path::Path, features: Option<&str>) -> crate::Config {
        let mut config = crate::Config::at(dir);
        config.master_key = Some(crate::keys::Kek::from_hex(&"02".repeat(32)).unwrap());
        config.features_override = features.map(str::to_owned);
        // Each test runs its syncs itself: slow to a minute, it would meet the
        // hub's own (`already_running`).
        config.vault_sync_tick_ms = None;
        config
    }

    /// Stopped, and started again on what it kept.
    async fn again(self) -> Hub {
        let Hub { hub, clock, member, _dir } = self;
        hub.stop().await;
        let hub = crate::Hub::start(Hub::config(&_dir, None), clock.clone()).await.unwrap();
        Hub { hub, clock, member, _dir }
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
    // A rename mends nothing: halted as it was, and not tried again.
    h.owner("vault.source_update", json!({ "id": id, "label": "Proton (work)" })).await.unwrap();
    h.hub.way.vault_sync_tick().await;
    let renamed = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().clone();
    assert_eq!((renamed.label.as_str(), renamed.status), ("Proton (work)", status));
    // The owner mends it: halt and failures cleared, due again; why it halted
    // is told until a sync goes through.
    proton.vault.lock().unwrap().fail_with = None;
    h.owner("vault.source_update", json!({ "id": id, "credential": "pat-new-0123456789" })).await.unwrap();
    let status = h.workspace().await.vault_sources.iter().find(|s| s.id == id).unwrap().status.clone();
    assert!(!status.halted && status.consecutive_failures == 0, "{status:?}");
    assert_eq!(status.last_error_code.as_deref(), Some("bad_credential"));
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
    h.hub.way.record.hub("seed-status", Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.clone(), status: failed, if_locality: None, if_reach: None })).await.unwrap();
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
    let push = Push { op: WritebackOp::Upsert, item: login("k1", "Bank", "local"), base: None, changed: Default::default(), given: None };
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

/// A manual Keeper source on the hub: its id.
async fn kept_keeper(h: &Hub) -> String {
    let added = h.owner("vault.source_add", json!({ "provider": "keeper", "label": "Keeper", "locality": "hub", "schedule": { "every": "manual" }, "credential": "ksm-0123456789" })).await.unwrap();
    let Output::VaultSourceKept { id } = added.output else { panic!() };
    id
}

/// A pull of Keeper source `id` the owner asks for, `change` made to the source
/// while its manager is asked, which then refuses with `refusal` (None: it
/// answers): its status as the change left it, and once the run has ended.
async fn changed_under_a_run(h: &Hub, id: &str, change: &Value, refusal: Option<vs::SyncError>) -> (VaultSourceStatus, VaultSourceStatus) {
    const WAIT: std::time::Duration = std::time::Duration::from_secs(60);
    let keeper = &adapters().keeper;
    let manager = keeper.hold(id);
    let running = sent(h, None, "vault.source_sync", json!({ "id": id, "mode": "pull" }));
    tokio::time::timeout(WAIT, manager.asked()).await.expect("the premise: its manager is asked");
    let mut update = change.clone();
    update["id"] = json!(id);
    h.owner("vault.source_update", update).await.unwrap();
    let changed = status(h, id).await;
    keeper.vault.lock().unwrap().fail_with = refusal;
    manager.answer();
    let ran = running.await.unwrap();
    keeper.vault.lock().unwrap().fail_with = None;
    keeper.let_go(id);
    ran.unwrap();
    (changed, status(h, id).await)
}

/// The owner's change of how a source reaches its manager, landing as a run
/// that reached it the old way is refused, stands: it is not halted for what
/// was. With no such change, or a rename alone, the same refusal halts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_changed_under_a_run_is_not_halted_by_what_the_run_found() {
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("changed-under-a-run").await;
    let id = kept_keeper(&h).await;
    for (change, halts) in [(json!({ "scope": { "vaults": ["Work"] } }), false), (json!({ "label": "Work" }), true)] {
        let (_, now) = changed_under_a_run(&h, &id, &change, Some(vs::SyncError::BadCredential)).await;
        assert_eq!((now.halted, now.last_error_code.as_deref()), (halts, halts.then_some("bad_credential")), "{change}: {now:?}");
    }
}

/// Nor is it put off by a refusal that halts nothing: a source mended under
/// the run keeps the error, count and next pull the change left it, and one
/// only renamed backs off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_mended_under_a_run_is_not_put_off_by_what_the_run_found() {
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("mended-under-a-run").await;
    let id = kept_keeper(&h).await;
    h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "6h" } })).await.unwrap();
    let (_, now) = changed_under_a_run(&h, &id, &json!({ "label": "Work" }), Some(vs::SyncError::Locked)).await;
    assert_eq!((now.halted, now.consecutive_failures, now.last_error_code.as_deref()), (false, 1, Some("provider_locked")), "{now:?}");
    assert!(backing_off(&now, h.hub.way.clock.now()), "{now:?}");
    for (vault, refusal) in [("One", vs::SyncError::TimedOut), ("Two", vs::SyncError::NotFound)] {
        let (changed, now) = changed_under_a_run(&h, &id, &json!({ "scope": { "vaults": [vault] } }), Some(refusal)).await;
        assert_eq!((changed.consecutive_failures, changed.last_error_code.as_deref()), (0, Some("provider_locked")), "the premise: mended: {changed:?}");
        assert!(pull_due(&changed, h.hub.way.clock.now()), "the premise: tried again at once: {changed:?}");
        assert_eq!(now, changed, "{vault}");
    }
}

/// When a source is next pulled goes by its schedule as the run ends: one made
/// manual under it is never due by itself, whether the run went through or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_made_manual_under_a_run_is_not_due_by_itself() {
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("manual-under-a-run").await;
    let way = &h.hub.way;
    let id = kept_keeper(&h).await;
    for (refusal, told) in [(None, None), (Some(vs::SyncError::Locked), Some("provider_locked"))] {
        h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "6h" } })).await.unwrap();
        let (_, now) = changed_under_a_run(&h, &id, &json!({ "schedule": { "every": "manual" } }), refusal).await;
        assert_eq!((now.last_error_code.as_deref(), now.next_pull_at), (told, None), "{now:?}");
    }
    way.note_error(&VaultSource { schedule: v::SyncSchedule::Every6h, ..way.vault_source(&id).await.unwrap() }, "timed_out").await;
    let now = status(&h, &id).await;
    assert_eq!((now.last_error_code.as_deref(), now.next_pull_at), (Some("timed_out"), None), "{now:?}");
}

/// A pull its machines were away for is owed by the source as it was read: not
/// by one that reaches its manager another way since, and at no slot of a
/// schedule it has no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn machines_away_are_told_of_the_source_they_were_asked_for() {
    adapters();
    let h = Hub::start("away-since-changed").await;
    let way = &h.hub.way;
    let id = kept_keeper(&h).await;
    let now = way.clock.now();
    h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "6h" } })).await.unwrap();
    let was = way.vault_source(&id).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "scope": { "vaults": ["Work"] } })).await.unwrap();
    let changed = status(&h, &id).await;
    way.note_behind(&was, now).await;
    assert_eq!(status(&h, &id).await, changed, "reached another way since");
    let was = way.vault_source(&id).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "manual" } })).await.unwrap();
    way.note_behind(&was, now).await;
    let told = status(&h, &id).await;
    assert_eq!((told.due_when_online, told.last_error_code.as_deref(), told.next_pull_at), (true, Some("machine_away"), None), "{told:?}");
}

/// A new credential is such a change, though the record shows no other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_credential_is_not_halted_for_the_one_before_it() {
    adapters();
    let h = Hub::start("new-credential").await;
    let way = &h.hub.way;
    let id = kept_keeper(&h).await;
    let was = way.vault_source(&id).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "credential": "ksm-9876543210" })).await.unwrap();
    way.note_error(&was, "bad_credential").await;
    let now = way.vault_source(&id).await.unwrap();
    assert!(!now.status.halted && now.status.last_error_code.is_none(), "{:?}", now.status);
    assert_eq!(VaultSource { reach: was.reach, ..now.clone() }, was, "the premise: nothing else tells them apart");
    way.note_error(&now, "bad_credential").await;
    assert!(status(&h, &id).await.halted, "the new one refused");
}

/// A run goes by the source as it is once its turn comes: what it takes is as
/// it is scoped now, and a scheduled one of a source paused or halted
/// meanwhile does not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_goes_by_the_source_as_it_is_when_it_begins() {
    let onepassword = &adapters().onepassword;
    let h = Hub::start("stale-reading").await;
    let way = &h.hub.way;
    let (id, _) = synced_vault(&h, "StaleOne", &["One"]).await;
    let opened = open_source(&way.keys, &id).unwrap();
    onepassword.put_upstream(&opened.salt, login("StaleTwo-Two", "Two", "upstream").with(|i| i.vault = Some("StaleTwo".into())));
    let was = way.vault_source(&id).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "scope": { "vaults": ["StaleOne", "StaleTwo"] } })).await.unwrap();
    let ran = way.run_source(&was, v::SyncRunMode::Pull, Asked::Schedule, None).await;
    assert_eq!(ran.error, None);
    assert!(way.keys.synced_name_of(&id, "StaleTwo-Two").is_some(), "in scope now");

    let pulls = || onepassword.vault.lock().unwrap().pulls_by[&id];
    let was = way.vault_source(&id).await.unwrap();
    let before = pulls();
    h.owner("vault.source_update", json!({ "id": id, "paused": true })).await.unwrap();
    way.run_source(&was, v::SyncRunMode::Pull, Asked::Schedule, None).await;
    assert_eq!(pulls(), before, "paused since");
    h.owner("vault.source_update", json!({ "id": id, "paused": false })).await.unwrap();
    seed(&h, &id, |status| (status.halted, status.last_error_code) = (true, Some("bad_credential".into()))).await;
    way.run_source(&was, v::SyncRunMode::Pull, Asked::Schedule, None).await;
    assert_eq!(pulls(), before, "halted since");
    way.run_source(&was, v::SyncRunMode::Pull, Asked::Owner { allow_mass: false }, None).await;
    assert_eq!(pulls(), before + 1, "the owner's own still runs");
}

/// VS-1R R2-4: a manual source that fails is never retried unattended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_manual_source_is_never_retried_on_its_own() {
    let _one = ONE_AT_A_TIME.lock().await;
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
    keeper.vault.lock().unwrap().fail_with = None;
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
    let short = bounded(300).await;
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
    drop(short);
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
    let refused = h.hub.way.vault_source_let_go(gone(1), delete(), Some(&old)).await.expect_err("the vault is locked to it");
    assert_eq!(refused, Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED));
    assert!(keys.provenance(&name).is_some() && keys.writeback_of(&id, &name).is_some(), "nothing let go");

    let report = h.hub.way.run_source(&source, v::SyncRunMode::Push, Asked::Owner { allow_mass: false }, Some(&new)).await;
    assert_eq!((report.pushed, report.failed), (1, 0), "{:?}", report.error);
    assert!(keys.writeback_of(&id, &name).is_none());
    h.hub.way.vault_source_let_go(gone(2), delete(), Some(&new)).await.expect("unlocked");
    assert!(keys.provenance(&name).is_none() && keys.secret_for_upkeep(&name, Some(&new)).unwrap().unwrap().contains("local-edit"));
}

/// SEC-7A Review 2: what `keys.db` fails to read of a write-back owed (its
/// value, what is noted of it, where it came from) is never "nothing to
/// send": it stays owed, its tries counted and backed off from, and goes once
/// it is read again. Another of the same source goes meanwhile. One whose
/// login is gone has nothing to send, and alone is let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_that_cannot_be_read_stays_owed() {
    let h = Hub::start("unread-writeback").await;
    let (id, names) = synced_vault(&h, "Unread", &["One", "Two"]).await;
    let keys = &h.hub.way.keys;
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    // Each a column holding what it never does, and the row it is in.
    for (n, (table, column)) in [("secret", "value"), ("secret_meta", "kind"), ("secret_meta", "read_only")].into_iter().enumerate() {
        for name in &names {
            edit(&h, name, &format!("local-{n}")).await.unwrap();
        }
        let was: rusqlite::types::Value = db.query_row(&format!("SELECT {column} FROM {table} WHERE name = ?1"), [&names[0]], |row| row.get(0)).unwrap();
        let put = |value: &rusqlite::types::Value| assert_eq!(db.execute(&format!("UPDATE {table} SET {column} = ?2 WHERE name = ?1"), rusqlite::params![names[0], value]).unwrap(), 1);
        put(&rusqlite::types::Value::Blob(vec![0xff; 40]));

        assert_eq!(sync(&h, &id, "push").await["pushed"], 1, "{column}: the other goes");
        assert_eq!(owed(&h, &id), [(names[0].clone(), 1)], "{column}: still owed");
        let now = status(&h, &id).await;
        assert_eq!((now.halted, now.last_error_code.as_deref()), (false, Some(STORE_FAILED)), "{column}: {now:?}");
        // Backed off from, never tried at each tick.
        h.hub.way.vault_sync_tick().await;
        assert_eq!(owed(&h, &id), [(names[0].clone(), 1)], "{column}");

        put(&was);
        h.clock.advance(v::retry_backoff_ms(1));
        h.hub.way.vault_sync_tick().await;
        assert_eq!(owed(&h, &id), [], "{column}: sent once it is read");
        assert_eq!((keys.provenance(&names[0]).unwrap().sync_state, status(&h, &id).await.last_error_code), (SyncState::Synced, None), "{column}");
        assert_eq!(upstream_password("Unread", "One"), format!("local-{n}"));
    }

    // Unread to its last try: failed, still owed, and the owner's sync sends it.
    edit(&h, &names[0], "local-last").await.unwrap();
    let was: Vec<u8> = db.query_row("SELECT value FROM secret WHERE name = ?1", [&names[0]], |row| row.get(0)).unwrap();
    db.execute("UPDATE secret SET value = ?2 WHERE name = ?1", rusqlite::params![names[0], vec![0xffu8; 40]]).unwrap();
    for _ in 0..WRITEBACK_TRIES_MOST {
        sync(&h, &id, "push").await;
    }
    assert_eq!((owed(&h, &id), status(&h, &id).await.failed_writebacks), (vec![(names[0].clone(), WRITEBACK_TRIES_MOST)], 1));
    db.execute("UPDATE secret SET value = ?2 WHERE name = ?1", rusqlite::params![names[0], was]).unwrap();
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    assert_eq!((owed(&h, &id), upstream_password("Unread", "One").as_str()), (vec![], "local-last"));

    // Its login gone from here: nothing to send, so it is owed no longer.
    keys.drop_secret(&names[0]).unwrap();
    keys.queue_writeback(&id, &names[0], "upsert", None, h.hub.way.clock.now()).unwrap();
    assert_eq!(sync(&h, &id, "push").await["pushed"], 0);
    assert_eq!(owed(&h, &id), []);
}

/// Makes where `name` came from unreadable in `keys.db` (a column holding what
/// it never does), or readable again.
fn provenance_reads(h: &Hub, name: &str, reads: bool) {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    let value = if reads { rusqlite::types::Value::Integer(0) } else { rusqlite::types::Value::Blob(vec![0xff; 40]) };
    assert_eq!(db.execute("UPDATE secret_meta SET read_only = ?2 WHERE name = ?1", rusqlite::params![name, value]).unwrap(), 1);
    assert_eq!(h.hub.way.keys.try_provenance(name).is_ok(), reads, "the premise");
}

/// SEC-7A: a pull that cannot read where an item came from never takes it for
/// one unchanged here: the owner's edit is not written over, the pull says it
/// failed to read, and the source's other items are pulled and written back.
/// Read again, the edit meets upstream's change as a conflict.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_leaves_an_item_it_cannot_read_as_it_is() {
    let h = Hub::start("unread-pull").await;
    let (id, names) = synced_vault(&h, "UnreadPull", &["Edited", "Pulled", "Pushed"]).await;
    let keys = &h.hub.way.keys;
    let value = |name: &str| keys.try_secret_raw(name).unwrap().unwrap().0;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    for label in ["Edited", "Pulled"] {
        adapters().onepassword.put_upstream(&salt, login(&format!("UnreadPull-{label}"), label, "theirs").with(|i| i.vault = Some("UnreadPull".into())));
    }
    edit(&h, &names[0], "mine").await.unwrap();
    edit(&h, &names[2], "mine").await.unwrap();
    provenance_reads(&h, &names[0], false);

    let ran = sync(&h, &id, "pull").await;
    assert!(value(&names[0]).contains("mine"), "the owner's edit is kept");
    assert!(value(&names[1]).contains("theirs"), "the others are pulled");
    assert_eq!(ran["error"], STORE_FAILED, "{ran}");
    let now = status(&h, &id).await;
    assert_eq!((now.last_error_code.as_deref(), now.halted, now.consecutive_failures), (Some(STORE_FAILED), false, 0), "{now:?}");
    assert_eq!(owed(&h, &id).len(), 2, "nothing owed is let go");

    // It holds back no other's write-back, whose going through hides nothing.
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(1), Some(STORE_FAILED)), "{ran}");
    assert_eq!(upstream_password("UnreadPull", "Pushed"), "mine");
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some(STORE_FAILED));
    assert_eq!(owed(&h, &id), [(names[0].clone(), 1)]);

    provenance_reads(&h, &names[0], true);
    let ran = sync(&h, &id, "pull").await;
    assert_eq!((ran["conflicts"].as_u64(), ran["error"].as_str()), (Some(1), None), "{ran}");
    assert_eq!((keys.provenance(&names[0]).unwrap().sync_state, status(&h, &id).await.last_error_code), (SyncState::Conflict, None));
    assert!(value(&names[0]).contains("mine"));
}

/// What is noted of an item (its kind and label) not read, whether both sides
/// made the same change is not known: a pull leaves it as it is, its edit
/// still owed, rather than make a conflict of it. Read again, it is settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_makes_no_conflict_of_an_item_it_cannot_read() {
    let h = Hub::start("unread-both").await;
    let (id, names) = synced_vault(&h, "UnreadBoth", &["Agreed"]).await;
    let keys = &h.hub.way.keys;
    edit(&h, &names[0], "ours").await.unwrap();
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let ours = item_of(&keys.try_secret_raw(&names[0]).unwrap().unwrap().0, "UnreadBoth-Agreed", &keys.secret_typed(&names[0]).unwrap()).unwrap();
    adapters().onepassword.put_upstream(&salt, ours.with(|i| i.vault = Some("UnreadBoth".into())));

    let read_again = noted_unread(&h, &names[0]);
    let ran = sync(&h, &id, "pull").await;
    assert_eq!((ran["conflicts"].as_u64(), ran["error"].as_str()), (Some(0), Some(STORE_FAILED)), "{ran}");
    assert_eq!((keys.provenance(&names[0]).unwrap().sync_state, owed(&h, &id)), (SyncState::Pending, vec![(names[0].clone(), 0)]));
    read_again();
    let ran = sync(&h, &id, "pull").await;
    assert_eq!((ran["conflicts"].as_u64(), ran["error"].as_str()), (Some(0), None), "{ran}");
    assert_eq!((keys.provenance(&names[0]).unwrap().sync_state, owed(&h, &id)), (SyncState::Synced, vec![]), "the same change on both sides");
}

/// Makes what is noted of `name` (its kind and label) unreadable in `keys.db`,
/// where it came from still read; what is given back makes it read again.
fn noted_unread(h: &Hub, name: &str) -> impl FnOnce() + use<> {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    let was: rusqlite::types::Value = db.query_row("SELECT kind FROM secret_meta WHERE name = ?1", [name], |row| row.get(0)).unwrap();
    let name = name.to_owned();
    let put = move |value: rusqlite::types::Value| assert_eq!(db.execute("UPDATE secret_meta SET kind = ?2 WHERE name = ?1", rusqlite::params![name, value]).unwrap(), 1);
    put(rusqlite::types::Value::Blob(vec![0xff]));
    move || put(was)
}

/// A synced login changed here while where it came from, or what is noted of
/// it, is not read is refused as failed: never kept as the owner's own, its
/// write-back never owed, nor told to be no login. Sent again, it is owed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_synced_login_not_read_is_changed_once_it_is() {
    let h = Hub::start("unread-save").await;
    let (id, names) = synced_vault(&h, "UnreadSave", &["Bank"]).await;
    let name = &names[0];
    let before = h.hub.way.keys.try_secret_raw(name).unwrap();
    let refused = async |what: &str, says: &str| {
        let refused = edit(&h, name, "ours").await.expect_err(what);
        assert!(matches!(&refused, Rejected::Failed { error } if error.contains(says)), "{what}: {refused:?}");
        assert_eq!(h.hub.way.keys.try_secret_raw(name).unwrap(), before, "{what}: as it was");
        assert_eq!(owed(&h, &id), [], "{what}");
    };
    provenance_reads(&h, name, false);
    refused("where it came from", "was synced from could not be read").await;
    provenance_reads(&h, name, true);
    let read_again = noted_unread(&h, name);
    refused("what is noted of it", "keys.db").await;
    read_again();
    // Its value read and not opening is no better asked again; not read just
    // then, it is.
    let keys = &h.hub.way.keys;
    let kept = |column: &str| -> rusqlite::types::Value { keys.test_conn().query_row(&format!("SELECT {column} FROM secret WHERE name = ?1"), [name], |row| row.get(0)).unwrap() };
    let put = |column: &str, value: &rusqlite::types::Value| assert_eq!(keys.test_conn().execute(&format!("UPDATE secret SET {column} = ?2 WHERE name = ?1"), rusqlite::params![name, value]).unwrap(), 1);
    for (column, again) in [("value", false), ("version", true)] {
        let was = kept(column);
        put(column, &rusqlite::types::Value::Blob(vec![0xff]));
        let refused = edit(&h, name, "ours").await.expect_err(column);
        assert_eq!((matches!(&refused, Rejected::Failed { .. }), matches!(&refused, Rejected::Invalid { .. })), (again, !again), "{column}: {refused:?}");
        put(column, &was);
        assert_eq!((h.hub.way.keys.try_secret_raw(name).unwrap(), owed(&h, &id)), (before.clone(), vec![]), "{column}: as it was");
    }
    edit(&h, name, "ours").await.unwrap();
    assert_eq!(owed(&h, &id), [(name.clone(), 0)]);
}

/// A synced login whose value does not read as one is never changed here:
/// its notes and TOTP key may be in it still, and would be blanked upstream.
/// Nothing is written and nothing owed. Changed in its manager and synced, it
/// reads again and is changed here as any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_synced_login_that_does_not_read_is_never_changed_here() {
    let h = Hub::start("corrupt-save").await;
    let (id, names) = synced_vault(&h, "CorruptSave", &["Bank"]).await;
    let name = &names[0];
    let keys = &h.hub.way.keys;
    let (typed, prov) = (keys.try_secret_typed(name).unwrap().unwrap(), keys.provenance(name).unwrap());
    keys.put_synced_secret(name, r#"{"v":2,"kind":"password","password":"upstream","notes":"PIN hint: cut sho"#, h.hub.way.clock.now(), &typed, &prov).unwrap();
    let before = keys.try_secret_raw(name).unwrap();
    let refused = edit(&h, name, "ours").await.expect_err("never written over unread");
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason == "the kept secret could not be read"), "{refused:?}");
    assert_eq!(keys.try_secret_raw(name).unwrap(), before, "nothing was written");
    assert_eq!((keys.provenance(name).unwrap(), owed(&h, &id)), (prov, vec![]), "synced still, and nothing owed");
    sync(&h, &id, "both").await;
    assert_eq!(upstream_password("CorruptSave", "Bank"), "upstream", "nothing was sent");

    let salt = open_source(keys, &id).unwrap().salt;
    adapters().onepassword.put_upstream(&salt, login("CorruptSave-Bank", "Bank", "mended there").with(|i| i.vault = Some("CorruptSave".into())));
    sync(&h, &id, "pull").await;
    edit(&h, name, "ours").await.unwrap();
    assert_eq!(owed(&h, &id), [(name.clone(), 0)]);
}

/// A conflict is settled neither way while its item is not read: it stays
/// one, both sides as they were, its edit owed, until it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_not_read_is_settled_once_it_is() {
    let h = Hub::start("unread-settle").await;
    let (id, names) = synced_vault(&h, "UnreadSettle", &["Bank"]).await;
    let (keys, name) = (&h.hub.way.keys, &names[0]);
    edit(&h, name, "ours").await.unwrap();
    let salt = open_source(keys, &id).unwrap().salt.clone();
    adapters().onepassword.put_upstream(&salt, login("UnreadSettle-Bank", "Bank", "theirs").with(|i| i.vault = Some("UnreadSettle".into())));
    assert_eq!(sync(&h, &id, "pull").await["conflicts"], 1, "the premise");
    let before = keys.provenance(name).unwrap();
    let settle = async |how: &str| h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": how })).await;
    let refused = async |what: &str, says: &str| {
        for how in ["keep_upstream", "push_local"] {
            let refused = settle(how).await.expect_err(what);
            assert!(matches!(&refused, Rejected::Failed { error } if error.contains(says)), "{what}, {how}: {refused:?}");
        }
    };

    let read_again = noted_unread(&h, name);
    refused("what is noted of it", "keys.db").await;
    read_again();
    provenance_reads(&h, name, false);
    refused("where it came from", "was synced from could not be read").await;
    provenance_reads(&h, name, true);
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    let version: i64 = db.query_row("SELECT version FROM secret WHERE name = ?1", [name], |row| row.get(0)).unwrap();
    let put = |version: &dyn rusqlite::ToSql| assert_eq!(db.execute("UPDATE secret SET version = ?2 WHERE name = ?1", rusqlite::params![name, version]).unwrap(), 1);
    put(&vec![0xffu8]);
    refused("its value", "keys.db").await;
    put(&version);
    // One that was read and does not open is no better asked again.
    let value: Vec<u8> = db.query_row("SELECT value FROM secret WHERE name = ?1", [name], |row| row.get(0)).unwrap();
    let put = |value: &[u8]| assert_eq!(db.execute("UPDATE secret SET value = ?2 WHERE name = ?1", rusqlite::params![name, value]).unwrap(), 1);
    put(&[0xff]);
    for how in ["keep_upstream", "push_local"] {
        let damaged = settle(how).await.expect_err("damaged");
        assert!(matches!(&damaged, Rejected::Invalid { .. }), "{how}: {damaged:?}");
    }
    put(&value);

    assert_eq!((keys.provenance(name).unwrap(), owed(&h, &id).len()), (before, 1), "as it was");
    assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains("ours"));
    settle("push_local").await.unwrap();
    assert_eq!((keys.provenance(name).unwrap().sync_state, upstream_password("UnreadSettle", "Bank").as_str()), (SyncState::Synced, "ours"));
}

/// SEC-7A: what a pull could not read is still told after a later write-back
/// of another item goes through.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_that_goes_through_hides_no_item_unread() {
    let h = Hub::start("unread-told").await;
    let (id, names) = synced_vault(&h, "UnreadTold", &["Unread", "Edited"]).await;
    provenance_reads(&h, &names[0], false);
    assert_eq!(sync(&h, &id, "pull").await["error"], STORE_FAILED);
    edit(&h, &names[1], "mine").await.unwrap();
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some(STORE_FAILED));
    provenance_reads(&h, &names[0], true);
    sync(&h, &id, "pull").await;
    assert_eq!(status(&h, &id).await.last_error_code, None);
}

/// SEC-7A: a write-back given up on whose provenance cannot be read waits for
/// the owner's own sync, as any given up on: no scheduled run starts its tries
/// again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_given_up_on_unread_waits_for_the_owner() {
    let h = Hub::start("unread-given-up").await;
    let (id, names) = synced_vault(&h, "UnreadGivenUp", &["Unread", "Other"]).await;
    edit(&h, &names[0], "mine").await.unwrap();
    provenance_reads(&h, &names[0], false);
    for _ in 0..WRITEBACK_TRIES_MOST {
        sync(&h, &id, "push").await;
    }
    assert_eq!(owed(&h, &id), [(names[0].clone(), WRITEBACK_TRIES_MOST)], "the premise");

    // Another's edit has the schedule run the source.
    h.clock.advance(v::retry_backoff_ms(WRITEBACK_TRIES_MOST));
    edit(&h, &names[1], "mine").await.unwrap();
    h.hub.way.vault_sync_tick().await;
    assert_eq!(upstream_password("UnreadGivenUp", "Other"), "mine", "the run was made");
    assert_eq!(owed(&h, &id), [(names[0].clone(), WRITEBACK_TRIES_MOST)], "not tried again unasked");
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.last_error_code.as_deref()), (1, Some(STORE_FAILED)), "{now:?}");

    sync(&h, &id, "push").await;
    assert_eq!(owed(&h, &id), [(names[0].clone(), 1)], "the owner's sync tries it again");
}

/// SEC-7A: a write-back whose last try could not read its provenance is told
/// as failed at once; read again, its item is marked so by the next run, and
/// the owner may let it go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_last_try_unread_is_told_as_failed() {
    let h = Hub::start("unread-last-try").await;
    let (id, names) = synced_vault(&h, "UnreadLastTry", &["One"]).await;
    let keys = &h.hub.way.keys;
    edit(&h, &names[0], "mine").await.unwrap();
    provenance_reads(&h, &names[0], false);
    for tries in 1..=WRITEBACK_TRIES_MOST {
        sync(&h, &id, "push").await;
        assert_eq!(status(&h, &id).await.failed_writebacks, u32::from(tries == WRITEBACK_TRIES_MOST), "try {tries}");
    }

    provenance_reads(&h, &names[0], true);
    assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Pending, "the premise");
    sync(&h, &id, "pull").await;
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.pending_writebacks, now.last_error_code.as_deref()), (1, 1, Some(STORE_FAILED)), "{now:?}");
    assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Failed);

    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
    let now = status(&h, &id).await;
    assert_eq!((now.failed_writebacks, now.pending_writebacks, now.last_error_code), (0, 0, None));
    assert!(keys.try_secret_raw(&names[0]).unwrap().unwrap().0.contains("upstream"));
}

/// What refuses a use or a change of an item whose provenance is not read.
fn not_read(refused: Rejected) {
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("could not be read")), "{refused:?}");
}

/// SEC-7A: a synced login whose provenance cannot be read is neither changed
/// nor deleted here as if it were the owner's own: refused, and as it was.
/// Read again, a change and a delete are each owed to its source.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_or_a_delete_of_a_login_unread_is_refused() {
    let h = Hub::start("unread-change").await;
    let (id, names) = synced_vault(&h, "UnreadChange", &["Edited", "Deleted"]).await;
    let keys = &h.hub.way.keys;
    let value = |name: &str| keys.try_secret_raw(name).unwrap().unwrap().0;
    for name in &names {
        provenance_reads(&h, name, false);
    }
    not_read(edit(&h, &names[0], "mine").await.expect_err("not read"));
    not_read(crate::vault::name_checked(keys, &names[0]).expect_err("nor by a form"));
    not_read(h.owner("secret.delete", json!({ "name": names[1] })).await.expect_err("not read"));
    not_read(h.owner("secret.set_owner", json!({ "name": names[1], "owner": "home" })).await.expect_err("not read"));
    not_read(h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.expect_err("not read"));
    assert!(names.iter().all(|name| value(name).contains("upstream")), "each as it was");
    assert_eq!(owed(&h, &id), []);

    for name in &names {
        provenance_reads(&h, name, true);
    }
    edit(&h, &names[0], "mine").await.unwrap();
    h.owner("secret.delete", json!({ "name": names[1] })).await.unwrap();
    assert_eq!(owed(&h, &id).len(), 2);
    assert_eq!(sync(&h, &id, "both").await["pushed"], 2);
    assert_eq!(upstream_password("UnreadChange", "Edited"), "mine");
    sync(&h, &id, "pull").await;
    assert!(!keys.secret_kept(&names[1]), "it does not come back");
}

/// SEC-7A: a login deleted upstream is used by no one, and one whose
/// provenance cannot be read may be such a one: no code, no fill, no job and
/// no unlock is given of it. One kept from a thread is told as not kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_unread_is_used_by_no_one() {
    let h = Hub::start("unread-use").await;
    let (id, names) = synced_vault(&h, "UnreadUse", &["Bank"]).await;
    let (keys, name) = (&h.hub.way.keys, names[0].as_str());
    let project = match h.owner("project.create", json!({ "name": "Trips" })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let thread = match h.owner("thread.create", json!({ "project": project, "title": "Log in" })).await.unwrap().output {
        Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    let agent = Actor::Thread { thread: thread.clone() };
    let salt = open_source(keys, &id).unwrap().salt.clone();
    adapters().onepassword.put_upstream(
        &salt,
        login("UnreadUse-Bank", "Bank", "upstream").with(|i| {
            i.vault = Some("UnreadUse".into());
            i.totp_uri = Some(format!("otpauth://totp/Bank:alice?secret={SEED}"));
        }),
    );
    sync(&h, &id, "pull").await;
    let code = || h.owner("secret.totp_code", json!({ "name": name }));
    assert!(code().await.is_ok(), "the premise: live, its code is given");
    h.hub.way.job_login_stands(&thread, name, None, true).await.expect("the premise: a job may be given it");

    adapters().onepassword.remove_upstream("UnreadUse-Bank");
    sync(&h, &id, "pull").await;
    assert!(keys.provenance(name).unwrap().tombstoned(), "the premise");
    let fill = |actor: &Actor| h.hub.way.send(actor.clone(), None, "secret.login_fill", json!({ "login": name, "field": "password", "target": "T1", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV" }), vec![]);
    provenance_reads(&h, name, false);
    not_read(code().await.expect_err("no code"));
    not_read(fill(&h.member).await.expect_err("no fill"));
    let why = h.hub.way.job_login_stands(&thread, name, None, true).await.expect_err("no job");
    assert!(why.contains("could not be read"), "{why}");

    // Kept from projects' lists, it is told to a thread as one not kept.
    h.owner("secret.set_policy", json!({ "secret": name, "allow_projects_list": false })).await.unwrap();
    let refused = h.send(&agent, "secret.totp_code", json!({ "name": name })).await.expect_err("no code");
    assert!(format!("{refused:?}").contains("no TOTP key is kept"), "{refused:?}");
    let refused = fill(&agent).await.expect_err("no fill");
    assert!(format!("{refused:?}").contains("no login is kept"), "{refused:?}");
    let why = h.hub.way.job_login_stands(&thread, name, None, true).await.expect_err("no job");
    assert_eq!(why, format!("no secret `{name}` is kept"));
    h.owner("secret.set_policy", json!({ "secret": name, "clear": true })).await.unwrap();

    // Nor is an unlock of it asked for, with a Vault password on.
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    let mut parts: Vec<pill_proto::NewPart> = serde_json::from_value(json!([{ "id": "u", "kind": "vault_unlock", "secret": name, "action": "login_fill", "reason": "Sign in" }])).unwrap();
    not_read(h.hub.way.check_vault_unlock_parts(&agent, &mut parts).await.expect_err("no unlock"));
}

/// SEC-7A: what the reconciler cannot read of an item is never taken for
/// "nothing owed", "none kept" or "not there", on `keys.db` alone.
#[test]
fn a_pull_takes_nothing_unread_for_none() {
    let dir = scratch("unread-reconcile");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let sql = |text: &str| assert_eq!(keys.test_conn().execute(text, []).unwrap(), 1, "{text}");
    let src = source(SyncDirection::TwoWay);
    let (a, b) = (login("a", "GitHub", "one"), login("b", "GitLab", "two"));
    reconcile(&keys, &src, SALT, &[a.clone(), b.clone()], true, false, 1_000).unwrap();
    let name = changed_here(&keys, "a", "GitHub (mine)", SyncState::Pending);

    // Deleted upstream, its write-back not read: left, and told.
    sql("UPDATE vault_sync_queue SET op = x'ff'");
    let done = reconcile(&keys, &src, SALT, std::slice::from_ref(&b), true, false, 2_000).unwrap();
    assert_eq!((done.tombstoned, done.conflicts, done.unread), (0, 0, 1), "{done:?}");
    assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Pending);
    // Nor is it known what it is of: left, and told all the same.
    sql("UPDATE vault_sync_queue SET op = 'upsert'");
    sql("UPDATE secret_meta SET read_only = x'ff' WHERE name = 'bw/github'");
    let done = reconcile(&keys, &src, SALT, std::slice::from_ref(&b), true, false, 3_000).unwrap();
    assert_eq!((done.tombstoned, done.conflicts, done.unread), (0, 0, 1), "{done:?}");
    // Read again, the owner settles it.
    sql("UPDATE secret_meta SET read_only = 0 WHERE name = 'bw/github'");
    let done = reconcile(&keys, &src, SALT, std::slice::from_ref(&b), true, false, 4_000).unwrap();
    assert_eq!((done.conflicts, done.unread), (1, 0), "{done:?}");
    assert!(keys.writeback_of("vs_test", &name).is_some());

    // Its id, or its source, not read: never added again as another. A new
    // one is, once none it may be is unread.
    let new = login("c", "Forum", "three");
    for column in ["external_id", "source_id"] {
        let was: String = keys.test_conn().query_row(&format!("SELECT {column} FROM secret_meta WHERE name = 'bw/gitlab'"), [], |row| row.get(0)).unwrap();
        sql(&format!("UPDATE secret_meta SET {column} = x'ff' WHERE name = 'bw/gitlab'"));
        let done = reconcile(&keys, &src, SALT, std::slice::from_ref(&b), true, false, 5_000).unwrap();
        assert_eq!((done.added, done.skipped, done.unread), (0, 1, 1), "{column}: {done:?}");
        sql(&format!("UPDATE secret_meta SET {column} = '{was}' WHERE name = 'bw/gitlab'"));
    }
    let done = reconcile(&keys, &src, SALT, &[b.clone(), new.clone()], true, false, 6_000).unwrap();
    assert_eq!((done.added, done.unchanged, done.unread), (1, 1, 0), "{done:?}");
    // One unread that it cannot be holds back no new one.
    sql("UPDATE secret_meta SET read_only = x'ff' WHERE name = 'bw/gitlab'");
    let done = reconcile(&keys, &src, SALT, &[b, new, login("d", "Wiki", "four")], true, false, 7_000).unwrap();
    assert_eq!((done.added, done.unread), (1, 1), "{done:?}");

    // Whether a name is taken not read: the pull keeps nothing under it.
    keys.test_conn().execute_batch("ALTER TABLE secret RENAME TO elsewhere").unwrap();
    assert!(new_name(&keys, &src, &login("e", "GitHub", "five"), "GitHub").is_err());
}

/// An item changed on both sides whose value is not read, or does not open, is
/// left as it is and told, as one whose kind is not read is: it ends no pull,
/// so the source's others are kept up all the same.
#[test]
fn a_value_not_read_holds_back_no_other_item() {
    let keys = keys_at("unread-value");
    let src = source(SyncDirection::TwoWay);
    reconcile(&keys, &src, SALT, &[login("a", "GitHub", "one"), login("b", "GitLab", "two")], true, false, 1_000).unwrap();
    let name = changed_here(&keys, "a", "GitHub (mine)", SyncState::Pending);
    let before = (keys.provenance(&name), keys.writeback_of("vs_test", &name));
    for (at, (table, column)) in [("secret", "version"), ("secret", "value"), ("secret_meta", "kind")].into_iter().enumerate() {
        let was: rusqlite::types::Value = keys.test_conn().query_row(&format!("SELECT {column} FROM {table} WHERE name = ?1"), [&name], |row| row.get(0)).unwrap();
        let put = |value: &rusqlite::types::Value| assert_eq!(keys.test_conn().execute(&format!("UPDATE {table} SET {column} = ?2 WHERE name = ?1"), rusqlite::params![name, value]).unwrap(), 1);
        put(&rusqlite::types::Value::Blob(vec![0xff]));
        let then = [login("a", "GitHub", "theirs"), login("b", "GitLab", &format!("newer-{at}"))];
        let done = reconcile(&keys, &src, SALT, &then, true, false, 2_000).unwrap();
        assert_eq!((done.changed, done.conflicts, done.unread), (1, 0, 1), "{column}: {done:?}");
        // What is owed of it cannot be sent: told of still, whatever else is
        // written back meanwhile.
        assert!(keeps_unread(&keys, &src), "{column}");
        put(&was);
        assert_eq!((keys.provenance(&name), keys.writeback_of("vs_test", &name)), before, "{column}: as it was");
        assert!(!keeps_unread(&keys, &src));
    }
    // So is what is noted of one that owes nothing.
    let other = keys.synced_name_of("vs_test", "b").unwrap();
    assert!(keys.writeback_of("vs_test", &other).is_none(), "the premise");
    let was: Option<String> = keys.test_conn().query_row("SELECT kind FROM secret_meta WHERE name = ?1", [&other], |row| row.get(0)).unwrap();
    assert_eq!(keys.test_conn().execute("UPDATE secret_meta SET kind = x'ff' WHERE name = ?1", [&other]).unwrap(), 1);
    assert!(keeps_unread(&keys, &src));
    keys.test_conn().execute("UPDATE secret_meta SET kind = ?2 WHERE name = ?1", rusqlite::params![other, was]).unwrap();
    assert!(!keeps_unread(&keys, &src));
    let done = reconcile(&keys, &src, SALT, &[login("a", "GitHub", "theirs")], false, false, 3_000).unwrap();
    assert_eq!((done.conflicts, done.unread), (1, 0), "read again, it is settled: {done:?}");
}

/// Makes every read of `column` of `keys.db`'s `table` fail, as the store not
/// read just then would: of any name, kept or not. What reads none of it goes
/// on. What is given back makes it read again.
fn column_unread(h: &Hub, table: &'static str, column: &'static str) -> impl FnOnce() + use<> {
    let way = h.hub.way.clone();
    way.keys.test_conn().execute_batch(&format!("ALTER TABLE {table} RENAME COLUMN {column} TO away")).unwrap();
    move || way.keys.test_conn().execute_batch(&format!("ALTER TABLE {table} RENAME COLUMN away TO {column}")).unwrap()
}

/// Makes `column` of what is noted of `name` hold what it never does; what is
/// given back makes it read again.
fn note_damaged(h: &Hub, name: &str, column: &'static str) -> impl FnOnce() + use<> {
    let (way, name) = (h.hub.way.clone(), name.to_owned());
    let was: rusqlite::types::Value = way.keys.test_conn().query_row(&format!("SELECT {column} FROM secret_meta WHERE name = ?1"), [&name], |row| row.get(0)).unwrap();
    let put = move |value: rusqlite::types::Value| assert_eq!(way.keys.test_conn().execute(&format!("UPDATE secret_meta SET {column} = ?2 WHERE name = ?1"), rusqlite::params![name, value]).unwrap(), 1);
    put(rusqlite::types::Value::Blob(vec![0xff]));
    move || put(was)
}

/// A project and a thread of its own.
async fn project_and_thread(h: &Hub, name: &str) -> (String, pill_proto::ThreadId) {
    let made = |applied: Applied| match applied.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let project = made(h.owner("project.create", json!({ "name": name })).await.unwrap());
    let thread = made(h.owner("thread.create", json!({ "project": project, "title": name })).await.unwrap());
    (project, pill_proto::ThreadId::parse(&thread).unwrap())
}

const A_CARD: &str = r#"{"cardholder":"A Member","number":"4242424242424242","exp_month":12,"exp_year":2030,"cvv":"987"}"#;

/// Whose a secret is not read, it is within no work's reach: one project's own
/// is never taken for the whole workspace's, by a thread's use, its list, or
/// an answer that picks it for another project's ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_secret_whose_owner_is_not_read_is_within_no_ones_reach() {
    let h = Hub::start("unread-owner").await;
    let ((ours, a), (_, b)) = (project_and_thread(&h, "Ours").await, project_and_thread(&h, "Another").await);
    for (name, owner) in [("OURS", format!("project:{ours}")), ("SHARED", "workspace".to_owned())] {
        h.owner("secret.save", json!({ "name": name, "kind": "api_key", "value": "a-key-0123456789", "owner": owner })).await.unwrap();
    }
    let raise = json!({ "title": "A key", "context": "The nightly job needs a key the owner keeps in the vault.", "parts": [{ "id": "key", "kind": "secret", "name": "A_KEY", "what": "The key", "secret_kind": "api_key" }] });
    let Output::Raised { ask } = h.send(&Actor::Thread { thread: b.clone() }, "ask.raise", raise).await.unwrap().output else { panic!() };
    let pick = || h.owner("ask.answer", json!({ "ask": ask.id, "part": "key", "value": { "kind": "given", "saved": "OURS" }, "through": "the app" }));
    let reaches = async |thread: &pill_proto::ThreadId, name: &str| h.hub.way.vault_reaches(thread, name).await;
    let listed = async |thread: &pill_proto::ThreadId| h.list_as(&Actor::Thread { thread: thread.clone() }, json!({})).await["secrets"].to_string();
    assert_eq!((reaches(&a, "OURS").await, reaches(&b, "OURS").await, reaches(&b, "SHARED").await), (Ok(true), Ok(false), Ok(true)), "the premise");

    let read_again = note_damaged(&h, "OURS", "owner");
    assert_eq!((reaches(&a, "OURS").await, reaches(&b, "OURS").await), (Ok(false), Ok(false)));
    assert_eq!((reaches(&b, "SHARED").await, reaches(&b, "NONE").await), (Ok(true), Ok(true)), "no other is held back");
    assert!(!listed(&b).await.contains("OURS"));
    assert!(matches!(pick().await, Err(Rejected::Failed { .. })));
    read_again();

    let read_again = column_unread(&h, "secret_meta", "owner");
    for name in ["OURS", "SHARED", "NONE"] {
        let unread = reaches(&b, name).await;
        assert!(matches!(&unread, Err(Rejected::Failed { error }) if error.contains("keys.db")), "{name}: {unread:?}");
    }
    assert!(matches!(pick().await, Err(Rejected::Failed { .. })));
    read_again();
    assert!(matches!(pick().await, Err(Rejected::NotAllowed { .. })), "another project's");
    assert_eq!(reaches(&a, "OURS").await, Ok(true));
}

/// Whether a secret is one the hub keeps for itself not read, it is handed on
/// to no thread, and no account is made to send it to its address.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_secret_that_may_be_the_hubs_own_is_not_handed_on() {
    let h = Hub::start("unread-hubs").await;
    let (_, thread) = project_and_thread(&h, "Work").await;
    let keys = &h.hub.way.keys;
    keys.put_hub_secret("a-machines-key", "pasted-0123456789", 1).unwrap();
    keys.put_secret("a-sign-in", &crate::signed_in::Held::token("tok-held".into()).to_secret(), 1).unwrap();
    let reached = async |name: &str| h.hub.way.thread_reaches_kept(&thread, name).await;
    let account = |credential: &str| h.owner("account.add", json!({ "name": "Lab", "kind": "key", "provider": "openai", "format": "openai", "address": "https://api.example.com/v1", "credential": credential, "models": { "gpt-x": "" } }));
    assert_eq!((reached("a-machines-key").await, reached("a-sign-in").await), (Ok(false), Ok(false)), "the premise");
    assert!(matches!(account("a-machines-key").await, Err(Rejected::Invalid { .. })) && matches!(account("a-sign-in").await, Err(Rejected::Invalid { .. })), "the premise");

    keys.test_conn().execute_batch("ALTER TABLE hub_secret RENAME TO away").unwrap();
    let (reach, added) = (reached("a-machines-key").await, account("a-machines-key").await);
    assert!(matches!(&reach, Err(Rejected::Failed { .. })) && matches!(&added, Err(Rejected::Failed { .. })), "{reach:?} {added:?}");
    keys.test_conn().execute_batch("ALTER TABLE away RENAME TO hub_secret").unwrap();
    let read_again = column_unread(&h, "secret_meta", "held");
    let (reach, added) = (reached("a-sign-in").await, account("a-sign-in").await);
    assert!(matches!(&reach, Err(Rejected::Failed { .. })) && matches!(&added, Err(Rejected::Failed { .. })), "{reach:?} {added:?}");
    read_again();
}

/// An item whose kind is not read is refused as that, to be asked again, by
/// every use and by its policy: never said to be not kept. But one kept from a
/// thread, and one out of its reach, stay to it as one not kept is, whichever
/// way the read fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_whose_kind_is_not_read_is_asked_for_again() {
    let h = Hub::start("unread-kind").await;
    let ((project, thread), (other, _)) = (project_and_thread(&h, "Trips").await, project_and_thread(&h, "Another").await);
    let agent = Actor::Thread { thread: thread.clone() };
    let bank = json!({ "username": "me", "password": "hunter2-correct", "urls": ["https://bank.example.com"] }).to_string();
    for (name, kind, value, owner) in [("BANK", "password", bank.as_str(), "workspace"), ("CARD", "card", A_CARD, "workspace"), ("CODES", "totp", SEED, "workspace"), ("THEIR_CARD", "card", A_CARD, &format!("project:{other}"))] {
        h.owner("secret.save", json!({ "name": name, "kind": kind, "value": value, "owner": owner })).await.unwrap();
    }
    const MACHINE: &str = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let used = async |name: &str, like: &str| {
        let (command, args) = match like {
            "BANK" => ("secret.login_fill", json!({ "login": name, "field": "password", "target": "T1", "node": MACHINE })),
            "CARD" => ("secret.card_fill", json!({ "card": name, "field": "card_number", "target": "T1", "node": MACHINE })),
            _ => ("secret.totp_code", json!({ "name": name })),
        };
        h.send(&agent, command, args).await.expect_err(name)
    };
    let failed = |refused: &Rejected, what: &str| assert!(matches!(refused, Rejected::Failed { error } if error.contains("keys.db")), "{what}: {refused:?}");
    let as_one = |refused: Rejected, name: &str| format!("{refused:?}").replace(name, "X");
    for name in ["BANK", "CARD", "CODES"] {
        let read_again = note_damaged(&h, name, "kind");
        failed(&used(name, name).await, name);
        failed(&h.owner("secret.set_policy", json!({ "secret": name, "projects": { &project: { "mode": "blanket" } } })).await.expect_err(name), "its policy");
        read_again();
    }
    let read_again = note_damaged(&h, "BANK", "kind");
    let why = h.hub.way.job_login_stands(&thread, "BANK", None, true).await.expect_err("no job");
    assert!(why.contains("keys.db"), "{why}");
    read_again();

    // A purchase's card, out of this thread's reach or never kept: one answer.
    let checked = async |card: &str| {
        let parts: Vec<pill_proto::NewPart> = serde_json::from_value(json!([{ "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 100, "currency": "EUR", "how_often": "once", "card": card }])).unwrap();
        h.hub.way.check_spend_cards(&agent, &parts).await.expect_err(card)
    };
    let read_again = column_unread(&h, "secret_meta", "kind");
    for card in ["CARD", "THEIR_CARD", "NO_CARD"] {
        failed(&checked(card).await, card);
    }
    read_again();
    let read_again = note_damaged(&h, "THEIR_CARD", "kind");
    assert_eq!(as_one(checked("THEIR_CARD").await, "THEIR_CARD"), as_one(checked("NO_CARD").await, "NO_CARD"));
    read_again();

    for name in ["BANK", "CARD", "CODES"] {
        h.owner("secret.set_policy", json!({ "secret": name, "allow_projects_list": false })).await.unwrap();
        let read_again = note_damaged(&h, name, "kind");
        assert_eq!(as_one(used(name, name).await, name), as_one(used("NONE", name).await, "NONE"), "{name}: its row");
        read_again();
        let read_again = column_unread(&h, "secret_meta", "kind");
        assert_eq!(as_one(used(name, name).await, name), as_one(used("NONE", name).await, "NONE"), "{name}: the store");
        read_again();
    }
}

/// The store not read just then is said in the same words of an item out of a
/// thread's reach and of one never kept, by every use, a purchase and an
/// unlock; and an item's own row not read is said of none the thread may not
/// know of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_not_read_tells_no_thread_of_an_item_kept_from_it() {
    let h = Hub::start("unread-oracle").await;
    let ((_, thread), (other, _)) = (project_and_thread(&h, "Trips").await, project_and_thread(&h, "Another").await);
    let agent = Actor::Thread { thread: thread.clone() };
    let keys = &h.hub.way.keys;
    let bank = json!({ "username": "me", "password": "hunter2-correct", "urls": ["https://bank.example.com"] }).to_string();
    for (kind, value) in [("password", bank.as_str()), ("card", A_CARD), ("totp", SEED)] {
        for (name, owner) in [("THEIRS", format!("project:{other}")), ("HIDDEN", "workspace".to_owned()), ("OURS", "workspace".to_owned())] {
            h.owner("secret.save", json!({ "name": format!("{name}/{kind}"), "kind": kind, "value": value, "owner": owner })).await.unwrap();
        }
        h.owner("secret.set_policy", json!({ "secret": format!("HIDDEN/{kind}"), "allow_projects_list": false })).await.unwrap();
    }
    const MACHINE: &str = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let raised = |spec: Value| -> Vec<pill_proto::NewPart> { serde_json::from_value(json!([spec])).unwrap() };
    // Each way an item is asked for by its name, and what it is refused with.
    let used = async |like: &str, name: &str| -> String {
        let refused = match like {
            "login_fill" => h.send(&agent, "secret.login_fill", json!({ "login": name, "field": "password", "target": "T1", "node": MACHINE })).await.map(drop),
            "card_fill" => h.send(&agent, "secret.card_fill", json!({ "card": name, "field": "card_number", "target": "T1", "node": MACHINE })).await.map(drop),
            "totp_code" => h.send(&agent, "secret.totp_code", json!({ "name": name })).await.map(drop),
            "job" => h.hub.way.job_login_stands(&thread, name, None, true).await.map_err(Rejected::invalid),
            "spend" => h.hub.way.check_spend_cards(&agent, &raised(json!({ "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 100, "currency": "EUR", "how_often": "once", "card": name }))).await,
            "unlock" => h.hub.way.check_vault_unlock_parts(&agent, &mut raised(json!({ "id": "u", "kind": "vault_unlock", "secret": name, "action": "card_fill", "reason": "Pay" }))).await,
            _ => unreachable!(),
        };
        format!("{:?}", refused.expect_err(name)).replace(name, "X")
    };
    let uses = [("login_fill", "password"), ("job", "password"), ("card_fill", "card"), ("spend", "card"), ("totp_code", "totp")];
    let stores = [("secret_meta", "kind"), ("secret_meta", "held"), ("secret_meta", "owner")];
    for (like, kind) in uses {
        let theirs = format!("THEIRS/{kind}");
        for (table, column) in stores {
            let read_again = column_unread(&h, table, column);
            let refused = used(like, &theirs).await;
            assert!(refused.contains("keys.db"), "{like}, {column}: {refused}");
            assert_eq!(refused, used(like, "NONE").await, "{like}, {column}");
            read_again();
        }
        keys.test_conn().execute_batch("ALTER TABLE hub_secret RENAME TO away").unwrap();
        assert_eq!(used(like, &theirs).await, used(like, "NONE").await, "{like}, the hub's own");
        keys.test_conn().execute_batch("ALTER TABLE away RENAME TO hub_secret").unwrap();
        let read_again = note_damaged(&h, &theirs, "kind");
        assert_eq!(used(like, &theirs).await, used(like, "NONE").await, "{like}, its row");
        read_again();
    }

    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    let ask = raised(json!({ "id": "u", "kind": "vault_unlock", "secret": "OURS/card", "action": "card_fill", "reason": "Pay" }));
    let Output::Raised { ask } = h.send(&agent, "ask.raise", json!({ "title": "Unlock the card?", "context": "The booking needs a card the owner keeps locked.", "parts": ask })).await.unwrap().output else { panic!() };
    for name in ["THEIRS/card", "HIDDEN/card"] {
        for (table, column) in stores.into_iter().chain([("secret_meta", "external_id")]) {
            let read_again = column_unread(&h, table, column);
            let refused = used("unlock", name).await;
            assert!(refused.contains("could not be read") || refused.contains("keys.db"), "{name}, {column}: {refused}");
            assert_eq!(refused, used("unlock", "NONE").await, "{name}, {column}");
            read_again();
        }
        let read_again = note_damaged(&h, name, "kind");
        assert_eq!(used("unlock", name).await, used("unlock", "NONE").await, "{name}: its row");
        read_again();
        // Where it was synced from, too.
        keys.test_conn().execute("UPDATE secret_meta SET source_id = 'vs_x', sync_state = 'merging' WHERE name = ?1", [name]).unwrap();
        assert_eq!(used("unlock", name).await, used("unlock", "NONE").await, "{name}: its source");
        keys.test_conn().execute("UPDATE secret_meta SET source_id = NULL, sync_state = NULL WHERE name = ?1", [name]).unwrap();
    }
    let read_again = note_damaged(&h, "OURS/card", "kind");
    assert!(used("unlock", "OURS/card").await.contains("keys.db"), "one it may know of is said to be not read");
    // A link's form, of an item given to other work since it was asked for.
    let linked = async || h.hub.way.vault_unlock_for_link(&ask, "u", "OURS/card", keys.try_secret_typed("OURS/card"), false).await;
    assert!(matches!(linked().await, Err(Rejected::Failed { .. })));
    keys.test_conn().execute("UPDATE secret_meta SET owner = ?1 WHERE name = 'OURS/card'", [format!("project:{other}")]).unwrap();
    let refused = linked().await;
    assert!(matches!(&refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    read_again();
}

/// An item its owner keeps from projects' lists is listed to no thread while
/// what is noted of it is not read; the owner is told which are not read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_item_not_read_is_listed_to_no_thread() {
    let h = Hub::start("unread-list").await;
    let (_, thread) = project_and_thread(&h, "Trips").await;
    // The only typed one, so that nothing else says a policy is to be read.
    h.owner("secret.save", json!({ "name": "HIDDEN_CARD", "kind": "card", "value": A_CARD, "label": "The card" })).await.unwrap();
    h.owner("secret.save", json!({ "name": "PLAIN", "kind": "generic", "value": "a-plain-0123456789" })).await.unwrap();
    h.owner("secret.set_policy", json!({ "secret": "HIDDEN_CARD", "allow_projects_list": false })).await.unwrap();
    let listed = async |actor: &Actor| {
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: Some(h.hub.way.as_ref()), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        crate::reads::read(&h.hub.way.record, &with, actor, "secrets.list", json!({})).await
    };
    let agent = Actor::Thread { thread };
    let names = |list: &Value| -> Vec<String> { list["secrets"].as_array().unwrap().iter().map(|one| one["name"].as_str().unwrap().to_owned()).collect() };
    assert_eq!(names(&listed(&agent).await.unwrap()), ["PLAIN"], "the premise");
    let one = async |name: &str| listed(&h.member).await.unwrap()["secrets"].as_array().unwrap().iter().find(|one| one["name"] == name).cloned().unwrap();
    for column in ["kind", "label", "meta_json"] {
        let read_again = note_damaged(&h, "HIDDEN_CARD", column);
        assert_eq!(names(&listed(&agent).await.unwrap()), ["PLAIN"], "{column}");
        assert_eq!(one("HIDDEN_CARD").await["kind_unread"], true, "{column}");
        read_again();
    }
    let read_again = column_unread(&h, "secret_meta", "kind");
    let refused = listed(&agent).await;
    assert!(refused.is_err(), "{refused:?}");
    read_again();

    let read_again = note_damaged(&h, "PLAIN", "owner");
    assert_eq!((&one("PLAIN").await["owner_unread"], &one("HIDDEN_CARD").await["owner_unread"]), (&json!(true), &Value::Null));
    // Kept under a name taken already, whosever that is.
    let refused = h.owner("secret.save", json!({ "name": "PLAIN", "kind": "generic", "value": "another-0123456789" })).await;
    assert!(matches!(&refused, Err(Rejected::SecretExists { owner: None, .. })), "{refused:?}");
    read_again();
}

/// SEC-7A: which of Proton Pass's items has another id is not told while one
/// it may be cannot be read: none of those is moved, added or let go until it
/// is.
#[test]
fn a_proton_item_unread_is_given_no_others_id() {
    let keys = keys_at("unread-adopt");
    let src = proton_source();
    let sql = |text: &str| assert_eq!(keys.test_conn().execute(text, []).unwrap(), 1, "{text}");
    // Two kept alike: which moved cannot be told, though one is not read.
    let first = [in_vault("Work", "vWork:a", "Mail", "one"), in_vault("Work", "vWork:b", "Mail", "one"), in_vault("Work", "vWork:c", "Bank", "two")];
    let both = ["vWork", "vHome"];
    reconcile_listed(&keys, &src, &first, &both, false, 1_000);
    let before = external_ids(&keys);
    sql("UPDATE secret_meta SET read_only = x'ff' WHERE external_id = 'vWork:a'");
    let then = [in_vault("Home", "vHome:d", "Mail", "one"), first[2].clone()];
    let done = reconcile_listed(&keys, &src, &then, &both, false, 2_000);
    assert_eq!((done.added, done.tombstoned, done.unchanged, done.unread), (0, 0, 1, 1), "{done:?}");
    // With none it may be told of, one gone upstream is.
    let done = reconcile_listed(&keys, &src, &first[..2], &both, false, 3_000);
    assert_eq!((done.tombstoned, done.unread), (1, 1), "{done:?}");
    sql("UPDATE secret_meta SET read_only = 0 WHERE external_id = 'vWork:a'");
    assert_eq!(external_ids(&keys), before, "each by the id it had");
    let done = reconcile_listed(&keys, &src, &then, &both, false, 4_000);
    assert_eq!((done.added, done.tombstoned, done.unread), (1, 2, 0), "{done:?}");
}

/// SEC-7A #85487 P2-1: a Proton Pass item that cannot be read, but is in the
/// pull by its own id, holds back no other: one deleted upstream is used no
/// more, a new one is kept, and a moved one is given its new id. Its own id is
/// given to no item like it.
#[test]
fn a_proton_item_unread_but_still_there_holds_back_no_other() {
    for allow_mass in [false, true] {
        let keys = keys_at(&format!("unread-there-{allow_mass}"));
        let src = proton_source();
        let mail = in_vault("Home", "vHome:mail", "Mail", "one");
        let first = [mail.clone(), in_vault("Work", "vWork:twin", "Mail", "one"), in_vault("Work", "vWork:bank", "Bank", "two"), in_vault("Work", "vWork:wiki", "Wiki", "three")];
        let both = ["vWork", "vHome"];
        reconcile_listed(&keys, &src, &first, &both, false, 1_000);
        let name = |id: &str| keys.synced_name_of("vs_test", id);
        let (twin, bank, wiki) = (name("vWork:twin").unwrap(), name("vWork:bank").unwrap(), name("vWork:wiki").unwrap());
        assert_eq!(keys.test_conn().execute("UPDATE secret_meta SET read_only = x'ff' WHERE external_id = 'vHome:mail'", []).unwrap(), 1);

        let then = [mail, in_vault("Home", "vHome:moved", "Wiki", "three"), in_vault("Work", "vWork:forum", "Forum", "four")];
        let done = reconcile_listed(&keys, &src, &then, &both, allow_mass, 2_000);
        assert_eq!((done.added, done.tombstoned, done.skipped, done.unread), (1, 2, 0, 1), "{done:?}");
        assert!([&twin, &bank].into_iter().all(|name| keys.provenance(name).unwrap().tombstoned()));
        assert_eq!(keys.provenance(&twin).unwrap().external_id, "vWork:twin", "not the id of the one like it");
        assert_eq!(name("vHome:moved"), Some(wiki));
        assert!(name("vWork:forum").is_some());
    }
}

/// SEC-7A #85487 P2-1: an item kept under another manager's prefix is none of
/// this one's, though which source synced it cannot be read: it is told by its
/// own manager's sources alone.
#[test]
fn another_managers_item_unread_holds_back_nothing() {
    let keys = keys_at("unread-other");
    let (proton, bitwarden) = (proton_source(), VaultSource { id: "vs_other".into(), ..source(SyncDirection::TwoWay) });
    let first = [in_vault("Work", "vWork:mail", "Mail", "one"), in_vault("Work", "vWork:bank", "Bank", "two")];
    reconcile(&keys, &proton, SALT, &first, true, false, 1_000).unwrap();
    let theirs = login("theirs", "Theirs", "three");
    reconcile(&keys, &bitwarden, SALT, std::slice::from_ref(&theirs), true, false, 1_000).unwrap();
    assert_eq!(keys.test_conn().execute("UPDATE secret_meta SET source_id = x'ff' WHERE external_id = 'theirs'", []).unwrap(), 1);

    let then = [first[0].clone(), in_vault("Work", "vWork:forum", "Forum", "four")];
    let done = reconcile(&keys, &proton, SALT, &then, true, false, 2_000).unwrap();
    assert_eq!((done.added, done.tombstoned, done.unread), (1, 1, 0), "{done:?}");
    let done = reconcile(&keys, &bitwarden, SALT, &[theirs], true, false, 2_000).unwrap();
    assert_eq!((done.added, done.skipped, done.unread), (0, 1, 1), "{done:?}");
    assert_eq!((keeps_unread(&keys, &proton), keeps_unread(&keys, &bitwarden)), (false, true));
}

/// SEC-7A #85487 P2-1: a Proton Pass item not read and not in the pull by its
/// own id holds back what may be it, as far as that can be told: by its item
/// id and its fingerprint where both are read, else any new one. One deleted
/// upstream that none of those may be is used no more all the same.
#[test]
fn a_proton_item_unread_holds_back_only_what_may_be_it() {
    let first = [in_vault("Work", "vWork:mail", "Mail", "one"), in_vault("Work", "vWork:bank", "Bank", "two")];
    let forum = in_vault("Work", "vWork:forum", "Forum", "three");
    // What is not read, what the pull has, how many of it are kept.
    for (at, (column, then, added)) in [
        ("read_only", vec![forum.clone()], 1),
        ("read_only", vec![in_vault("Work", "vNew:mail", "Post", "four"), forum.clone()], 1),
        ("synced_hash", vec![forum.clone()], 0),
        // There by its own id, it is none of the others: not one just like it,
        // nor any where its fingerprint is what cannot be read.
        ("read_only", vec![first[0].clone(), in_vault("Work", "vWork:copy", "Mail", "one"), forum.clone()], 2),
        ("synced_hash", vec![first[0].clone(), forum.clone()], 1),
        ("external_id", vec![first[0].clone(), forum.clone()], 0),
        ("source_id", vec![first[0].clone(), forum.clone()], 1),
    ]
    .into_iter()
    .enumerate()
    {
        let keys = keys_at(&format!("unread-may-be-{at}"));
        let src = proton_source();
        reconcile(&keys, &src, SALT, &first, true, false, 1_000).unwrap();
        let bank = keys.synced_name_of("vs_test", "vWork:bank").unwrap();
        assert_eq!(keys.test_conn().execute(&format!("UPDATE secret_meta SET {column} = x'ff' WHERE external_id = 'vWork:mail'"), []).unwrap(), 1);
        let done = reconcile(&keys, &src, SALT, &then, true, false, 2_000).unwrap();
        assert_eq!((done.added, done.tombstoned, done.unread), (added, 1, 1), "{at} {column}: {done:?}");
        assert!(keys.provenance(&bank).unwrap().tombstoned(), "{at} {column}");
    }
}

/// SEC-7A #85487 M1: a Proton Pass login kept under an old share's id is not
/// taken for gone while the one the pull tells of may be another, not read:
/// nor where that one cannot be kept, as it tells nothing but its id. Read
/// again, it is given its new id.
#[test]
fn a_proton_item_under_an_old_id_is_not_gone_while_one_is_unread() {
    for password in ["two", ""] {
        let keys = keys_at(&format!("unread-old-id-{}", password.len()));
        let src = proton_source();
        reconcile(&keys, &src, SALT, &[in_vault("Work", "shareOld:mail", "Mail", "one"), in_vault("Work", "shareOld:bank", "Bank", "two")], true, false, 1_000).unwrap();
        let before = external_ids(&keys);
        let sql = |text: &str| assert_eq!(keys.test_conn().execute(text, []).unwrap(), 1, "{text}");
        sql("UPDATE secret_meta SET external_id = x'ff' WHERE external_id = 'shareOld:mail'");
        let then = [in_vault("Work", "vWork:mail", "Mail", "one"), in_vault("Work", "vWork:bank", "Bank", password)];
        for now in [2_000, 3_000] {
            let done = reconcile(&keys, &src, SALT, &then, true, false, now).unwrap();
            assert_eq!((done.added, done.tombstoned, done.unread), (0, 0, 1), "{password:?}: {done:?}");
        }
        sql("UPDATE secret_meta SET external_id = 'shareOld:mail' WHERE typeof(external_id) = 'blob'");
        assert_eq!(external_ids(&keys), before);
        let done = reconcile(&keys, &src, SALT, &then, true, false, 4_000).unwrap();
        assert_eq!((done.added, done.tombstoned, done.unread), (0, 0, 0), "{password:?}: {done:?}");
        assert!(external_ids(&keys).iter().all(|(_, id)| id.starts_with("vWork:")));
    }
}

/// SEC-7A Review 1 M1: an item a pull could not read is still told where, in
/// the same run or a later one, another's write-back that had failed the same
/// way goes through.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_mended_hides_no_item_unread() {
    let h = Hub::start("unread-mended").await;
    let (id, names) = synced_vault(&h, "UnreadMended", &["Unread", "Mended"]).await;
    for mode in ["both", "push"] {
        edit(&h, &names[1], mode).await.unwrap();
        provenance_reads(&h, &names[1], false);
        sync(&h, &id, "push").await;
        assert_eq!(h.hub.way.keys.writebacks(&id)[0].last_error.as_deref(), Some(STORE_FAILED), "the premise");
        provenance_reads(&h, &names[1], true);
        provenance_reads(&h, &names[0], false);
        if mode == "push" {
            sync(&h, &id, "pull").await;
        }
        assert_eq!(sync(&h, &id, mode).await["pushed"], 1, "{mode}");
        assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some(STORE_FAILED), "{mode}");
        provenance_reads(&h, &names[0], true);
        sync(&h, &id, "pull").await;
        assert_eq!(status(&h, &id).await.last_error_code, None, "{mode}");
    }
}

/// SEC-7A: disconnecting a source takes with it, or keeps as the owner's own,
/// an item of its whose provenance cannot be read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_disconnected_leaves_no_item_unread() {
    let h = Hub::start("unread-disconnect").await;
    let keys = &h.hub.way.keys;
    for (vault, keep) in [("UnreadGoes", false), ("UnreadStays", true)] {
        let (id, names) = synced_vault(&h, vault, &["One"]).await;
        provenance_reads(&h, &names[0], false);
        h.owner("vault.source_delete", json!({ "id": id, "keep_items": keep })).await.unwrap();
        assert_eq!((keys.secret_kept(&names[0]), keys.try_provenance(&names[0])), (keep, Ok(None)), "{vault}");
    }
}

/// SEC-7A: disconnected to keep its items, a source keeps none that may have
/// been deleted already where that cannot be read: refused, and as it was. It
/// is let go of without them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_that_may_be_deleted_is_not_kept_unread() {
    let h = Hub::start("unread-keep").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "UnreadKeep", &["Deleted", "Live"]).await;
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    keys.writeback_done(&id, &names[0]).unwrap();
    let set = |column: &str, value: &str| assert_eq!(keys.test_conn().execute(&format!("UPDATE secret_meta SET {column} = {value} WHERE name = ?1"), [&names[0]]).unwrap(), 1);
    let gone = |keep: bool| h.owner("vault.source_delete", json!({ "id": id, "keep_items": keep }));
    set("tombstoned_at", "x'ff'");
    let refused = gone(true).await.expect_err("it may be deleted").to_string();
    assert_eq!(refused, v::KEEP_LOGINS_UNREAD);
    h.hub.way.vault_source(&id).await.expect("still there");
    assert!(names.iter().all(|name| keys.secret_kept(name)));
    gone(false).await.unwrap();
    assert!(!names.iter().any(|name| keys.secret_kept(name)));

    // Known to be deleted, though nothing else of it is read: it goes.
    let (id, names) = synced_vault(&h, "UnreadKeepKnown", &["Deleted", "Live"]).await;
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    keys.writeback_done(&id, &names[0]).unwrap();
    provenance_reads(&h, &names[0], false);
    h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    assert_eq!((keys.secret_kept(&names[0]), keys.secret_kept(&names[1])), (false, true));
}

/// SEC-7A #85487 P2-2: an item kept whose source's id cannot be read, or whose
/// source is gone, is one no disconnect lets go of: the owner deletes it, with
/// its policy, and no source tells of it any more. Its manager still has it,
/// so the next pull adds it as new. One whose source is there is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_of_no_source_known_is_deleted_here() {
    let h = Hub::start("unread-source").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "UnreadSource", &["Lost", "Other"]).await;
    let source_is = |name: &str, value: rusqlite::types::Value| assert_eq!(keys.test_conn().execute("UPDATE secret_meta SET source_id = ?2 WHERE name = ?1", rusqlite::params![name, value]).unwrap(), 1);
    let lost = rusqlite::types::Value::Blob(vec![0xff; 40]);

    h.owner("secret.set_policy", json!({ "secret": names[0], "assistant": { "mode": "blanket" } })).await.unwrap();
    policy_of(&h, &names[0]).await;
    source_is(&names[0], lost.clone());
    assert_eq!(sync(&h, &id, "pull").await["error"], STORE_FAILED, "the premise");
    let deleted = h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    assert!(matches!(deleted.output, Output::SecretDeleted { gone: true, .. }), "{:?}", deleted.output);
    assert!(!keys.secret_kept(&names[0]) && !has_policy(&h, &names[0]).await);
    assert_eq!(owed(&h, &id), [], "nothing is owed: no source is known to owe it to");
    let pulled = sync(&h, &id, "pull").await;
    assert!(pulled["error"].is_null(), "{pulled}");
    assert_eq!(status(&h, &id).await.last_error_code, None);
    assert_eq!(keys.provenance(&names[0]).unwrap().source_id, id, "there again, and read");
    assert!(!has_policy(&h, &names[0]).await, "granted nothing of the one before");

    // Its source disconnected first: the item stays, and is deleted all the same.
    source_is(&names[0], lost);
    h.owner("vault.source_delete", json!({ "id": id })).await.unwrap();
    assert!(keys.secret_kept(&names[0]) && !keys.secret_kept(&names[1]), "the premise");
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    assert!(!keys.secret_kept(&names[0]));

    // Not read for something else: refused while its source is there, and
    // deleted where the record has that source no more.
    let (id, names) = synced_vault(&h, "UnreadSourceThere", &["One"]).await;
    provenance_reads(&h, &names[0], false);
    not_read(h.owner("secret.delete", json!({ "name": names[0] })).await.expect_err("its source would add it again"));
    assert!(keys.secret_kept(&names[0]));
    source_is(&names[0], rusqlite::types::Value::Text(format!("{id}-gone")));
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    assert!(!keys.secret_kept(&names[0]));
}

/// Whatever is owed for `name`, to whomever, read or not.
fn owed_for(h: &Hub, name: &str) -> i64 {
    h.hub.way.keys.test_conn().query_row("SELECT count(*) FROM vault_sync_queue WHERE name = ?1", [name], |row| row.get(0)).unwrap()
}

/// Whether 1Password's stand-in has the item `external_id`.
fn upstream_has(external_id: &str) -> bool {
    adapters().onepassword.vault.lock().unwrap().items.contains_key(external_id)
}

/// `column` of what is owed for `name` holding what it never does, or `was`.
fn queue_reads(h: &Hub, name: &str, column: &str, was: Option<&str>) {
    let value = was.map_or(rusqlite::types::Value::Blob(vec![0xff]), |was| rusqlite::types::Value::Text(was.to_owned()));
    assert_eq!(h.hub.way.keys.test_conn().execute(&format!("UPDATE vault_sync_queue SET {column} = ?2 WHERE name = ?1"), rusqlite::params![name, value]).unwrap(), 1);
}

/// SEC-7A #87487 P1, #87600 P2-A: what an item owes goes with it. A delete
/// still owed of one let go of here alone is never sent for the login a pull
/// next keeps under its name, whether the first is still upstream or not, and
/// whether the owner let it go in Settings or on the socket.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_owed_goes_with_its_item() {
    let h = Hub::start("owed-delete").await;
    let keys = &h.hub.way.keys;
    for (vault, on_the_socket, still_there) in [("OwedA", false, true), ("OwedB", false, false), ("OwedC", true, true), ("OwedD", true, false)] {
        let (id, names) = synced_vault(&h, vault, &["Mail"]).await;
        let name = &names[0];
        h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        assert_eq!(owed_for(&h, name), 1, "the premise: its delete is owed");
        keys.test_conn().execute("UPDATE secret_meta SET source_id = x'ff' WHERE name = ?1", [name]).unwrap();
        if on_the_socket {
            assert_eq!(dropped_on_the_socket(&h, name).await.unwrap(), Ok(true), "{vault}");
        } else {
            h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        }
        assert_eq!((keys.secret_kept(name), owed_for(&h, name)), (false, 0), "{vault}");

        // Another login of its title, listed first, takes the name.
        let (old, new) = (format!("{vault}-Mail"), format!("{vault}-Another"));
        if !still_there {
            adapters().onepassword.remove_upstream(&old);
        }
        adapters().onepassword.put_upstream(&open_source(keys, &id).unwrap().salt.clone(), login(&new, "Mail", "another").with(|i| i.vault = Some(vault.into())));
        let ran = sync(&h, &id, "both").await;
        assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(0), None), "{vault}: {ran}");
        assert_eq!(keys.provenance(name).unwrap().external_id, new, "{vault}: the premise");
        assert_eq!((upstream_has(&new), upstream_has(&old)), (true, still_there), "{vault}");
        assert_eq!(owed(&h, &id), [], "{vault}");
    }
}

/// SEC-7A #87487 P1: a delete left behind by an item let go of before what it
/// owed went with it is not sent for the login kept under its name since: that
/// one is as upstream has it, so nothing is owed for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_left_behind_is_sent_for_no_other() {
    let h = Hub::start("left-delete").await;
    let (id, names) = synced_vault(&h, "LeftDelete", &["Mail"]).await;
    let keys = &h.hub.way.keys;
    keys.queue_writeback(&id, &names[0], "delete", None, h.hub.way.clock.now()).unwrap();
    assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Synced, "the premise");
    assert_eq!(sync(&h, &id, "both").await["pushed"], 0);
    assert!(upstream_has("LeftDelete-Mail") && keys.secret_kept(&names[0]));
    assert_eq!(owed(&h, &id), []);
}

/// SEC-7A #87600: a delete the owner made, given up on, and its login found
/// upstream by a pull since, is owed still, and sent on the owner's own sync:
/// it is never taken for one left behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_given_up_on_and_found_again_is_sent_on_the_owners_sync() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("delete-again").await;
    let keys = &h.hub.way.keys;
    for mode in ["push", "both"] {
        let vault = format!("DeleteAgain {mode}");
        let (id, names) = synced_vault(&h, &vault, &["Mail"]).await;
        let name = &names[0];
        set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
        h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        sync(&h, &id, "push").await;
        assert_eq!(owed(&h, &id), [(name.clone(), WRITEBACK_TRIES_MOST)], "the premise: given up on");
        sync(&h, &id, "pull").await;
        let prov = keys.provenance(name).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned_at), (SyncState::Failed, None), "the premise: found again");

        set(&h, &id, json!({})).await;
        assert_eq!(sync(&h, &id, mode).await["pushed"], 1, "{mode}");
        assert!(!upstream_has(&format!("{vault}-Mail")) && !keys.secret_kept(name), "{mode}");
        assert_eq!(owed(&h, &id), []);
    }
}

/// SEC-7A: an item deleted here, its delete owed past the grace, is not let go
/// of by a pull that still finds it: what it owes would go with it, and the
/// next pull would add it again. Gone upstream, it goes.
#[test]
fn a_delete_owed_past_the_grace_is_still_owed() {
    let keys = keys_at("owed-past-grace");
    let src = source(SyncDirection::TwoWay);
    let all = [login("a", "GitHub", "one"), login("b", "GitLab", "two")];
    reconcile(&keys, &src, SALT, &all, true, false, 1_000).unwrap();
    let name = keys.synced_name_of("vs_test", "a").unwrap();
    keys.set_provenance(&name, &Provenance { sync_state: SyncState::Pending, tombstoned_at: Some(1_000), ..keys.provenance(&name).unwrap() }).unwrap();
    keys.queue_writeback("vs_test", &name, "delete", None, 1_000).unwrap();
    let late = 2_000 + v::VAULT_TOMBSTONE_GRACE_MS;
    let done = reconcile(&keys, &src, SALT, &all, true, false, late).unwrap();
    assert_eq!((done.pruned.len(), done.added), (0, 0), "{done:?}");
    assert_eq!(keys.writeback_of("vs_test", &name).map(|queued| queued.op).as_deref(), Some("delete"));
    let done = reconcile(&keys, &src, SALT, &all[1..], true, false, late).unwrap();
    assert_eq!((done.pruned, keys.writeback_of("vs_test", &name)), (vec![name], None));
}

/// SEC-7A #87487 P2 #3: a change owed that cannot be read, or that notes no id
/// of whom it is owed to, is told, counted, and still owed; it holds back no
/// other, whose going through hides nothing of it. Read again, it is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_owed_unread_is_told_and_holds_back_no_other() {
    let h = Hub::start("unread-owed").await;
    let (id, names) = synced_vault(&h, "UnreadOwed", &["One", "Two"]).await;
    let keys = &h.hub.way.keys;
    let told = || async { let now = status(&h, &id).await; (now.last_error_code, now.pending_writebacks, now.failed_writebacks) };
    let unread = (Some(STORE_FAILED.to_owned()), 1, 0);
    for (column, was) in [("op", "upsert"), ("source_id", id.as_str())] {
        for name in &names {
            edit(&h, name, column).await.unwrap();
        }
        queue_reads(&h, &names[0], column, None);
        // By a push alone, no pull having told of it.
        let ran = sync(&h, &id, "push").await;
        assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(1), Some(STORE_FAILED)), "{column}: {ran}");
        assert_eq!(upstream_password("UnreadOwed", "Two"), column);
        assert_eq!(told().await, unread, "{column}");

        // Nor hidden by one that had failed the same way and goes through.
        edit(&h, &names[1], "mended").await.unwrap();
        provenance_reads(&h, &names[1], false);
        sync(&h, &id, "push").await;
        provenance_reads(&h, &names[1], true);
        assert_eq!(keys.writebacks(&id)[0].last_error.as_deref(), Some(STORE_FAILED), "the premise");
        assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
        assert_eq!(told().await, unread, "{column}");
        let ran = sync(&h, &id, "pull").await;
        assert_eq!((ran["error"].as_str(), keys.provenance(&names[0]).unwrap().sync_state), (Some(STORE_FAILED), SyncState::Pending), "{column}: {ran}");
        assert_eq!(told().await, unread, "{column}");

        queue_reads(&h, &names[0], column, Some(was));
        let ran = sync(&h, &id, "both").await;
        assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(1), None), "{column}: {ran}");
        assert_eq!((upstream_password("UnreadOwed", "One").as_str(), told().await), (column, (None, 0, 0)));
    }
}

/// SEC-7A #87487 P2 #3: a change owed that cannot be read makes no run due, and
/// is told by the schedule all the same. Its login changed again, or let go,
/// is owed anew, or nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_owed_unread_is_told_unasked_and_owed_anew() {
    let h = Hub::start("unread-owed-tick").await;
    let (id, names) = synced_vault(&h, "UnreadOwedTick", &["One"]).await;
    let (keys, name) = (&h.hub.way.keys, &names[0]);
    for column in ["op", "source_id"] {
        edit(&h, name, "first").await.unwrap();
        queue_reads(&h, name, column, None);
        assert_eq!(status(&h, &id).await.last_error_code, None, "the premise");
        h.hub.way.vault_sync_tick().await;
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code.as_deref(), now.pending_writebacks, now.halted), (Some(STORE_FAILED), 1, false), "{column}: {now:?}");

        edit(&h, name, column).await.unwrap();
        assert_eq!((owed_for(&h, name), owed(&h, &id)), (1, vec![(name.clone(), 0)]), "{column}");
        let ran = sync(&h, &id, "both").await;
        assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(1), None), "{column}: {ran}");
        assert_eq!((upstream_password("UnreadOwedTick", "One").as_str(), status(&h, &id).await.last_error_code), (column, None));
        assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Synced);
    }
    // Upstream's kept in a conflict lets go of it too.
    edit(&h, name, "mine").await.unwrap();
    queue_reads(&h, name, "source_id", None);
    keys.set_provenance(name, &Provenance { sync_state: SyncState::Conflict, ..keys.provenance(name).unwrap() }).unwrap();
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
    assert_eq!((owed_for(&h, name), status(&h, &id).await.last_error_code), (0, None));
}

/// Made to write nothing back past the hub's own check, as a source kept from
/// before its manager stopped.
async fn writes_back_no_more(h: &Hub, id: &str) {
    use pill_vault_sync::memory::MEMORY_MODE;
    let before = v::VaultSourceUpdate { id: id.to_owned(), settings: Some([(MEMORY_MODE.to_owned(), "read_only".to_owned())].into()), ..Default::default() };
    h.hub.way.apply_now(Envelope::new(format!("no-more {id}"), h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();
}

/// SEC-7A #88042 Minor 2: what a source whose manager writes nothing back owes
/// and cannot be read is let go with the rest, by a run or by a change of it,
/// and the error it told with it: no change or delete is taken that would
/// replace it. An edit with nothing upstream is the owner's to settle still, a
/// delete is none such, and what an item in conflict owes goes as he settles it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_owed_unread_is_let_go_where_nothing_is_written_back() {
    use pill_vault_sync::memory::MEMORY_MODE;
    let h = Hub::start("unread-no-more").await;
    let keys = &h.hub.way.keys;
    for (by, column) in [("a run", "op"), ("a run", "source_id"), ("a change", "op"), ("a change", "source_id")] {
        let case = format!("{by}, {column}");
        let vault = format!("UnreadNoMore {case}");
        let (id, names) = synced_vault(&h, &vault, &["Edited", "Deleted", "MadeAgain", "GoneDeleted", "Settled", "Conflict"]).await;
        for n in [0, 2, 4, 5] {
            edit(&h, &names[n], "local-edit").await.unwrap();
        }
        for n in [1, 3] {
            h.owner("secret.delete", json!({ "name": names[n] })).await.unwrap();
        }
        let put = |n: usize, change: &dyn Fn(&mut Provenance)| {
            let mut prov = keys.provenance(&names[n]).unwrap();
            change(&mut prov);
            assert!(keys.set_provenance(&names[n], &prov).unwrap());
        };
        put(2, &|prov| prov.external_hash = None);
        put(3, &|prov| prov.external_hash = None);
        put(4, &|prov| prov.sync_state = SyncState::Synced);
        put(5, &|prov| prov.sync_state = SyncState::Conflict);
        for name in &names {
            queue_reads(&h, name, column, None);
        }
        // Of no item kept, and one whose name is not read.
        keys.queue_writeback(&id, "1p/none such", "upsert", None, 1).unwrap();
        queue_reads(&h, "1p/none such", "op", None);
        keys.queue_writeback(&id, "1p/unnamed", "upsert", None, 1).unwrap();
        queue_reads(&h, "1p/unnamed", "name", None);
        h.hub.way.vault_sync_tick().await;
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code.as_deref(), now.pending_writebacks), (Some(STORE_FAILED), 8), "{case}: the premise");
        let sent = batches_of(&id);
        writes_back_no_more(&h, &id).await;

        if by == "a run" {
            sync(&h, &id, "push").await;
        } else {
            set(&h, &id, json!({ MEMORY_MODE: "read_only", "note": "changed" })).await;
        }
        let left = keys.writebacks_owed(&id).unwrap();
        assert_eq!((left.items.len(), left.unread), (0, vec![names[5].clone()]), "{case}: the conflict's alone is left");
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code.as_deref(), now.pending_writebacks), (Some(STORE_FAILED), 1), "{case}: and is told");
        let states: Vec<_> = names.iter().map(|name| keys.provenance(name).unwrap()).map(|prov| (prov.sync_state, prov.tombstoned())).collect();
        let (synced, conflict) = ((SyncState::Synced, false), (SyncState::Conflict, false));
        assert_eq!(states, [synced, synced, conflict, synced, synced, conflict], "{case}");

        // Settled, and nothing is told any more.
        h.owner("vault.conflict_resolve", json!({ "name": names[5], "resolution": "keep_upstream" })).await.unwrap();
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code, now.pending_writebacks), (None, 0), "{case}");
        for n in [0, 1, 3, 5] {
            assert!(keys.try_secret_raw(&names[n]).unwrap().unwrap().0.contains("upstream"), "{case}: {} is upstream's", names[n]);
        }
        assert_eq!(batches_of(&id), sent, "{case}: nothing is sent");
    }
}

/// SEC-7A #89057 P2-1: what was left behind, and reads, is let go too where
/// nothing is written back, by a run or by a change of the source, and its error
/// with it: of an item as upstream has it, gone there, kept no more, or another
/// source's, which is owed what it was. An item's in conflict, or not read
/// itself, stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_left_behind_is_let_go_where_nothing_is_written_back() {
    use pill_vault_sync::memory::MEMORY_MODE;
    let h = Hub::start("left-no-more").await;
    let keys = &h.hub.way.keys;
    for by in ["push", "pull", "a change"] {
        let vault = format!("LeftNoMore {by}");
        let (id, names) = synced_vault(&h, &vault, &["Synced", "Gone", "Conflict", "Unread"]).await;
        let [synced, gone, conflict, unread] = &names[..] else { panic!("{names:?}") };
        let (other, others) = synced_vault(&h, &format!("LeftNoMoreOther {by}"), &["Bank"]).await;
        let bank = &others[0];
        adapters().onepassword.remove_upstream(&format!("{vault}-Gone"));
        sync(&h, &id, "pull").await;
        assert_eq!(keys.provenance(gone).unwrap().sync_state, SyncState::Tombstoned, "{by}: the premise");
        // Another source's own, given up on: what is left behind here under its
        // name is counted, and told, as failed.
        edit(&h, bank, "local-edit").await.unwrap();
        let failed = Provenance { sync_state: SyncState::Failed, ..keys.provenance(bank).unwrap() };
        keys.set_provenance(bank, &failed).unwrap();
        let missing = format!("1p/none such {by}");
        let left = [synced, gone, &missing, bank];
        for name in left {
            keys.queue_writeback(&id, name, "upsert", None, 1).unwrap();
            keys.writeback_gave_up(&id, name, "memory_refused", WRITEBACK_TRIES_MOST).unwrap();
        }
        sync(&h, &id, "pull").await;
        let now = status(&h, &id).await;
        assert_eq!((now.pending_writebacks, now.failed_writebacks, now.last_error_code.as_deref()), (4, 1, Some("memory_refused")), "{by}: the premise");
        let states = || names.iter().map(|name| keys.provenance(name).unwrap().sync_state).collect::<Vec<_>>();
        assert_eq!(states(), [SyncState::Synced, SyncState::Tombstoned, SyncState::Synced, SyncState::Synced], "{by}: the premise");
        // Changed there as well, so a pull leaves it in conflict.
        let opened = open_source(keys, &id).unwrap();
        adapters().onepassword.put_upstream(&opened.salt, login(&format!("{vault}-Conflict"), "Conflict", "upstream too").with(|i| i.vault = Some(vault.clone())));
        edit(&h, conflict, "local-edit").await.unwrap();
        keys.set_provenance(conflict, &Provenance { sync_state: SyncState::Conflict, ..keys.provenance(conflict).unwrap() }).unwrap();
        keys.queue_writeback(&id, unread, "upsert", None, 1).unwrap();
        provenance_reads(&h, unread, false);
        let sent = batches_of(&id);
        writes_back_no_more(&h, &id).await;

        match by {
            "a change" => set(&h, &id, json!({ MEMORY_MODE: "read_only", "note": "changed" })).await,
            mode => drop(sync(&h, &id, mode).await),
        }
        let mut kept = vec![conflict.clone(), unread.clone()];
        kept.sort();
        let mut owes: Vec<_> = owed(&h, &id).into_iter().map(|(name, _)| name).collect();
        owes.sort();
        assert_eq!(owes, kept, "{by}: neither the conflict's nor the one's not read");
        let now = status(&h, &id).await;
        assert_eq!((now.pending_writebacks, now.failed_writebacks, now.last_error_code.as_deref()), (2, 0, Some(STORE_FAILED)), "{by}: what is not read is told");

        // Read again, it goes as well, and the error with a pull that reads it.
        provenance_reads(&h, unread, true);
        sync(&h, &id, "pull").await;
        assert_eq!(owed(&h, &id), [(conflict.clone(), 0)], "{by}");
        let now = status(&h, &id).await;
        assert_eq!((now.pending_writebacks, now.failed_writebacks, now.last_error_code), (1, 0, None), "{by}: nor told by a pull again");
        assert_eq!(states(), [SyncState::Synced, SyncState::Tombstoned, SyncState::Conflict, SyncState::Synced], "{by}");

        assert_eq!((owed(&h, &other), keys.provenance(bank)), (vec![(bank.clone(), 0)], Some(failed)), "{by}: the other source is owed what it was");
        assert_eq!(batches_of(&id), sent, "{by}: nothing is sent");
    }
}

/// SEC-7A #89057 P2-1: with nothing else left, the error of what was left behind
/// goes with it by a push alone; and a write-back whose item was let go, but not
/// itself, as the store failed between, goes at the schedule's next run. A
/// delete whose item was not let go is owed still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_left_behind_goes_with_its_error_and_at_the_next_run() {
    let h = Hub::start("left-last").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LeftLast", &["Mail"]).await;
    keys.queue_writeback(&id, &names[0], "delete", None, 1).unwrap();
    keys.writeback_gave_up(&id, &names[0], "memory_refused", WRITEBACK_TRIES_MOST).unwrap();
    seed(&h, &id, |status| {
        status.pending_writebacks = 1;
        status.last_error_code = Some("memory_refused".into());
    })
    .await;
    writes_back_no_more(&h, &id).await;
    let now = status(&h, &id).await;
    assert_eq!((now.pending_writebacks, now.last_error_code.as_deref()), (1, Some("memory_refused")), "the premise");
    sync(&h, &id, "push").await;
    let now = status(&h, &id).await;
    assert_eq!((now.pending_writebacks, now.failed_writebacks, now.last_error_code), (0, 0, None));

    let (id, names) = synced_vault(&h, "LeftBetween", &["Mail"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    writes_back_no_more(&h, &id).await;
    keys.test_conn().execute_batch("CREATE TRIGGER kept BEFORE DELETE ON vault_sync_queue BEGIN SELECT RAISE(ABORT, 'kept'); END").unwrap();
    sync(&h, &id, "push").await;
    keys.test_conn().execute_batch("DROP TRIGGER kept").unwrap();
    assert_eq!((keys.provenance(&names[0]).unwrap().sync_state, owed(&h, &id)), (SyncState::Synced, vec![(names[0].clone(), 0)]), "the premise");
    assert_eq!(status(&h, &id).await.pending_writebacks, 1, "and is counted");
    h.hub.way.vault_sync_tick().await;
    assert_eq!((owed(&h, &id), status(&h, &id).await.pending_writebacks), (vec![], 0));

    // The other way round: its item not let go, a delete the owner made is owed
    // still, and is never taken for one left behind.
    let (id, names) = synced_vault(&h, "LeftOwed", &["Mail"]).await;
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    writes_back_no_more(&h, &id).await;
    keys.test_conn().execute_batch("CREATE TRIGGER kept BEFORE UPDATE ON secret_meta BEGIN SELECT RAISE(ABORT, 'kept'); END").unwrap();
    sync(&h, &id, "push").await;
    keys.test_conn().execute_batch("DROP TRIGGER kept").unwrap();
    let prov = keys.provenance(&names[0]).unwrap();
    assert_eq!((prov.sync_state, prov.tombstoned(), owed(&h, &id)), (SyncState::Pending, true, vec![(names[0].clone(), 0)]));
    sync(&h, &id, "push").await;
    let prov = keys.provenance(&names[0]).unwrap();
    assert_eq!((prov.sync_state, prov.tombstoned(), owed(&h, &id)), (SyncState::Synced, false, vec![]));
}

/// SEC-7A #88042 Minor 2, #87936 note 2: as a source's write-backs are let go by
/// a push alone, its error goes with the last of what cannot be read, is
/// `store_failed` while any is left, and is a failed pull's while it is one's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_left_unread_is_told_as_write_backs_are_let_go() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("unread-let-go").await;
    let told = |id: String| { let h = &h; async move { status(h, &id).await.last_error_code } };

    // The last of it goes.
    let (id, names) = synced_vault(&h, "LetGoAll", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    queue_reads(&h, &names[0], "op", None);
    sync(&h, &id, "push").await;
    assert_eq!(told(id.clone()).await.as_deref(), Some(STORE_FAILED), "the premise");
    writes_back_no_more(&h, &id).await;
    let ran = sync(&h, &id, "push").await;
    assert_eq!((ran["error"].as_str(), told(id.clone()).await, owed_for(&h, &names[0])), (None, None, 0), "{ran}");

    // A write-back's error, let go with it, while another item is not read.
    let (id, names) = synced_vault(&h, "LetGoLeft", &["Refused", "Unread"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
    sync(&h, &id, "push").await;
    assert_eq!(told(id.clone()).await.as_deref(), Some("memory_refused"), "the premise");
    edit(&h, &names[1], "local-edit").await.unwrap();
    queue_reads(&h, &names[1], "op", None);
    provenance_reads(&h, &names[1], false);
    writes_back_no_more(&h, &id).await;
    sync(&h, &id, "push").await;
    assert_eq!((told(id.clone()).await.as_deref(), owed_for(&h, &names[1])), (Some(STORE_FAILED), 1), "never none, for the next tick to tell");
    provenance_reads(&h, &names[1], true);
    sync(&h, &id, "push").await;
    assert_eq!((told(id.clone()).await.as_deref(), owed_for(&h, &names[1])), (Some(STORE_FAILED), 0), "let go once its item is read, which no pull has yet");
    sync(&h, &id, "pull").await;
    assert_eq!(told(id.clone()).await, None, "a pull read it");

    // Its last pull failed so: that is no write-back's to clear.
    let (id, names) = synced_vault(&h, "LetGoPull", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    queue_reads(&h, &names[0], "op", None);
    // After the change of it, which forgets the pulls that failed before.
    writes_back_no_more(&h, &id).await;
    pull_failed(&h, &id).await;
    seed(&h, &id, |status| status.last_error_code = Some(STORE_FAILED.into())).await;
    sync(&h, &id, "push").await;
    assert_eq!((told(id.clone()).await.as_deref(), owed_for(&h, &names[0])), (Some(STORE_FAILED), 0));
}

/// SEC-7A #87936 note 1: a delete left behind under the name of a login gone
/// upstream, or of another source's, is sent for neither, and costs that other
/// source nothing it is owed, read or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_left_behind_is_sent_for_none_gone_nor_anothers() {
    let h = Hub::start("left-astray").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LeftGone", &["Mail"]).await;
    let gone = Provenance { sync_state: SyncState::Tombstoned, tombstoned_at: Some(h.hub.way.clock.now()), ..keys.provenance(&names[0]).unwrap() };
    keys.set_provenance(&names[0], &gone).unwrap();
    keys.queue_writeback(&id, &names[0], "delete", None, 1).unwrap();
    assert_eq!(sync(&h, &id, "push").await["pushed"], 0);
    assert_eq!((upstream_has("LeftGone-Mail"), owed_for(&h, &names[0])), (true, 0));

    let (other, others) = synced_vault(&h, "LeftOther", &["Bank"]).await;
    let name = &others[0];
    for state in [SyncState::Pending, SyncState::Conflict] {
        edit(&h, name, "local-edit").await.unwrap();
        keys.set_provenance(name, &Provenance { sync_state: state, ..keys.provenance(name).unwrap() }).unwrap();
        keys.queue_writeback(&id, name, "delete", None, 1).unwrap();
        assert_eq!(keys.test_conn().execute("UPDATE vault_sync_queue SET source_id = x'ff' WHERE name = ?1 AND source_id = ?2", [name, &other]).unwrap(), 1);
        assert_eq!(sync(&h, &id, "push").await["pushed"], 0, "{state:?}");
        assert!(upstream_has("LeftOther-Bank"), "{state:?}");
        assert_eq!((owed(&h, &id), keys.writebacks_owed(&other).unwrap().unread), (vec![], vec![name.clone()]), "{state:?}");
    }
}

/// #87918: the hub looks for a source due by itself as often as it is told, a
/// minute unless told, and never where it is told not to, as these tests' own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_syncs_by_itself_only_where_told_to() {
    assert_eq!(crate::Config::at("/nowhere").vault_sync_tick_ms, Some(60_000));
    let h = Hub::start("own-tick").await;
    let (id, names) = synced_vault(&h, "OwnTick", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    super::kick();
    later(1_500).await;
    assert_eq!(owed(&h, &id), [(names[0].clone(), 0)], "left to the test");

    let Hub { hub, clock, member, _dir } = h;
    hub.stop().await;
    let mut config = Hub::config(&_dir, None);
    config.vault_sync_tick_ms = Some(50);
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let h = Hub { hub, clock, member, _dir };
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while !owed(&h, &id).is_empty() {
            later(50).await;
        }
    })
    .await
    .expect("sent by the hub itself");
    assert_eq!(upstream_password("OwnTick", "One"), "local-edit");
}

/// SEC-7A #87487 P2 #2: a synced login whose provenance cannot be read may be
/// one deleted upstream: no thread is told of it, and the owner is told that it
/// is synced and not read, never as one of his own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_unread_is_listed_to_the_owner_alone_and_as_what_it_is() {
    let h = Hub::start("unread-listed").await;
    let (id, names) = synced_vault(&h, "UnreadListed", &["Gone", "Live"]).await;
    let keys = &h.hub.way.keys;
    let project = match h.owner("project.create", json!({ "name": "Trips" })).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let thread = match h.owner("thread.create", json!({ "project": project, "title": "Log in" })).await.unwrap().output {
        Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    let agent = Actor::Thread { thread };
    let named = |list: &Value| -> Vec<String> { list["secrets"].as_array().unwrap().iter().map(|entry| entry["name"].as_str().unwrap().to_owned()).filter(|name| names.contains(name)).collect() };
    let entry = |list: Value| list["secrets"].as_array().unwrap().iter().find(|entry| entry["name"] == names[0].as_str()).cloned().expect("listed");
    assert_eq!(named(&h.list_as(&agent, json!({})).await), names, "the premise: live, each is told");

    adapters().onepassword.remove_upstream("UnreadListed-Gone");
    sync(&h, &id, "pull").await;
    assert_eq!(named(&h.list_as(&agent, json!({})).await), names[1..], "the premise: gone upstream");
    provenance_reads(&h, &names[0], false);
    assert_eq!(named(&h.list_as(&agent, json!({})).await), names[1..], "nor where that is not read");
    let seen = entry(h.list(json!({})).await);
    assert_eq!((&seen["provenance_unread"], &seen["read_only"], &seen["source_id"], &seen["provider"]), (&json!(true), &json!(true), &json!(id), &json!("onepassword")), "{seen}");
    assert!(seen.get("sync_state").is_none(), "{seen}");

    // Nor whose it is: its manager is told by its name.
    provenance_reads(&h, &names[0], true);
    keys.test_conn().execute("UPDATE secret_meta SET source_id = x'ff' WHERE name = ?1", [&names[0]]).unwrap();
    assert_eq!(named(&h.list_as(&agent, json!({})).await), names[1..]);
    let seen = entry(h.list(json!({})).await);
    assert_eq!((&seen["provenance_unread"], &seen["provider"], seen.get("source_id")), (&json!(true), &json!("onepassword"), None), "{seen}");
    let live = h.list(json!({})).await["secrets"].as_array().unwrap().iter().find(|entry| entry["name"] == names[1].as_str()).cloned().unwrap();
    assert!(live.get("provenance_unread").is_none() && live["sync_state"] == "synced", "{live}");
}

/// SEC-7A #87487 P2 #4: an item, or a change owed, whose source's id cannot be
/// read keeps nothing of another source, disconnected, from being let go at the
/// start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_item_of_no_source_known_holds_up_no_sweep() {
    let h = Hub::start("unread-sweep").await;
    let keys = &h.hub.way.keys;
    let (gone, _) = synced_vault(&h, "UnreadSweepGone", &["One"]).await;
    let (_, names) = synced_vault(&h, "UnreadSweepLive", &["One", "Two"]).await;
    edit(&h, &names[1], "mine").await.unwrap();
    queue_reads(&h, &names[1], "source_id", None);
    keys.test_conn().execute("UPDATE secret_meta SET source_id = x'ff' WHERE name = ?1", [&names[0]]).unwrap();
    cut_short(&h, &gone, false).await;
    assert!(keys.vault_source_ids().unwrap().contains(&gone), "the premise");
    h.hub.way.vault_orphans_swept().await;
    nothing_left(&h, &gone);
    assert!(names.iter().all(|name| keys.secret_kept(name)) && owed_for(&h, &names[1]) == 1, "each as it was");
}

/// SEC-7A #87487 Minor 5: a login let go of while its delete, its change or its
/// settling waits for a run is not made again, and owes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_let_go_as_a_change_of_it_waits_owes_nothing() {
    let h = Hub::start("gone-waiting").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "GoneWaiting", &["Deleted", "Edited", "Settled"]).await;
    keys.set_provenance(&names[2], &Provenance { sync_state: SyncState::Conflict, ..keys.provenance(&names[2]).unwrap() }).unwrap();
    let held = Running::wait(&id).await.unwrap();
    let deleting = sent(&h, None, "secret.delete", json!({ "name": names[0] }));
    let editing = sent(&h, None, "secret.save", edited(&names[1], "mine"));
    let settling = sent(&h, None, "vault.conflict_resolve", json!({ "name": names[2], "resolution": "push_local" }));
    later(500).await;
    assert!(!deleting.is_finished() && !editing.is_finished() && !settling.is_finished(), "the premise: each waits");
    for name in &names {
        assert!(keys.drop_secret(name).unwrap());
    }
    drop(held);
    let deleted = deleting.await.unwrap().unwrap();
    assert!(matches!(deleted.output, Output::SecretDeleted { gone: false, .. }), "{:?}", deleted.output);
    for refused in [editing.await.unwrap(), settling.await.unwrap()] {
        let refused = refused.expect_err("nothing to change").to_string();
        assert!(refused.contains("is no item of this source any more"), "{refused}");
    }
    assert!(names.iter().all(|name| !keys.secret_kept(name) && owed_for(&h, name) == 0));
}

/// SEC-7A #87487 Minor 6: whose a secret is is changed only once the store
/// says it is kept: one not read is told as that, never as none kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_set_where_nothing_is_read_is_not_told_none_is_kept() {
    let h = Hub::start("unread-owner").await;
    let set_owner = || h.owner("secret.set_owner", json!({ "name": "TOKEN", "owner": "home" }));
    assert!(matches!(set_owner().await.expect_err("none is kept"), Rejected::Invalid { .. }));
    let rename = |from: &str, to: &str| h.hub.way.keys.test_conn().execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}")).unwrap();
    rename("secret", "elsewhere");
    let refused = set_owner().await.expect_err("not read");
    rename("elsewhere", "secret");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("keys.db")), "{refused:?}");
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
    h.owner("secret.save", edited(name, password)).await
}

/// What [`edit`] saves.
fn edited(name: &str, password: &str) -> Value {
    let local = json!({ "username": "alice@example.com", "password": password, "urls": ["https://example.com/login"] }).to_string();
    json!({ "name": name, "kind": "password", "value": local, "replace": true })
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
    // But one refused beside it is: the pull's is told still, and the time it
    // tells is that refusal's.
    for code in ["mass_tombstone_guard", LOCALITY_MISMATCH, STORE_FAILED] {
        let beside = VaultSourceStatus { last_error_source: Some(VaultErrorSource::Pull), ..told(code, 0) };
        assert!(!push_due(&beside, &[(1, 0)], 0, soon) && push_due(&beside, &[(1, 0)], 0, AT + v::retry_backoff_ms(1)), "{code}");
        assert!(!push_due(&told(code, 0), &[(0, 0)], 2, soon), "{code}: by its runs");
        assert!(push_due(&beside, &[(0, 0)], 0, soon), "{code}: none tried yet");
    }
    let away = VaultSourceStatus { last_error_source: Some(VaultErrorSource::Pull), ..told("machine_away", 0) };
    assert!(push_due(&away, &[(3, 0)], 3, soon), "its machines' return waits for nothing");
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

/// A write-back that goes through lifts no halt, which is a pull's, whether or
/// not another in the same run was refused: the next pull does, and tells of
/// the one refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_that_goes_through_lifts_no_halt() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_PUSH_FAILS_ON};
    let h = Hub::start("push-lifts-no-halt").await;
    let (id, names) = synced_vault(&h, "LiftsNoHalt", &["Fine", "Refused"]).await;
    for name in &names {
        edit(&h, name, "local-edit").await.unwrap();
    }
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused", MEMORY_PUSH_FAILS_ON: "Refused" })).await;
    let halted = VaultSourceStatus { halted: true, consecutive_failures: 1, last_error_code: Some("bad_credential".into()), last_error_at: Some(h.hub.way.clock.now()), ..status(&h, &id).await };
    h.hub.way.record.hub("seed-halt", Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.clone(), status: halted, if_locality: None, if_reach: None })).await.unwrap();
    let pushed = sync(&h, &id, "push").await;
    assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64(), pushed["error"].as_str()), (Some(1), Some(1), Some("memory_refused")), "{pushed}");
    let now = status(&h, &id).await;
    assert_eq!((now.halted, now.last_error_code.as_deref(), now.last_error_source), (true, Some("bad_credential"), Some(VaultErrorSource::Pull)), "{now:?}");
    sync(&h, &id, "pull").await;
    let now = status(&h, &id).await;
    assert_eq!((now.halted, now.last_error_code.as_deref(), now.last_error_source), (false, Some("memory_refused"), Some(VaultErrorSource::Push)), "{now:?}");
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
    let short = bounded(200).await;
    h.owner("vault.conflict_resolve", json!({ "name": names[1], "resolution": "push_local" })).await.unwrap();
    drop(short);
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
    use pill_vault_sync::memory::MEMORY_FILE;
    const WAIT: std::time::Duration = std::time::Duration::from_secs(60);
    let _bound = BOUND.read().await;
    let onepassword = &adapters().onepassword;
    let h = Hub::start("found-under-a-run").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "FoundUnderRun", &["Edited", "Saved", "Deleted"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_FILE: "read_only" })).await;
    // Its manager is held as the run asks it, until each waits for the run.
    let manager = onepassword.hold(&id);
    let running = sent(&h, None, "vault.source_sync", json!({ "id": id, "mode": "push" }));
    tokio::time::timeout(WAIT, manager.asked()).await.expect("the premise: its manager is asked");
    let saved = sent(&h, None, "secret.save", edited(&names[1], "too late"));
    let deleted = sent(&h, None, "secret.delete", json!({ "name": names[2] }));
    let updated = sent(&h, None, "vault.source_update", json!({ "id": id, "direction": "two_way" }));
    later(250).await;
    assert!(!saved.is_finished() && !deleted.is_finished() && !updated.is_finished(), "the premise: they wait for the run");
    assert!(status(&h, &id).await.supports_writeback, "the premise: not found yet");
    manager.answer();
    running.await.unwrap().unwrap();
    onepassword.let_go(&id);
    updated.await.unwrap().unwrap();
    for refused in [saved.await.unwrap(), deleted.await.unwrap()] {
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
    let manager = onepassword.hold(&id);
    let running = sent(&h, None, "vault.source_sync", json!({ "id": id, "mode": "push" }));
    tokio::time::timeout(WAIT, manager.asked()).await.expect("the premise: its manager is asked");
    let saved = sent(&h, None, "secret.save", edited(&names[1], "too late"));
    later(250).await;
    assert!(!saved.is_finished(), "the premise: it waits for the run");
    let updated = sent(&h, None, "vault.source_update", json!({ "id": id, "direction": "pull_only" }));
    let set_so = async {
        while h.hub.way.vault_source(&id).await.unwrap().direction != SyncDirection::PullOnly {
            later(20).await;
        }
    };
    tokio::time::timeout(WAIT, set_so).await.expect("the record has the change before the run ends");
    manager.answer();
    running.await.unwrap().unwrap();
    onepassword.let_go(&id);
    updated.await.unwrap().unwrap();
    assert!(format!("{:?}", saved.await.unwrap().expect_err("pull only by then")).contains("pull only"));
    assert!(owed(&h, &id).is_empty());
}

/// A write-back refused hides nothing of a login that a pull could not read:
/// that is the pull's to tell, and is told until the login is read. The source
/// says why a write-back was given up on as of its next pull, and that beside
/// it. The login counts among the source's items while it is known to be its.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_write_back_hides_no_login_unread() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("unread-beside").await;
    let keys = &h.hub.way.keys;
    // Refused for that login alone, and an error that ends the run.
    for (refused, code) in [("invalid:memory_refused", "memory_refused"), ("provider_locked", "provider_locked")] {
        let vault = format!("UnreadBeside {code}");
        let (id, names) = synced_vault(&h, &vault, &["Refused", "Unread"]).await;
        let told = || async { let now = status(&h, &id).await; (now.last_error_code, now.unread, now.item_count) };
        assert_eq!(told().await, (None, false, 2), "{code}: the premise");
        set(&h, &id, json!({ MEMORY_PUSH_FAILS: refused })).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        provenance_reads(&h, &names[1], false);
        for mode in ["both", "push"] {
            sync(&h, &id, mode).await;
            assert_eq!(told().await, (Some(STORE_FAILED.to_owned()), true, 2), "{code}, {mode}");
            assert_eq!(last_refusal(&h, &id, &names[0]).as_deref(), Some(code), "{mode}: the premise");
        }

        // Nor whose it is: it may be this source's, and is not counted as it.
        provenance_reads(&h, &names[1], true);
        let source_is = |was: rusqlite::types::Value| assert_eq!(keys.test_conn().execute("UPDATE secret_meta SET source_id = ?2 WHERE name = ?1", rusqlite::params![names[1], was]).unwrap(), 1);
        source_is(rusqlite::types::Value::Blob(vec![0xff]));
        sync(&h, &id, "both").await;
        let given_up = refused.starts_with("invalid:");
        assert_eq!(told().await, (Some(if given_up { code } else { STORE_FAILED }.to_owned()), true, 1), "{code}");

        // Read again, the write-back's alone is left.
        source_is(rusqlite::types::Value::Text(id.clone()));
        sync(&h, &id, "both").await;
        assert_eq!(told().await, (Some(code.to_owned()), false, 2), "{code}");
        set(&h, &id, json!({})).await;
        sync(&h, &id, "both").await;
        assert_eq!(told().await, (None, false, 2), "{code}");
    }
}

/// Makes `name`'s value unreadable in `keys.db`, all else of it still read;
/// what is given back makes it read again.
fn value_unread(h: &Hub, name: &str) -> impl FnOnce() + use<> {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    let was: Vec<u8> = db.query_row("SELECT value FROM secret WHERE name = ?1", [name], |row| row.get(0)).unwrap();
    let name = name.to_owned();
    let put = move |value: Vec<u8>| assert_eq!(db.execute("UPDATE secret SET value = ?2 WHERE name = ?1", rusqlite::params![name, value]).unwrap(), 1);
    put(vec![0xff; 40]);
    move || put(was)
}

/// What the source says is wrong with it: its one code, and whether something
/// of it is not read.
async fn faults(h: &Hub, id: &str) -> (Option<String>, bool) {
    let now = status(h, id).await;
    (now.last_error_code, now.unread)
}

/// Why a change was given up on is told as long as it is not sent, though a
/// login beside it cannot be read: by a pull, by a run that sends another, and
/// by one that cannot read what it is to send.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_given_up_on_says_why_beside_a_login_unread() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_PUSH_FAILS_ON};
    let h = Hub::start("given-up-beside").await;
    let (id, names) = synced_vault(&h, "GivenUpBeside", &["Refused", "Unread", "Third"]).await;
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused", MEMORY_PUSH_FAILS_ON: "Refused" })).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    provenance_reads(&h, &names[1], false);
    let both = (Some("memory_refused".to_owned()), true);
    sync(&h, &id, "both").await;
    assert_eq!((faults(&h, &id).await, status(&h, &id).await.failed_writebacks), ((Some(STORE_FAILED.to_owned()), true), 1), "the pull's own, until the next");

    sync(&h, &id, "pull").await;
    assert_eq!(faults(&h, &id).await, both, "a pull");
    // Unasked, as the schedule runs it: the one given up on is not tried again.
    let unasked = async || {
        let source = h.hub.way.vault_source(&id).await.unwrap();
        h.hub.way.run_source(&source, v::SyncRunMode::Push, Asked::Schedule, None).await
    };
    edit(&h, &names[2], "sent").await.unwrap();
    assert_eq!(unasked().await.pushed, 1);
    assert_eq!(faults(&h, &id).await, both, "another sent");
    edit(&h, &names[2], "not read").await.unwrap();
    let read_again = value_unread(&h, &names[2]);
    assert_eq!(unasked().await.pushed, 0);
    assert_eq!(last_refusal(&h, &id, &names[2]).as_deref(), Some(STORE_FAILED), "the premise");
    assert_eq!(faults(&h, &id).await, both, "another not read to be sent");
    // Given up on as well, and the newer of the two.
    h.hub.way.keys.writeback_gave_up(&id, &names[2], STORE_FAILED, WRITEBACK_TRIES_MOST).unwrap();
    sync(&h, &id, "pull").await;
    assert_eq!(faults(&h, &id).await, both, "nor by one given up on unread");
    read_again();

    provenance_reads(&h, &names[1], true);
    sync(&h, &id, "both").await;
    assert_eq!(faults(&h, &id).await, (Some("memory_refused".into()), false), "read again");
    set(&h, &id, json!({})).await;
    sync(&h, &id, "both").await;
    assert_eq!(faults(&h, &id).await, (None, false));
}

/// What `name`'s write-back was last refused with.
fn last_refusal(h: &Hub, id: &str, name: &str) -> Option<String> {
    h.hub.way.keys.writeback_of(id, name).and_then(|queued| queued.last_error)
}

/// A login changed here whose value, or whose kind, cannot be read is told
/// beside another's refusal, whichever the run meets first, and by whatever
/// writes the status after it: until it is read, and is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_write_back_hides_no_login_whose_value_is_unread() {
    use pill_vault_sync::memory::{MEMORY_PUSH_FAILS, MEMORY_PUSH_FAILS_ON};
    let h = Hub::start("value-unread-beside").await;
    for (n, (what, unread_first)) in [("value", true), ("value", false), ("kind", true), ("kind", false)].into_iter().enumerate() {
        let case = format!("{what}, unread first: {unread_first}");
        let vault = format!("ValueUnread{n}");
        let (id, names) = synced_vault(&h, &vault, &["Refused", "Unread", "Third", "Fourth"]).await;
        set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused", MEMORY_PUSH_FAILS_ON: "Refused" })).await;
        let order = if unread_first { [1, 0] } else { [0, 1] };
        for which in order {
            edit(&h, &names[which], "local-edit").await.unwrap();
            h.clock.advance(1);
        }
        let read_again: Box<dyn FnOnce()> = if what == "value" { Box::new(value_unread(&h, &names[1])) } else { Box::new(noted_unread(&h, &names[1])) };
        let both = (Some("memory_refused".to_owned()), true);
        for mode in ["both", "push", "pull"] {
            sync(&h, &id, mode).await;
            assert_eq!(faults(&h, &id).await, both, "{case}: {mode}");
        }
        edit(&h, &names[2], "local-edit").await.unwrap();
        assert_eq!(faults(&h, &id).await, both, "{case}: a third changed");
        h.owner("secret.delete", json!({ "name": names[3] })).await.unwrap();
        assert_eq!(faults(&h, &id).await, both, "{case}: a fourth deleted");

        read_again();
        sync(&h, &id, "both").await;
        assert_eq!(faults(&h, &id).await, (Some("memory_refused".into()), false), "{case}: read again");
        assert_eq!(upstream_password(&vault, "Unread"), "local-edit", "{case}");
    }
}

/// A login the Vault password locks is not one unread: only a try made with
/// the vault's key tells it does not open, and that is told until the next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_locked_is_not_told_as_unread() {
    use crate::keys::vault_lock::LockRow;
    let h = Hub::start("locked-not-unread").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LockedNotUnread", &["Locked"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    let (lock, key, _) = LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    assert!(is_vault_locked_err(&keys.secret_for_upkeep(&names[0], None).unwrap_err()), "the premise");
    let push = async |key: Option<&VaultSecretKey>| {
        let source = h.hub.way.vault_source(&id).await.unwrap();
        h.hub.way.run_source(&source, v::SyncRunMode::Push, Asked::Owner { allow_mass: false }, key).await
    };
    push(None).await;
    assert_eq!(faults(&h, &id).await, (None, false), "locked");

    let read_again = value_unread(&h, &names[0]);
    push(Some(&key)).await;
    assert_eq!(faults(&h, &id).await, (Some(STORE_FAILED.into()), true), "it does not open");
    let source = h.hub.way.vault_source(&id).await.unwrap();
    h.hub.way.note_status(&source, |_| {}).await;
    assert!(faults(&h, &id).await.1, "told still, with no key to try it by");
    read_again();
    assert_eq!(push(Some(&key)).await.pushed, 1);
    assert_eq!(faults(&h, &id).await, (None, false));
}

/// A change owed that cannot be read is told by the schedule beside another's
/// refusal as well; and one's refusal that goes as the owner settles it leaves
/// what is not read told by its code, as a client from before reads it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_unread_is_told_as_a_refusal_stands_or_goes() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("unread-refusal").await;
    let (id, names) = synced_vault(&h, "UnreadRefusal", &["Gone", "Owed"]).await;
    // Gone upstream, and refused when made again.
    edit(&h, &names[0], "local-edit").await.unwrap();
    adapters().onepassword.remove_upstream("UnreadRefusal-Gone");
    sync(&h, &id, "pull").await;
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.unwrap();
    edit(&h, &names[1], "local-edit").await.unwrap();
    assert_eq!(faults(&h, &id).await, (Some("memory_refused".into()), false), "the premise");

    queue_reads(&h, &names[1], "op", None);
    h.hub.way.vault_sync_tick().await;
    assert_eq!(faults(&h, &id).await, (Some("memory_refused".into()), true), "by the schedule");
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
    assert_eq!(faults(&h, &id).await, (Some(STORE_FAILED.into()), true), "never none");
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
    h.hub.way.record.hub(format!("seed-{n}"), Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.to_owned(), status: seeded, if_locality: None, if_reach: None })).await.unwrap();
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
    let _bound = BOUND.read().await;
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
    let partial = PulledItems { salt: SALT, items: &[], complete: false, writeback: true, vaults_listed: Some(&listed), vaults_open: None, vaults_gone: None };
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

/// Deleted here and in conflict over it, a login of a vault the token opens no
/// more is not told as gone there: its vault is lost, as for any other, until
/// the owner says it is gone. One whose delete is only owed halts nothing.
#[test]
fn a_login_deleted_in_conflict_is_not_gone_with_a_lost_vault() {
    let src = proton_source();
    let work = [in_vault("Work", "vWork:w", "Mail", "one")];
    let all: Vec<ExternalItem> = work.iter().cloned().chain([in_vault("Home", "vHome:b", "Bank", "one"), in_vault("Club", "vClub:c", "Club", "one")]).collect();
    let deleted = |dir: &str| {
        let keys = keys_at(dir);
        reconcile_listed(&keys, &src, &all, &["vWork", "vHome", "vClub"], false, 1_000);
        for (name, state) in [("pp/bank", SyncState::Conflict), ("pp/club", SyncState::Pending)] {
            keys.set_provenance(name, &Provenance { sync_state: state, tombstoned_at: Some(1_500), ..keys.provenance(name).unwrap() }).unwrap();
            keys.queue_writeback("vs_test", name, "delete", None, 1_500).unwrap();
        }
        keys
    };
    let keys = deleted("lost-deleted");
    let before = rows_of(&keys, "vHome");
    assert!(before[0].1.external_hash.is_some(), "the premise");
    let home = v::LostVault { id: "vHome".into(), name: "Home".into(), items: 1, ..Default::default() };
    for at in [2_000, 3_000 + v::VAULT_TOMBSTONE_GRACE_MS] {
        let done = reconcile_listed(&keys, &src, &work, &["vWork"], false, at);
        assert_eq!((done.lost_vaults, done.missing_vault, done.tombstoned, done.conflicts), (vec![home.clone()], true, 0, 0), "at {at}");
        assert_eq!(rows_of(&keys, "vHome"), before, "at {at}");
    }
    // Told so by a pull refused for its vault too, and kept while it is named.
    let scoped = VaultSource { scope: VaultSourceScope { vaults: vec!["Home".into()], ..Default::default() }, ..src.clone() };
    let open = [vs::OpenVault { ids: ["vWork".to_owned()].into(), name: "Work".into() }];
    assert_eq!(super::lost_from_scope(&keys, &scoped, &["Home".to_owned()], &open), [v::LostVault { in_scope: true, ..home }]);
    let home_gone = BTreeSet::from(["vHome".to_owned()]);
    super::vaults_let_go(&keys, &scoped, &home_gone, &open, 4_000).unwrap();
    assert_eq!(rows_of(&keys, "vHome"), before);
    // Named no more, it is gone there as the owner says, and told once.
    let unscoped = VaultSource { scope: VaultSourceScope { vaults: vec!["Work".into()], ..Default::default() }, ..src.clone() };
    let apart = deleted("lost-deleted-unscoped");
    for conflicts in [1, 0] {
        let done = super::vaults_let_go(&apart, &unscoped, &home_gone, &open, 4_000).unwrap();
        assert_eq!((done.conflicts, done.tombstoned), (conflicts, 0), "{done:?}");
        let prov = apart.provenance("pp/bank").unwrap();
        assert!(gone_in_conflict(&prov) && prov.tombstoned());
        assert_eq!(apart.writeback_of("vs_test", "pp/bank").map(|queued| queued.op).as_deref(), Some("delete"), "the owner's to settle still");
    }

    // The owner says so: gone there, and no later pull is halted by it.
    for (allow_mass, at) in [(true, 5_000), (false, 6_000)] {
        assert!(!reconcile_listed(&keys, &src, &work, &["vWork"], allow_mass, at).missing_vault, "at {at}");
        let prov = keys.provenance("pp/bank").unwrap();
        assert!(gone_in_conflict(&prov) && prov.tombstoned(), "at {at}");
    }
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

/// A vault the owner says is gone is let go whole, however much of the source
/// it is; the other lost ones and the mass guard stand as they did.
#[test]
fn a_vault_said_to_be_gone_lets_go_of_its_own_alone() {
    let src = proton_source();
    let many = |vault: &str, n: usize| -> Vec<ExternalItem> { (0..n).map(|i| in_vault(vault, &format!("v{vault}:{i}"), &format!("{vault} {i}"), "pw")).collect() };
    let told = |vault: &str, items: u32| v::LostVault { id: format!("v{vault}"), name: vault.into(), items, ..Default::default() };
    let (work, home, club) = (many("Work", 25), many("Home", 40), many("Club", 3));
    let all: Vec<ExternalItem> = work.iter().chain(&home).chain(&club).cloned().collect();
    let (listed, everywhere) = (BTreeSet::from(["vWork".to_owned()]), ["vWork", "vHome", "vClub"]);
    let run = |keys: &Keys, src: &VaultSource, items: &[ExternalItem], gone: &[&str], now: Millis| {
        let gone: BTreeSet<String> = gone.iter().map(|id| (*id).to_owned()).collect();
        super::reconcile(keys, src, &PulledItems { salt: SALT, items, complete: true, writeback: true, vaults_listed: Some(&listed), vaults_open: None, vaults_gone: Some(&gone) }, false, None, now).unwrap()
    };
    for (case, left, guarded, others) in [("the rest whole", 25, false, 0), ("the rest nearly all missing too", 1, true, 0), ("a few missing too", 23, false, 2)] {
        let keys = keys_at(&format!("said-gone-{left}"));
        reconcile_listed(&keys, &src, &all, &everywhere, false, 1_000);
        let done = run(&keys, &src, &work[..left], &[], 2_000);
        assert_eq!((done.lost_vaults, done.missing_vault, done.tombstoned), (vec![told("Club", 3), told("Home", 40)], true, others), "{case}");
        // One of the two: the other is lost still.
        let done = run(&keys, &src, &work[..left], &["vHome", "vNever"], 3_000);
        assert_eq!((done.lost_vaults, done.guarded, done.tombstoned), (vec![told("Club", 3)], guarded, 40), "{case}");
        assert!(rows_of(&keys, "vHome").iter().all(|(_, prov, _, _)| prov.tombstoned()) && !rows_of(&keys, "vClub").iter().any(|(_, prov, _, _)| prov.tombstoned()), "{case}");
        let done = run(&keys, &src, &work[..left], &["vClub"], 4_000);
        assert_eq!((done.lost_vaults, done.missing_vault, done.guarded, done.tombstoned), (vec![], false, guarded, 3), "{case}");
        assert_eq!(rows_of(&keys, "vWork").iter().filter(|(_, prov, _, _)| !prov.tombstoned()).count(), 25 - others as usize, "{case}: none of it was said to be gone");
    }
    // One the pull did list is not gone, whatever is said of it.
    let keys = keys_at("said-gone-listed");
    reconcile_listed(&keys, &src, &all, &everywhere, false, 1_000);
    let done = run(&keys, &src, &work[..1], &["vWork"], 2_000);
    assert_eq!((done.guarded, done.tombstoned), (true, 0), "{done:?}");
    // Taken out of the scope and said to be gone: the guard asks no second time.
    let scoped = VaultSource { scope: VaultSourceScope { vaults: vec!["Work".into()], ..Default::default() }, ..src.clone() };
    let bigger: Vec<ExternalItem> = work[..2].iter().chain(&home).cloned().collect();
    for (gone, guarded, tombstoned) in [(&[][..], true, 0), (&["vHome"][..], false, 40)] {
        let keys = keys_at(&format!("said-gone-scoped-{tombstoned}"));
        reconcile_listed(&keys, &src, &bigger, &everywhere, false, 1_000);
        let done = run(&keys, &scoped, &work[..2], gone, 2_000);
        assert_eq!((done.missing_vault, done.guarded, done.tombstoned), (false, guarded, tombstoned), "{done:?}");
    }
    // Left out of the scope, and open all the same: said to be gone, it is
    // held as any other mass removal.
    let keys = keys_at("said-gone-open");
    reconcile_listed(&keys, &src, &bigger, &everywhere, false, 1_000);
    let (open, gone) = (BTreeSet::from(["vWork".to_owned(), "vHome".to_owned()]), BTreeSet::from(["vHome".to_owned()]));
    let pulled = PulledItems { salt: SALT, items: &work[..2], complete: true, writeback: true, vaults_listed: Some(&listed), vaults_open: Some(&open), vaults_gone: Some(&gone) };
    let done = super::reconcile(&keys, &scoped, &pulled, false, None, 2_000).unwrap();
    assert_eq!((done.guarded, done.tombstoned), (true, 0), "{done:?}");
}

/// A vault the credential opens is not lost for being left out of the scope,
/// though the name kept of it does not say so (none kept, or one another
/// vault has by now): its logins go as any left out do, held by the mass
/// guard, and are kept for the grace.
#[test]
fn a_vault_open_and_left_out_is_never_lost() {
    let scoped = VaultSource { scope: VaultSourceScope { vaults: vec!["Work".into()], ..Default::default() }, ..proton_source() };
    let work: Vec<ExternalItem> = (0..4).map(|i| in_vault("Work", &format!("vWork:{i}"), &format!("Work {i}"), "pw")).collect();
    let (listed, open) = (BTreeSet::from(["vWork".to_owned()]), BTreeSet::from(["vWork".to_owned(), "vOld".to_owned()]));
    for (case, name) in [("unnamed", None), ("renamed", Some("Work"))] {
        for (many, guarded, tombstoned) in [(2, false, 2), (40, true, 0)] {
            let keys = keys_at(&format!("open-left-out-{case}-{many}"));
            let old = (0..many).map(|i| login(&format!("vOld:{i}"), &format!("Old {i}"), "pw").with(|item| item.vault = name.map(str::to_owned)));
            let all: Vec<ExternalItem> = work.iter().cloned().chain(old).collect();
            reconcile_listed(&keys, &proton_source(), &all, &["vWork", "vOld"], false, 1_000);
            let pull = |vaults_open, now| super::reconcile(&keys, &scoped, &PulledItems { salt: SALT, items: &work, complete: true, writeback: true, vaults_listed: Some(&listed), vaults_open, vaults_gone: None }, false, None, now).unwrap();
            // The premise: by the vaults read alone, it would be lost.
            let done = pull(None, 2_000);
            assert_eq!((done.missing_vault, done.lost_vaults.len(), done.tombstoned), (true, 1, 0), "{case} {many}: {done:?}");
            let done = pull(Some(&open), 3_000);
            assert_eq!((done.missing_vault, done.lost_vaults, done.guarded, done.tombstoned), (false, vec![], guarded, tombstoned), "{case} {many}");
            let kept = rows_of(&keys, "vOld");
            assert_eq!(kept.len(), many, "{case} {many}: each is kept for the grace");
            assert!(kept.iter().all(|(_, prov, _, _)| prov.tombstoned_at == (!guarded).then_some(3_000)), "{case} {many}");
        }
    }
}

/// Logins whose ids name no vault are of no one vault: each is told by its
/// vault's name, and no id, an empty one least of all, lets them go.
#[test]
fn logins_of_no_vaults_id_are_never_let_go_as_one_vault() {
    let src = proton_source();
    let keys = keys_at("bare-many");
    let all = [in_vault("Work", "w1", "Mail", "one"), in_vault("work", "w2", "Wiki", "one"), in_vault("Home", "h1", "Bank", "one"), in_vault("Odd", ":o1", "Odd", "one")];
    reconcile(&keys, &src, SALT, &all, true, false, 1_000).unwrap();
    let (none, gone) = (BTreeSet::new(), BTreeSet::from([String::new()]));
    for open in [None, Some(&none)] {
        let pulled = PulledItems { salt: SALT, items: &[], complete: true, writeback: true, vaults_listed: Some(&none), vaults_open: open, vaults_gone: Some(&gone) };
        let done = super::reconcile(&keys, &src, &pulled, false, None, 2_000).unwrap();
        let told: Vec<(&str, String, u32)> = done.lost_vaults.iter().map(|vault| (vault.id.as_str(), vault.name.to_lowercase(), vault.items)).collect();
        assert_eq!(told, [("", "home".into(), 1), ("", "odd".into(), 1), ("", "work".into(), 2)], "{done:?}");
        assert_eq!(done.tombstoned, 0);
    }
    let done = super::vaults_let_go(&keys, &src, &gone, &[], 3_000).unwrap();
    assert_eq!((done.tombstoned, done.conflicts), (0, 0));
}

/// A pull that is not whole opens no lost vault: one told of before is lost
/// still, unless it is open again, and one said to be gone goes all the same.
#[test]
fn a_pull_not_whole_leaves_a_lost_vault_lost_and_lets_go_of_one_said_to_be_gone() {
    let told = |vault: &str| v::LostVault { id: format!("v{vault}"), name: vault.into(), items: 1, ..Default::default() };
    let status = VaultSourceStatus { last_error_code: Some(SHARE_NOT_FOUND.into()), lost_vaults: vec![told("Home"), told("Club")], ..Default::default() };
    let all = [in_vault("Work", "vWork:w", "Mail", "one"), in_vault("Home", "vHome:h", "Bank", "one"), in_vault("Club", "vClub:c", "Club", "one")];
    let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<BTreeSet<String>>();
    for (n, (told_before, open, gone, lost, tombstoned)) in [
        (true, ids(&["vWork"]), ids(&[]), vec![told("Club"), told("Home")], 0),
        (true, ids(&["vWork", "vClub"]), ids(&[]), vec![told("Home")], 0),
        (true, ids(&["vWork"]), ids(&["vHome"]), vec![told("Club")], 1),
        (true, ids(&["vWork"]), ids(&["vHome", "vClub"]), vec![], 2),
        (true, ids(&["vWork", "vHome", "vClub"]), ids(&["vHome"]), vec![], 0),
        // None told of before: this pull says nothing of any.
        (false, ids(&["vWork"]), ids(&[]), vec![], 0),
    ]
    .into_iter()
    .enumerate()
    {
        let src = VaultSource { status: if told_before { status.clone() } else { VaultSourceStatus::default() }, ..proton_source() };
        let keys = keys_at(&format!("partial-{n}"));
        reconcile_listed(&keys, &proton_source(), &all, &["vWork", "vHome", "vClub"], false, 1_000);
        let pulled = PulledItems { salt: SALT, items: &[], complete: false, writeback: true, vaults_listed: Some(&BTreeSet::new()), vaults_open: Some(&open), vaults_gone: Some(&gone) };
        let done = super::reconcile(&keys, &src, &pulled, false, None, 2_000).unwrap();
        assert_eq!((done.missing_vault, done.lost_vaults.clone(), done.tombstoned), (!lost.is_empty(), lost, tombstoned), "{n}: {done:?}");
        assert!(!keys.provenance("pp/mail").unwrap().tombstoned(), "{n}: what was not read is not gone");
    }
}

/// Said to be gone while the pull is refused for another vault: its logins go
/// by the same rules as ever, and no other's.
#[test]
fn a_vault_said_to_be_gone_goes_though_the_pull_is_refused() {
    let scoped = |names: &[&str]| VaultSource { scope: VaultSourceScope { vaults: names.iter().map(|name| (*name).to_owned()).collect(), ..Default::default() }, ..proton_source() };
    let home: Vec<ExternalItem> = ["Bank", "Edited", "Both", "Shop"].iter().map(|label| in_vault("Home", &format!("vHome:{label}"), label, "one")).collect();
    let all: Vec<ExternalItem> = [in_vault("Work", "vWork:w", "Mail", "one"), in_vault("Club", "vClub:c", "Club", "one")].into_iter().chain(home).collect();
    let open = [vs::OpenVault { ids: ["vWork".to_owned()].into(), name: "Work".into() }];
    let gone = BTreeSet::from(["vHome".to_owned(), "vWork".to_owned(), "vClub".to_owned()]);
    let start = |name: &str| {
        let keys = keys_at(name);
        reconcile_listed(&keys, &proton_source(), &all, &["vWork", "vHome", "vClub"], false, 1_000);
        changed_here(&keys, "vHome:Edited", "Edited (mine)", SyncState::Pending);
        changed_here(&keys, "vHome:Both", "Both (mine)", SyncState::Conflict);
        keys
    };
    let keys = start("refused-gone");
    // Work is open and Club is named still: neither goes, whatever is said.
    let done = super::vaults_let_go(&keys, &scoped(&["work", "Club"]), &gone, &open, 2_000).unwrap();
    assert_eq!((done.tombstoned, done.conflicts), (2, 2), "{done:?}");
    for name in ["pp/bank", "pp/shop"] {
        assert_eq!(keys.provenance(name).unwrap().tombstoned_at, Some(2_000), "{name}");
    }
    for name in ["pp/edited", "pp/both"] {
        assert!(gone_in_conflict(&keys.provenance(name).unwrap()) && keys.writeback_of("vs_test", name).is_some(), "{name}: the owner's edit is his to settle");
    }
    for name in ["pp/mail", "pp/club"] {
        assert!(!keys.provenance(name).unwrap().tombstoned(), "{name}");
    }
    // Said again, there is nothing more to it.
    let done = super::vaults_let_go(&keys, &scoped(&["work", "Club"]), &gone, &open, 3_000).unwrap();
    assert_eq!((done.tombstoned, done.conflicts), (0, 0));
    // Named by the scope still, it stays.
    let keys = start("refused-named");
    let done = super::vaults_let_go(&keys, &scoped(&["Work", " HOME ", "Club"]), &gone, &open, 2_000).unwrap();
    assert_eq!((done.tombstoned, done.conflicts), (0, 0));
}

/// On a hub: two lost vaults its scope names are settled one after the other,
/// each at once; one only renamed is told as that and never let go; and what
/// was lost is said until a sync finds otherwise, whatever is edited meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lost_vaults_a_scope_names_are_settled_one_by_one() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-lost-scoped").await;
    let keys = &h.hub.way.keys;
    let mut items = vec![in_vault("OneA", "vOneA:1", "Mail", "one"), in_vault("OneC", "vOneC:1", "Club", "one"), in_vault("OneD", "vOneD:1", "Wiki", "one")];
    // Most of the source, and enough for the mass guard.
    items.extend((0..24).map(|i| in_vault("OneB", &format!("vOneB:{i}"), &format!("Home {i}"), "one")));
    let id = proton_of_every_vault(&h, "mirror", &["vOneA", "vOneB", "vOneC", "vOneD"], items).await;
    let open = |vaults: &[(&str, &str)]| -> Vec<vs::OpenVault> { vaults.iter().map(|(id, name)| vs::OpenVault { ids: [(*id).to_owned()].into(), name: (*name).to_owned() }).collect() };
    let refuses = |named: &[&str], open: Vec<vs::OpenVault>| proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::VaultsLost { named: named.iter().map(|name| (*name).to_owned()).collect(), open });
    let scope = async |vaults: Value| h.owner("vault.source_update", json!({ "id": id, "scope": { "vaults": vaults } })).await.unwrap();
    let gone = async |vaults: Value| serde_json::to_value(h.owner("vault.source_sync", json!({ "id": id, "gone_vaults": vaults })).await.unwrap().output).unwrap();
    let live = |vault: &str| keys.synced_items(&id).iter().filter(|(_, prov)| !prov.tombstoned() && prov.external_id.starts_with(&format!("{vault}:"))).count();
    let told = |vault: &str, items: u32| v::LostVault { id: format!("v{vault}"), name: vault.into(), items, in_scope: true, renamed_to: None };

    // OneB and OneC are lost; OneD is another name by now.
    let there = open(&[("vOneA", "OneA"), ("vOneD", "Notes")]);
    scope(json!(["OneA", "OneB", "OneC", "OneD"])).await;
    refuses(&["OneB", "OneC", "OneD"], there.clone());
    assert_eq!(sync(&h, &id, "both").await["error"], "share_not_found");
    let renamed = v::LostVault { renamed_to: Some("Notes".into()), ..told("OneD", 1) };
    assert_eq!(status(&h, &id).await.lost_vaults, [told("OneB", 24), told("OneC", 1), renamed.clone()]);

    // Its name taken out, OneB is lost until a sync says otherwise, as is all
    // the rest; the edit alone lifts the halt.
    scope(json!(["OneA", "OneC", "OneD"])).await;
    let edited = status(&h, &id).await;
    assert_eq!((edited.halted, edited.last_error_code.as_deref(), edited.lost_vaults.len()), (false, Some("share_not_found"), 3));
    // Another write of its status, as a login deleted here makes, is no sync.
    h.hub.way.note_status(&h.hub.way.vault_source(&id).await.unwrap(), |_| {}).await;
    assert_eq!(status(&h, &id).await.lost_vaults.len(), 3);

    // A sync not told it is gone (the line dropped before that one): told of
    // still, as one no name of the scope's holds.
    refuses(&["OneC", "OneD"], there.clone());
    sync(&h, &id, "both").await;
    assert_eq!(status(&h, &id).await.lost_vaults, [told("OneC", 1), renamed.clone(), v::LostVault { in_scope: false, ..told("OneB", 24) }]);

    // Told so, all of it goes now, though the pull is refused for the others:
    // never the one renamed, which is open.
    let ran = gone(json!(["vOneB", "vOneD", " "])).await;
    assert_eq!((ran["error"].as_str(), ran["tombstoned"].as_u64()), (Some("share_not_found"), Some(24)), "{ran}");
    assert_eq!((live("vOneB"), live("vOneC"), live("vOneD")), (0, 1, 1));
    let left = status(&h, &id).await;
    assert_eq!((left.halted, left.lost_vaults, left.item_count), (true, vec![told("OneC", 1), renamed.clone()], 3));

    // The other, and the new name in the old one's place: well again, and no
    // guard asks of the first a second time.
    scope(json!(["OneA", "OneD"])).await;
    refuses(&["OneD"], there);
    let ran = gone(json!(["vOneC"])).await;
    assert_eq!((ran["error"].as_str(), ran["tombstoned"].as_u64()), (Some("share_not_found"), Some(1)), "{ran}");
    assert_eq!(status(&h, &id).await.lost_vaults, [renamed]);
    scope(json!(["OneA", "Notes"])).await;
    proton.vault.lock().unwrap().fail_with = None;
    proton_lists(Some(&["vOneA", "vOneD"]));
    let salt = open_source(keys, &id).unwrap().salt;
    proton.put_upstream(&salt, in_vault("Notes", "vOneD:1", "Wiki", "one"));
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64()), (true, Some(0)), "{ran}");
    let well = status(&h, &id).await;
    assert_eq!((well.halted, well.last_error_code, well.lost_vaults, well.item_count), (false, None, vec![], 2));
}

/// What the owner let go of is deleted once its grace is over, with its policy,
/// though its source is halted for another vault, paused, or synced only when
/// asked: with no pull of it, and nothing else of it touched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_past_its_grace_goes_though_its_source_is_not_pulled() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let pulls = || proton.vault.lock().unwrap().pulls;
    for how in ["halted", "paused", "manual"] {
        let h = Hub::start(&format!("past-grace-{how}")).await;
        let keys = &h.hub.way.keys;
        let vault = |one: &str| format!("Grace{how}{one}");
        let vid = |one: &str| format!("v{}", vault(one));
        let at = |one: &str, id: &str, label: &str| in_vault(&vault(one), &format!("{}:{id}", vid(one)), label, "one");
        let (a, b, c) = (vid("A"), vid("B"), vid("C"));
        let id = proton_of_every_vault(&h, "mirror", &[&a, &b, &c], vec![at("A", "1", "Mail"), at("A", "2", "Wiki"), at("B", "1", "Bank"), at("C", "1", "Club")]).await;
        for name in ["pp/bank", "pp/club"] {
            granted(&h, name).await;
        }
        // One vault is let go of; the other halts it, but where that is not
        // what is looked at.
        let lists: &[&str] = if how == "halted" { &[&a] } else { &[&a, &c] };
        proton_lists(Some(lists));
        let ran = serde_json::to_value(h.owner("vault.source_sync", json!({ "id": id, "gone_vaults": [b] })).await.unwrap().output).unwrap();
        assert_eq!(ran["tombstoned"].as_u64(), Some(1), "{how}: {ran}");
        match how {
            "paused" => drop(h.owner("vault.source_update", json!({ "id": id, "paused": true })).await.unwrap()),
            "manual" => drop(h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "manual" } })).await.unwrap()),
            _ => {}
        }
        // Deleted here, and owed as long: a pull alone tells it is gone there.
        keys.set_provenance("pp/wiki", &Provenance { sync_state: SyncState::Failed, tombstoned_at: Some(h.hub.way.clock.now()), ..keys.provenance("pp/wiki").unwrap() }).unwrap();
        let (was, before) = (status(&h, &id).await, pulls());
        assert_eq!(was.halted, how == "halted", "{how}: the premise");

        h.clock.advance(v::VAULT_TOMBSTONE_GRACE_MS - 1);
        h.hub.way.vault_sync_tick().await;
        assert!(keys.provenance("pp/bank").unwrap().tombstoned() && has_policy(&h, "pp/bank").await, "{how}: kept for its grace");
        h.clock.advance(1);
        // Never beside a run of its source.
        let held = Running::take(&id).expect("none under way");
        h.hub.way.vault_sync_tick().await;
        assert!(keys.secret_kept("pp/bank"), "{how}: left to the next");
        drop(held);
        h.hub.way.vault_sync_tick().await;
        assert!(!keys.secret_kept("pp/bank") && !has_policy(&h, "pp/bank").await, "{how}: gone, and its policy");
        for name in ["pp/mail", "pp/wiki", "pp/club"] {
            assert!(keys.secret_kept(name), "{how}: {name}");
        }
        assert!(has_policy(&h, "pp/club").await, "{how}");
        assert_eq!((status(&h, &id).await, pulls()), (was, before), "{how}: neither pulled nor said to be mended");
    }
}

/// With no pull of its source, nothing past its grace goes while an item of a
/// manager that gives new ids is not read: a pull may know it for one of its
/// own. Read again, it goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_past_its_grace_waits_for_an_item_not_read() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let h = Hub::start("past-grace-unread").await;
    let keys = &h.hub.way.keys;
    let id = proton_of_every_vault(&h, "mirror", &["vGraceUnreadA", "vGraceUnreadB"], vec![in_vault("GraceUnreadA", "vGraceUnreadA:1", "Mail", "one"), in_vault("GraceUnreadB", "vGraceUnreadB:1", "Bank", "one")]).await;
    h.owner("vault.source_update", json!({ "id": id, "paused": true })).await.unwrap();
    keys.set_provenance("pp/bank", &Provenance { sync_state: SyncState::Tombstoned, tombstoned_at: Some(h.hub.way.clock.now()), ..keys.provenance("pp/bank").unwrap() }).unwrap();
    h.clock.advance(v::VAULT_TOMBSTONE_GRACE_MS);
    provenance_reads(&h, "pp/mail", false);
    h.hub.way.vault_sync_tick().await;
    assert!(keys.secret_kept("pp/bank"));
    provenance_reads(&h, "pp/mail", true);
    h.hub.way.vault_sync_tick().await;
    assert!(!keys.secret_kept("pp/bank") && keys.secret_kept("pp/mail"));
}

/// A write-back refused while a vault is still told as lost is backed off from
/// as any is, though what is told stays the lost vault: never tried again at
/// each tick until it is given up on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_refused_beside_a_lost_vault_is_backed_off() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-lost-backoff").await;
    let items = vec![in_vault("BackA", "vBackA:1", "Mail", "one"), in_vault("BackB", "vBackB:1", "Bank", "one")];
    let id = proton_of_every_vault(&h, "mirror", &["vBackA", "vBackB"], items).await;
    h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "manual" }, "scope": { "vaults": ["BackB"] } })).await.unwrap();
    let fails = |err: Option<vs::SyncError>| proton.vault.lock().unwrap().fail_with = err;
    let there = vs::OpenVault { ids: ["vBackA".to_owned()].into(), name: "BackA".into() };
    fails(Some(vs::SyncError::VaultsLost { named: vec!["BackB".into()], open: vec![there] }));
    assert_eq!(sync(&h, &id, "both").await["error"], "share_not_found");
    let lost = status(&h, &id).await.lost_vaults;
    assert_eq!(lost.iter().map(|vault| vault.name.as_str()).collect::<Vec<_>>(), ["BackB"]);

    // Another name added: no longer halted, lost still, and a change to send
    // long after, which its manager answers nothing to.
    h.owner("vault.source_update", json!({ "id": id, "scope": { "vaults": ["BackB", "BackA"] } })).await.unwrap();
    h.clock.advance(3600 * 1000);
    let name = h.hub.way.keys.synced_name_of(&id, "vBackA:1").unwrap();
    save(&h, &name, "Mail (mine)", json!({ "username": "alice@example.com", "password": "one", "urls": ["https://mail.com/login"] })).await.unwrap();
    fails(Some(vs::SyncError::TimedOut));
    let tries = async |minutes: i64| {
        h.clock.advance(minutes * 60_000);
        h.hub.way.vault_sync_tick().await;
        let now = status(&h, &id).await;
        assert_eq!((now.halted, now.last_error_code.as_deref(), &now.lost_vaults), (false, Some("share_not_found"), &lost), "{now:?}");
        owed(&h, &id).into_iter().map(|(_, tries)| tries).collect::<Vec<_>>()
    };
    assert_eq!(tries(1).await, [1], "due at once");
    for minute in 1..5 {
        assert_eq!(tries(1).await, [1], "minute {minute}: backed off from");
    }
    assert_eq!(tries(1).await, [2], "after 5 minutes");
    assert_eq!(tries(14).await, [2]);
    assert_eq!(tries(1).await, [3], "after 15 more");
    fails(None);
}

/// What the owner says of a vault that is gone waits for a sync under way,
/// and is judged on the source as it is by then; and lets go of nothing from
/// a screen the Vault password is not unlocked on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vault_said_to_be_gone_waits_its_turn_and_for_the_vault_password() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let h = Hub::start("proton-gone-turn").await;
    let keys = &h.hub.way.keys;
    let id = proton_of_every_vault(&h, "mirror", &["vTurnA", "vTurnB", "vTurnC"], vec![in_vault("TurnA", "vTurnA:1", "Mail", "one"), in_vault("TurnB", "vTurnB:1", "Bank", "one"), in_vault("TurnC", "vTurnC:1", "Club", "one")]).await;
    proton_lists(Some(&["vTurnA"]));
    sync(&h, &id, "both").await;
    let said = |args: Value| {
        let mut all = json!({ "id": id });
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        h.owner("vault.source_sync", all)
    };

    let held = Running::take(&id).expect("none under way");
    assert_eq!(sync(&h, &id, "both").await["error"], "already_running", "the premise");
    let (ran, ()) = tokio::join!(said(json!({ "gone_vaults": ["vTurnB"] })), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!keys.provenance("pp/bank").unwrap().tombstoned(), "not beside it");
        drop(held);
    });
    let ran = serde_json::to_value(ran.unwrap().output).unwrap();
    assert_eq!((ran["error"].as_str(), ran["tombstoned"].as_u64()), (Some("share_not_found"), Some(1)), "{ran}");
    assert!(keys.provenance("pp/bank").unwrap().tombstoned());

    // Behind the Vault password: a plain sync runs, one that lets logins go
    // needs the unlock.
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    for args in [json!({ "gone_vaults": ["vTurnC"] }), json!({ "allow_mass": true })] {
        assert_eq!(said(args.clone()).await.expect_err("locked"), Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED), "{args}");
        assert!(!keys.provenance("pp/club").unwrap().tombstoned(), "{args}");
    }
    assert_eq!(sync(&h, &id, "pull").await["error"], "share_not_found", "asked for, it runs");
    let unlocked = serde_json::to_value(h.owner("vault.settings_unlock", json!({ "password": "a vault password" })).await.unwrap().output).unwrap();
    let ran = said(json!({ "gone_vaults": ["vTurnC"], "settings_token": unlocked["settings_token"] })).await.unwrap();
    let ran = serde_json::to_value(ran.output).unwrap();
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64()), (true, Some(1)), "{ran}");
}

/// On a hub: which vaults a source lost is told while that is what halts it,
/// and one said to be gone goes with the source well again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_tells_which_vaults_it_lost_until_they_are_settled() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-lost-told").await;
    let keys = &h.hub.way.keys;
    let at = |vault: &str, id: &str, label: &str| in_vault(vault, &format!("v{vault}:{id}"), label, "one");
    let id = proton_of_every_vault(&h, "mirror", &["vToldA", "vToldB", "vToldC"], vec![at("ToldA", "1", "Mail"), at("ToldB", "1", "Bank"), at("ToldB", "2", "Shop"), at("ToldC", "1", "Club")]).await;
    let told = |vault: &str, items: u32, in_scope: bool| v::LostVault { id: format!("v{vault}"), name: vault.into(), items, in_scope, renamed_to: None };
    let gone = async |vaults: Value| serde_json::to_value(h.owner("vault.source_sync", json!({ "id": id, "gone_vaults": vaults })).await.unwrap().output).unwrap();
    assert_eq!(status(&h, &id).await.lost_vaults, []);

    proton_lists(Some(&["vToldA"]));
    assert_eq!(sync(&h, &id, "both").await["error"], "share_not_found");
    assert_eq!(status(&h, &id).await.lost_vaults, [told("ToldB", 2, false), told("ToldC", 1, false)]);
    // Another error that halts it is what is told then, and no vault.
    proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::BadCredential);
    sync(&h, &id, "pull").await;
    proton.vault.lock().unwrap().fail_with = None;
    assert_eq!(status(&h, &id).await.lost_vaults, []);
    sync(&h, &id, "both").await;

    // One settled, then the other.
    let ran = gone(json!(["vToldB"])).await;
    assert_eq!((ran["error"].as_str(), ran["tombstoned"].as_u64()), (Some("share_not_found"), Some(2)), "{ran}");
    let left = status(&h, &id).await;
    assert_eq!((left.halted, left.lost_vaults), (true, vec![told("ToldC", 1, false)]));
    let ran = gone(json!(["vToldC"])).await;
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64()), (true, Some(1)), "{ran}");
    let well = status(&h, &id).await;
    assert_eq!((well.halted, well.last_error_code, well.lost_vaults, well.item_count), (false, None, vec![], 1));
    let most: Vec<String> = (0..=v::LOST_VAULTS_MOST).map(|i| format!("v{i}")).collect();
    assert!(h.owner("vault.source_sync", json!({ "id": id, "gone_vaults": most })).await.is_err(), "no more than a status tells");

    // One its scope names refuses the pull: told by that name, with what is
    // kept of it, and one nothing is kept of too.
    proton_lists(Some(&["vToldA", "vToldB"]));
    assert_eq!(sync(&h, &id, "both").await["error"], Value::Null);
    let scope = async |vaults: Value| h.owner("vault.source_update", json!({ "id": id, "scope": { "vaults": vaults } })).await.unwrap();
    scope(json!(["ToldA", "toldb", "Empty"])).await;
    proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::VaultsLost { named: vec!["toldb".into(), "Empty".into()], open: vec![] });
    assert_eq!(sync(&h, &id, "both").await["error"], "share_not_found");
    let lost = status(&h, &id).await;
    let named = v::LostVault { name: "toldb".into(), ..told("ToldB", 2, true) };
    assert_eq!((lost.halted, lost.lost_vaults, lost.item_count), (true, vec![named, v::LostVault { name: "Empty".into(), in_scope: true, ..Default::default() }], 3));
    // Both names taken out, and the one said to be gone.
    scope(json!(["ToldA"])).await;
    proton.vault.lock().unwrap().fail_with = None;
    proton_lists(Some(&["vToldA"]));
    let ran = gone(json!(["vToldB"])).await;
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64()), (true, Some(2)), "{ran}");
    let well = status(&h, &id).await;
    assert_eq!((well.halted, well.lost_vaults), (false, vec![]));
    assert!(!keys.provenance("pp/mail").unwrap().tombstoned());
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
    assert_eq!((ran["error"].as_str(), halted(&status(&h, &id).await)), (Some("share_not_found"), lost.clone()), "{ran}");
    // One that would halt it by itself stands in for it no more than another:
    // whoever asked is told, and what is owed notes it. Nor is the lost vault
    // found by one that goes through.
    save(&h, "pp/wiki", "Wiki (again)", as_was("wiki")).await.unwrap();
    proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::BadCredential);
    let ran = sync(&h, &id, "push").await;
    proton.vault.lock().unwrap().fail_with = None;
    assert_eq!((ran["error"].as_str(), last_refusal(&h, &id, "pp/wiki").as_deref()), (Some("bad_credential"), Some("bad_credential")), "{ran}");
    let now = status(&h, &id).await;
    assert_eq!((halted(&now), now.last_error_source), (lost.clone(), Some(VaultErrorSource::Pull)));
    let before = pulls();
    let ran = sync(&h, &id, "push").await;
    assert_eq!((ran["pushed"].as_u64(), ran["error"].is_null(), pulls()), (Some(1), true, before), "{ran}");
    let now = status(&h, &id).await;
    assert_eq!((halted(&now), now.last_error_source), (lost, Some(VaultErrorSource::Pull)));

    // Gone for good, as the owner says: let go, and the source well.
    proton_lists(Some(&both[..1]));
    let ran = serde_json::to_value(h.owner("vault.source_sync", json!({ "id": id, "mode": "both", "allow_mass": true })).await.unwrap().output).unwrap();
    assert_eq!((ran["error"].is_null(), ran["tombstoned"].as_u64()), (true, Some(2)), "{ran}");
    assert!(kept("pp/bank").tombstoned() && kept("pp/shop").tombstoned() && !kept("pp/mail").tombstoned());
    assert_eq!(halted(&status(&h, &id).await), (false, None));
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["error"].is_null(), halted(&status(&h, &id).await)), (true, (false, None)), "{ran}");
}

/// What the source's last pull met is over once a pull goes through, never for
/// a write-back that does: a Manual source is changed, and what it owes is
/// sent with no pull made. One refused on the way is backed off from, and does
/// not stand in for the pull's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pulls_error_outlives_an_edit_and_the_write_back_after_it() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let h = Hub::start("pull-unproven").await;
    let both = ["vProvenA", "vProvenB"];
    let items = vec![in_vault("ProvenA", "vProvenA:1", "Wiki", "one"), in_vault("ProvenB", "vProvenB:1", "Bank", "one")];
    let id = proton_of_every_vault(&h, "mirror", &both, items).await;
    h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "manual" } })).await.unwrap();
    let ran = || {
        let vault = proton.vault.lock().unwrap();
        (vault.pulls, vault.pushes)
    };
    let mut n = 0;
    // A vault it lists no more, its sign-in refused, and its app locked.
    for (code, met) in [("share_not_found", None), ("bad_credential", Some(vs::SyncError::BadCredential)), ("provider_locked", Some(vs::SyncError::Locked))] {
        for refused_first in [false, true] {
            let case = format!("{code}, refused first: {refused_first}");
            n += 1;
            proton_lists(Some(if met.is_none() { &both[..1] } else { &both[..] }));
            proton.vault.lock().unwrap().fail_with = met.clone();
            sync(&h, &id, "pull").await;
            proton.vault.lock().unwrap().fail_with = None;
            let failed = status(&h, &id).await;
            assert_eq!((failed.last_error_code.as_deref(), failed.halted), (Some(code), v::error_halts(code)), "{case}: the premise");
            save(&h, "pp/wiki", &format!("Wiki {n}"), json!({ "username": "alice@example.com", "password": "one", "urls": ["https://wiki.com/login"] })).await.unwrap();
            // Long past any backoff of the pull's.
            h.clock.advance(2 * 24 * 3600 * 1000);

            let change = if code == "bad_credential" { json!({ "id": id, "credential": format!("pst_new{n}23456789") }) } else { json!({ "id": id, "scope": { "deny_domains": [format!("n{n}.example")] } }) };
            h.owner("vault.source_update", change).await.unwrap();
            let changed = status(&h, &id).await;
            assert_eq!((changed.halted, changed.consecutive_failures, changed.last_error_code.as_deref()), (false, 0, Some(code)), "{case}");

            let before = ran();
            if refused_first {
                proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::Provider("rate_limited".into()));
                h.hub.way.vault_sync_tick().await;
                proton.vault.lock().unwrap().fail_with = None;
                assert_eq!(owed(&h, &id), [("pp/wiki".to_owned(), 1)], "{case}: the premise");
                let now = status(&h, &id).await;
                assert_eq!((now.last_error_code.as_deref(), now.last_error_at), (Some(code), Some(h.hub.way.clock.now())), "{case}: backed off from now");
                h.hub.way.vault_sync_tick().await;
                assert_eq!((ran(), owed(&h, &id)), (before, vec![("pp/wiki".to_owned(), 1)]), "{case}: not at once again");
                h.clock.advance(5 * 60 * 1000);
            }
            h.hub.way.vault_sync_tick().await;
            assert_eq!(ran(), (before.0, before.1 + 1), "{case}: written back, and nothing pulled");
            let now = status(&h, &id).await;
            assert_eq!((now.pending_writebacks, now.halted, now.last_error_code.as_deref()), (0, false, Some(code)), "{case}: no pull says it is over");

            proton_lists(Some(&both));
            assert!(sync(&h, &id, "pull").await["error"].is_null(), "{case}");
            let now = status(&h, &id).await;
            assert_eq!((now.halted, now.last_error_code), (false, None), "{case}: a pull does");
        }
    }
}

/// Whatever a pull met, and whatever a write-back after it is refused with and
/// however often, the source tells the pull's until a pull goes through: with
/// its halt lifted by an edit, or halted still as the owner sends what it owes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pulls_error_is_ended_by_a_pull_alone() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let proton = adapters().proton.clone();
    let h = Hub::start("pull-owned").await;
    let keys = &h.hub.way.keys;
    let both = ["vOwnedA", "vOwnedB"];
    let filler: Vec<ExternalItem> = (0..2 * MASS_TOMBSTONE_FLOOR).map(|i| in_vault("OwnedA", &format!("vOwnedA:f{i}"), &format!("Filler {i}"), "one")).collect();
    let mut items = vec![in_vault("OwnedA", "vOwnedA:1", "Wiki", "one"), in_vault("OwnedB", "vOwnedB:1", "Bank", "one")];
    items.extend(filler.clone());
    let id = proton_of_every_vault(&h, "mirror", &both, items).await;
    h.owner("vault.source_update", json!({ "id": id, "schedule": { "every": "manual" } })).await.unwrap();
    let salt = open_source(keys, &id).unwrap().salt;
    let fails = |err: Option<vs::SyncError>| proton.vault.lock().unwrap().fail_with = err;
    let mut n = 0;
    for code in ["provider_locked", "bad_credential", "share_not_found", "mass_tombstone_guard", "store_failed"] {
        for refused in [vs::SyncError::NeedsPermission, vs::SyncError::BadCredential, vs::SyncError::Provider("rate_limited".into())] {
            for edited in [true, false] {
                let with = refused.status_code();
                let case = format!("{code}, then {with}, edited: {edited}");
                n += 1;
                save(&h, "pp/wiki", &format!("Wiki {n}"), json!({ "username": "alice@example.com", "password": "one", "urls": ["https://wiki.com/login"] })).await.unwrap();
                match code {
                    "provider_locked" => fails(Some(vs::SyncError::Locked)),
                    "bad_credential" => fails(Some(vs::SyncError::BadCredential)),
                    "share_not_found" => proton_lists(Some(&both[..1])),
                    "mass_tombstone_guard" => filler.iter().for_each(|item| proton.remove_upstream(&item.external_id)),
                    _ => keys.test_conn().execute_batch("CREATE TRIGGER kept BEFORE UPDATE ON secret_meta BEGIN SELECT RAISE(ABORT, 'kept'); END").unwrap(),
                }
                let ran = sync(&h, &id, "pull").await;
                fails(None);
                keys.test_conn().execute_batch("DROP TRIGGER IF EXISTS kept").unwrap();
                assert_eq!(ran["error"].as_str(), Some(code), "{case}: the premise");
                if edited {
                    h.owner("vault.source_update", json!({ "id": id, "scope": { "deny_domains": [format!("n{n}.example")] } })).await.unwrap();
                }
                let was = status(&h, &id).await;
                assert_eq!((was.last_error_code.as_deref(), was.last_error_source, was.halted), (Some(code), Some(VaultErrorSource::Pull), !edited && v::error_halts(code)), "{case}: the premise");
                assert_eq!(was.lost_vaults.len(), usize::from(code == "share_not_found"), "{case}: the premise");
                let as_was = |now: &VaultSourceStatus| (now.last_error_code.clone(), now.last_error_source, now.halted, now.lost_vaults.clone());
                let pulls = proton.vault.lock().unwrap().pulls;

                // Twice: by the second, a write-back was refused so before.
                for _ in 0..2 {
                    h.clock.advance(1_000);
                    fails(Some(refused.clone()));
                    let ran = sync(&h, &id, "push").await;
                    fails(None);
                    assert_eq!((ran["error"].as_str(), last_refusal(&h, &id, "pp/wiki")), (Some(with.as_str()), Some(with.clone())), "{case}: whoever asked is told: {ran}");
                    let now = status(&h, &id).await;
                    assert_eq!((as_was(&now), now.last_error_at), (as_was(&was), Some(h.hub.way.clock.now())), "{case}: and it is backed off from");
                }
                let ran = sync(&h, &id, "push").await;
                assert_eq!((ran["pushed"].as_u64(), ran["error"].is_null()), (Some(1), true), "{case}: {ran}");
                let now = status(&h, &id).await;
                assert_eq!((as_was(&now), now.pending_writebacks), (as_was(&was), 0), "{case}: none went through since");
                assert_eq!(proton.vault.lock().unwrap().pulls, pulls, "{case}: the premise");

                proton_lists(Some(&both));
                if code == "mass_tombstone_guard" {
                    filler.iter().for_each(|item| proton.put_upstream(&salt, item.clone()));
                }
                assert!(sync(&h, &id, "pull").await["error"].is_null(), "{case}");
                assert_eq!(as_was(&status(&h, &id).await), (None, None, false, vec![]), "{case}: a pull ends it");
            }
        }
    }
}

/// A write-back refused beside a pull's error the schedule sends by is tried
/// again as its backoff ends, not at each tick.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_refused_beside_the_mass_guard_is_backed_off() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("guard-backoff").await;
    let (id, names) = synced_vault(&h, "GuardBackoff", &["One"]).await;
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "rate_limited" })).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    let now = h.hub.way.clock.now();
    seed(&h, &id, |status| {
        status.last_error_code = Some("mass_tombstone_guard".into());
        status.last_error_source = Some(VaultErrorSource::Pull);
        status.last_error_at = Some(now);
    })
    .await;
    assert_eq!(sent_in_a_day(&h, &id).await[..5], [0, 5, 20, 80, 320]);
    assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some("mass_tombstone_guard"));
}

/// A write-back's error goes as the owner's own version settles the conflict
/// its next try met, though nothing owed tells of it any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writebacks_error_goes_as_its_conflict_is_pushed() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("push-mine").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "PushMine", &["One"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "timed_out" })).await;
    sync(&h, &id, "push").await;
    let timed_out = (Some("timed_out".to_owned()), Some(VaultErrorSource::Push));
    let told = async || { let now = status(&h, &id).await; (now.last_error_code, now.last_error_source) };
    assert_eq!(told().await, timed_out, "the premise");

    let salt = open_source(keys, &id).unwrap().salt;
    adapters().onepassword.put_upstream(&salt, login("PushMine-One", "One", "upstream-two").with(|i| i.vault = Some("PushMine".into())));
    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["conflicts"], 1);
    assert_eq!((told().await, failed_runs_of(&id)), (timed_out, 0), "the premise: nothing was sent, and the run forgot it");

    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.unwrap();
    assert_eq!((upstream_password("PushMine", "One").as_str(), owed(&h, &id)), ("local-edit", vec![]), "the premise");
    let now = status(&h, &id).await;
    assert_eq!((now.last_error_code, now.last_error_source, now.last_error_at), (None, None, None));
}

/// A pull and a write-back refused with the same code: the source tells it as
/// the pull's until one goes through, then as the write-back's, with which it
/// goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_code_is_a_pulls_then_a_write_backs() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("same-code").await;
    let (id, names) = synced_vault(&h, "SameCode", &["One"]).await;
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "bad_credential" })).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    let at = h.hub.way.clock.now();
    seed(&h, &id, |status| {
        (status.halted, status.consecutive_failures) = (true, 1);
        (status.last_error_code, status.last_error_source, status.last_error_at) = (Some("bad_credential".into()), Some(VaultErrorSource::Pull), Some(at));
    })
    .await;
    let told = async || { let now = status(&h, &id).await; (now.halted, now.last_error_code, now.last_error_source) };
    for _ in 0..WRITEBACK_TRIES_MOST {
        sync(&h, &id, "push").await;
        assert_eq!(told().await, (true, Some("bad_credential".into()), Some(VaultErrorSource::Pull)));
    }
    assert_eq!(status(&h, &id).await.failed_writebacks, 1, "the premise: given up on");
    sync(&h, &id, "pull").await;
    assert_eq!(told().await, (false, Some("bad_credential".into()), Some(VaultErrorSource::Push)), "the pull went through, the change did not");
    set(&h, &id, json!({})).await;
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    assert_eq!(told().await, (false, None, None));
}

/// An error a hub from before told, which noted not whose: a write-back's goes
/// with it, and any other stays for the next pull, though a write-back is
/// refused with the same code since.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_error_from_before_is_a_pulls_unless_known_to_be_a_write_backs() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("whose-before").await;
    let keys = &h.hub.way.keys;
    for (code, refused_before, ends) in [("timed_out", true, true), ("timed_out", false, false), ("bad_credential", false, false), ("mass_tombstone_guard", true, false), (STORE_FAILED, false, false)] {
        let case = format!("{code}, refused before: {refused_before}");
        let (id, names) = synced_vault(&h, &format!("Before {case}"), &["One"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        if refused_before {
            keys.writeback_failed(&id, &names[0], code).unwrap();
        }
        seed(&h, &id, |status| (status.last_error_code, status.last_error_source, status.last_error_at) = (Some(code.into()), None, Some(1))).await;
        if !refused_before && code != STORE_FAILED {
            set(&h, &id, json!({ MEMORY_PUSH_FAILS: code })).await;
            for _ in 0..2 {
                sync(&h, &id, "push").await;
                assert_eq!(last_refusal(&h, &id, &names[0]).as_deref(), Some(code), "{case}: the premise");
            }
            set(&h, &id, json!({})).await;
        }
        assert_eq!(sync(&h, &id, "push").await["pushed"], 1, "{case}");
        let now = status(&h, &id).await;
        let left = if ends { (None, None) } else { (Some(code), Some(VaultErrorSource::Pull)) };
        assert_eq!((now.last_error_code.as_deref(), now.last_error_source), left, "{case}");
        sync(&h, &id, "pull").await;
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code, now.last_error_source), (None, None), "{case}: a pull ends it");
    }
}

/// What cannot be read is a pull's to end where it is an item, which the pull
/// left as it was, and a write-back's where only what is owed is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_unread_is_a_pulls_where_it_is_an_item() {
    let h = Hub::start("unread-whose").await;
    for item in [true, false] {
        let (id, names) = synced_vault(&h, &format!("UnreadWhose {item}"), &["Unread", "Other"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        let unread = |reads: bool| if item { provenance_reads(&h, &names[0], reads) } else { queue_reads(&h, &names[0], "op", reads.then_some("upsert")) };
        let told = async || { let now = status(&h, &id).await; (now.last_error_code, now.last_error_source) };
        let of = if item { VaultErrorSource::Pull } else { VaultErrorSource::Push };
        unread(false);
        sync(&h, &id, "pull").await;
        assert_eq!(told().await, (Some(STORE_FAILED.into()), Some(of)), "{item}");
        edit(&h, &names[1], "local-edit").await.unwrap();
        assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
        assert_eq!(told().await, (Some(STORE_FAILED.into()), Some(of)), "{item}: another went through");
        unread(true);
        assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
        assert_eq!(told().await, if item { (Some(STORE_FAILED.into()), Some(of)) } else { (None, None) }, "{item}: read again, and sent");
        sync(&h, &id, "pull").await;
        assert_eq!(told().await, (None, None), "{item}");
    }
}

/// A write-back's error told beside an item a pull could not read leaves that
/// to be told as the pull's: as it is let go, and as it goes through in a run
/// that cannot read another to send it. Read again, the item is the next
/// pull's to say so of, not a write-back's that goes through before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_unread_is_a_pulls_to_end_once_a_write_backs_error_goes() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("unread-after").await;
    // Let go; or gone through as another change is not read, or the very item's.
    for case in ["let go", "another", "itself"] {
        let (let_go, itself) = (case == "let go", case == "itself");
        let (id, names) = synced_vault(&h, &format!("UnreadAfter {case}"), &["Refused", "Unread", "Third"]).await;
        let told = async || { let now = status(&h, &id).await; (now.last_error_code, now.last_error_source) };
        let pulls = (Some(STORE_FAILED.to_owned()), Some(VaultErrorSource::Pull));
        set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        sync(&h, &id, "push").await;
        if itself {
            edit(&h, &names[1], "local-edit").await.unwrap();
        }
        provenance_reads(&h, &names[1], false);
        sync(&h, &id, "pull").await;
        assert_eq!(told().await, (Some("memory_refused".into()), Some(VaultErrorSource::Push)), "{case}: the premise");

        if let_go {
            writes_back_no_more(&h, &id).await;
            sync(&h, &id, "push").await;
            assert_eq!((told().await, owed(&h, &id)), (pulls.clone(), vec![]), "let go");
            provenance_reads(&h, &names[1], true);
            h.owner("vault.source_update", json!({ "id": id, "settings": {}, "direction": "two_way" })).await.unwrap();
            edit(&h, &names[2], "local-edit").await.unwrap();
        } else {
            set(&h, &id, json!({})).await;
            let owes = if itself { &names[1] } else { &names[2] };
            let read_again = if itself {
                None
            } else {
                edit(&h, owes, "local-edit").await.unwrap();
                Some(value_unread(&h, owes))
            };
            assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
            assert_eq!((last_refusal(&h, &id, &names[0]), last_refusal(&h, &id, owes).as_deref()), (None, Some(STORE_FAILED)), "the premise");
            assert_eq!(told().await, pulls, "{case}: went through, one not read");
            if let Some(read_again) = read_again {
                read_again();
            }
            provenance_reads(&h, &names[1], true);
        }
        let ran = sync(&h, &id, "push").await;
        assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str(), owed(&h, &id)), (Some(1), None, vec![]), "{case}: {ran}");
        assert_eq!(told().await, pulls, "{case}: no pull has read it yet");
        sync(&h, &id, "pull").await;
        assert_eq!(told().await, (None, None), "{case}: a pull ends it");
    }
}

/// Upstream's side kept of a login gone there, which no run follows: a
/// write-back's error goes with the one it was of, or with the last owed; a
/// pull's stays, though that one was refused with the same code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_settled_with_no_run_ends_a_write_backs_error_alone() {
    let h = Hub::start("settled-whose").await;
    let keys = &h.hub.way.keys;
    let (pull, push) = (VaultErrorSource::Pull, VaultErrorSource::Push);
    let cases = [(pull, true, false, false), (pull, false, false, false), (push, true, true, true), (push, false, false, true), (push, false, true, false)];
    for (n, (of, refused_so, another_owed, ends)) in cases.into_iter().enumerate() {
        let case = format!("{of:?}, refused so: {refused_so}, another owed: {another_owed}");
        let (id, names) = synced_vault(&h, &format!("SettledWhose{n}"), &["Gone", "Another"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        adapters().onepassword.remove_upstream(&format!("SettledWhose{n}-Gone"));
        sync(&h, &id, "pull").await;
        let prov = keys.provenance(&names[0]).unwrap();
        assert_eq!((prov.sync_state, prov.external_hash), (SyncState::Conflict, None), "{case}: the premise");
        if refused_so {
            keys.writeback_failed(&id, &names[0], "bad_credential").unwrap();
        }
        assert_eq!(last_refusal(&h, &id, &names[0]).is_some(), refused_so, "{case}: the premise");
        if another_owed {
            edit(&h, &names[1], "local-edit").await.unwrap();
        }
        seed(&h, &id, |status| (status.last_error_code, status.last_error_source, status.last_error_at) = (Some("bad_credential".into()), Some(of), Some(1))).await;

        h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
        assert_eq!((keys.provenance(&names[0]).unwrap().sync_state, owed(&h, &id).len()), (SyncState::Tombstoned, usize::from(another_owed)), "{case}: the premise");
        let now = status(&h, &id).await;
        let left = if ends { (None, None) } else { (Some("bad_credential"), Some(of)) };
        assert_eq!((now.last_error_code.as_deref(), now.last_error_source), left, "{case}");
    }
}

/// What a source owes made the owner's to settle, as it is fetched live and
/// pull only from now on: a write-back's error goes with it, a pull's stays,
/// though that one was refused with the same code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_fetched_live_ends_a_write_backs_error_alone() {
    let h = Hub::start("live-whose").await;
    let keys = &h.hub.way.keys;
    let (pull, push) = (Some(VaultErrorSource::Pull), Some(VaultErrorSource::Push));
    // None noted, as a hub from before left it: known by its refusal alone.
    for (n, (of, refused_so, ends)) in [(pull, true, false), (push, true, true), (push, false, true), (None, true, true), (None, false, false)].into_iter().enumerate() {
        let case = format!("{of:?}, refused so: {refused_so}");
        let (id, names) = synced_vault(&h, &format!("LiveWhose{n}"), &["Edited"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        if refused_so {
            keys.writeback_failed(&id, &names[0], "bad_credential").unwrap();
        }
        seed(&h, &id, |status| (status.last_error_code, status.last_error_source, status.last_error_at) = (Some("bad_credential".into()), of, Some(1))).await;

        h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata", "direction": "pull_only" })).await.unwrap();
        assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Conflict, "{case}: the premise");
        let now = status(&h, &id).await;
        let left = if ends { (None, None) } else { (Some("bad_credential"), of) };
        assert_eq!((now.last_error_code.as_deref(), now.last_error_source), left, "{case}");
        sync(&h, &id, "pull").await;
        let now = status(&h, &id).await;
        assert_eq!((now.last_error_code, now.last_error_source), (None, None), "{case}: a pull ends either");
    }
}

/// An item its last pull could not read, told in that error's place, is the
/// next pull's to end there too: no write-back that goes through before it
/// does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_unread_as_its_source_is_fetched_live_is_a_pulls_to_end() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("live-unread-whose").await;
    let (id, names) = synced_vault(&h, "LiveUnreadWhose", &["Refused", "Unread", "Deleted"]).await;
    let told = async || { let now = status(&h, &id).await; (now.last_error_code, now.last_error_source) };
    let pulls = (Some(STORE_FAILED.to_owned()), Some(VaultErrorSource::Pull));
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "invalid:memory_refused" })).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    sync(&h, &id, "push").await;
    provenance_reads(&h, &names[1], false);
    sync(&h, &id, "pull").await;
    assert_eq!(told().await, (Some("memory_refused".into()), Some(VaultErrorSource::Push)), "the premise");

    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata", "direction": "pull_only" })).await.unwrap();
    assert_eq!(h.hub.way.keys.provenance(&names[0]).unwrap().sync_state, SyncState::Conflict, "the premise");
    assert_eq!(told().await, pulls, "told in its place");

    provenance_reads(&h, &names[1], true);
    h.owner("vault.source_update", json!({ "id": id, "settings": {}, "direction": "two_way" })).await.unwrap();
    h.owner("secret.delete", json!({ "name": names[2] })).await.unwrap();
    let ran = sync(&h, &id, "push").await;
    assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(1), None), "{ran}");
    assert_eq!(told().await, pulls, "no pull has read it yet");
    sync(&h, &id, "pull").await;
    assert_eq!(told().await, (None, None), "a pull ends it");
}

/// Upstream's side kept of a login fetched live is followed by a pull, which
/// tells anew: nothing where it goes through, whoever's error was told, and
/// else its own, never one left as a write-back's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_settled_of_a_login_fetched_live_is_told_by_the_pull_after() {
    let h = Hub::start("live-settled-whose").await;
    let keys = &h.hub.way.keys;
    for (n, (of, pulled)) in [(VaultErrorSource::Pull, true), (VaultErrorSource::Push, true), (VaultErrorSource::Pull, false), (VaultErrorSource::Push, false)].into_iter().enumerate() {
        let case = format!("{of:?}, pulled: {pulled}");
        let vault = format!("LiveSettled{n}");
        let (id, names) = synced_vault(&h, &vault, &["Changed"]).await;
        let salt = open_source(keys, &id).unwrap().salt.clone();
        edit(&h, &names[0], "local-edit").await.unwrap();
        keys.writeback_failed(&id, &names[0], "bad_credential").unwrap();
        adapters().onepassword.put_upstream(&salt, in_vault(&vault, &format!("{vault}-Changed"), "Changed", "theirs"));
        sync(&h, &id, "pull").await;
        h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
        assert_eq!(stands_live(&h, &id, &names), [(SyncState::Conflict, false)], "{case}: the premise");
        seed(&h, &id, |status| (status.last_error_code, status.last_error_source, status.last_error_at) = (Some("bad_credential".into()), Some(of), Some(1))).await;
        if !pulled {
            // With no key of its source's, its pull fails.
            keys.drop_secret(&v::source_secret_name(&id)).unwrap();
        }

        h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
        assert_eq!((stands_live(&h, &id, &names), owed(&h, &id)), (vec![(SyncState::Synced, true)], vec![]), "{case}");
        let now = status(&h, &id).await;
        let left = if pulled { (None, None) } else { (Some("source_key_missing"), Some(VaultErrorSource::Pull)) };
        assert_eq!((now.last_error_code.as_deref(), now.last_error_source), left, "{case}");
    }
}

/// Nor is it over as what the source owes is let go: made pull only by the
/// change that lifts its halt, or by one that lifts none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pulls_error_outlives_the_write_backs_let_go() {
    use pill_vault_sync::memory::MEMORY_MODE;
    let h = Hub::start("let-go-unproven").await;
    let keys = &h.hub.way.keys;
    // As a pull notes each: a lost vault is no failure of its run.
    for (code, failures) in [("share_not_found", 0), ("bad_credential", 1), ("provider_locked", 1), ("mass_tombstone_guard", 0), (STORE_FAILED, 1)] {
        let halts = v::error_halts(code);
        let pulled = |status: &mut VaultSourceStatus| {
            status.halted = halts;
            status.consecutive_failures = failures;
            status.last_error_code = Some(code.into());
            status.last_error_source = Some(VaultErrorSource::Pull);
            status.last_error_at = Some(1);
        };
        let (id, names) = synced_vault(&h, &format!("LetGoMended {code}"), &["One"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        // Refused with the same since.
        keys.writeback_failed(&id, &names[0], code).unwrap();
        seed(&h, &id, pulled).await;
        h.owner("vault.source_update", json!({ "id": id, "settings": { MEMORY_MODE: "read_only" }, "direction": "pull_only" })).await.unwrap();
        let now = status(&h, &id).await;
        assert_eq!((now.pending_writebacks, now.halted, now.last_error_code.as_deref()), (0, false, Some(code)), "{code}");
        sync(&h, &id, "pull").await;
        assert_eq!(status(&h, &id).await.last_error_code, None, "{code}: a pull says it is over");

        // Halted as it was: by the direction itself, or a rename the hub sets
        // it beside; and whether or not a write-back was refused so too.
        for (n, change) in [json!({ "direction": "pull_only" }), json!({ "label": "Renamed" })].into_iter().enumerate() {
            for refused_so in [false, true] {
                if !halts {
                    continue;
                }
                let case = format!("{code}, {change}, {refused_so}");
                let (id, names) = synced_vault(&h, &format!("LetGoHalted {code} {n} {refused_so}"), &["One"]).await;
                edit(&h, &names[0], "local-edit").await.unwrap();
                if refused_so {
                    keys.writeback_failed(&id, &names[0], code).unwrap();
                }
                writes_back_no_more(&h, &id).await;
                seed(&h, &id, pulled).await;
                let mut update = change.clone();
                update["id"] = json!(id);
                h.owner("vault.source_update", update).await.unwrap();
                let source = h.workspace().await.vault_sources.iter().find(|source| source.id == id).unwrap().clone();
                assert_eq!((source.direction, source.status.pending_writebacks), (SyncDirection::PullOnly, 0), "{case}: the premise");
                assert_eq!((source.status.halted, source.status.last_error_code.as_deref()), (true, Some(code)), "{case}");
            }
        }
    }
}

/// A delete found done upstream went through: the error its first try met is
/// told no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_found_done_ends_the_error_of_its_first_try() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("delete-done").await;
    let (id, names) = synced_vault(&h, "DeleteDone", &["One"]).await;
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "timed_out" })).await;
    sync(&h, &id, "push").await;
    let now = status(&h, &id).await;
    assert_eq!((now.pending_writebacks, now.last_error_code.as_deref()), (1, Some("timed_out")), "the premise");
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "not_found" })).await;
    let ran = sync(&h, &id, "push").await;
    assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(1), None), "{ran}");
    let now = status(&h, &id).await;
    assert_eq!((now.pending_writebacks, now.last_error_code, now.last_error_at), (0, None, None));
    assert_eq!(now.last_push_at, Some(h.hub.way.clock.now()));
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

// ------------------------------------------------------- the hub's own move

/// All `keys.db` has of the sources and what they synced: each secret's name
/// and version, each item's provenance and each write-back owed.
fn vault_now(h: &Hub) -> String {
    let keys = &h.hub.way.keys;
    let mut names = keys.secret_names();
    names.sort();
    let items: std::collections::BTreeMap<_, _> = keys.try_provenances().unwrap().items.into_iter().collect();
    let owed: Vec<_> = items.values().map(|prov| prov.source_id.clone()).collect::<BTreeSet<_>>().iter().map(|id| keys.writebacks(id)).collect();
    let sources = keys.secret_names_under("pill.vault_source.").unwrap();
    format!("{names:?} {items:?} {owed:?} {sources:?}")
}

/// Whether `refused` is the hub's, being copied for its move.
fn frozen_out(refused: Result<Applied, Rejected>) -> bool {
    refused.is_err_and(|why| crate::record::is_frozen_out(&why))
}

/// What a source syncs is in `keys.db` alone, so none of it is written once a
/// move copies that file: each command of a source, and each change of what
/// it synced, overtaken by the freeze or sent after it, is refused with
/// nothing written, and is done once the copy is called off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_of_a_source_is_written_while_a_move_copies_the_vault() {
    let h = Hub::start("move-sources").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "MoveCopies", &["Edited", "Deleted", "Conflicted", "Pulled"]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let upstream = |label: &str| {
        let item = login(&format!("MoveCopies-{label}"), label, "upstream-two").with(|i| i.vault = Some("MoveCopies".to_owned()));
        adapters().onepassword.put_upstream(&salt, item);
    };
    edit(&h, &names[2], "local-edit").await.unwrap();
    upstream("Conflicted");
    sync(&h, &id, "pull").await;
    assert_eq!(keys.provenance(&names[2]).unwrap().sync_state, SyncState::Conflict, "the premise");
    upstream("Pulled");

    let local = json!({ "username": "alice@example.com", "password": "local-edit", "urls": ["https://example.com/login"] }).to_string();
    let commands = [
        ("secret.save", json!({ "name": names[0], "kind": "password", "value": local, "replace": true })),
        ("secret.delete", json!({ "name": names[1] })),
        ("vault.conflict_resolve", json!({ "name": names[2], "resolution": "push_local" })),
        ("vault.source_sync", json!({ "id": id, "mode": "pull" })),
        ("vault.source_add", json!({ "provider": "onepassword", "label": "Another", "locality": "hub", "schedule": { "every": "manual" }, "scope": { "vaults": ["MoveCopiesAnother"] }, "credential": "ops_another" })),
        ("vault.source_update", json!({ "id": id, "credential": "ops_changed" })),
        ("vault.source_delete", json!({ "id": id, "keep_items": false })),
    ];
    let was = vault_now(&h);
    for (name, args) in &commands {
        // Overtaken: as far as the write, which the move holds off.
        let copying = keys.vault_rekey.write().await;
        let (way, member, sent, command) = (h.hub.way.clone(), h.member.clone(), args.clone(), *name);
        let asked = tokio::spawn(async move { way.send(member, None, command, sent, vec![]).await });
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert!(!asked.is_finished(), "the premise: {name} waits for the move");
        h.hub.record.freeze(true).await;
        drop(copying);
        assert!(frozen_out(asked.await.unwrap()), "{name}: overtaken");
        assert!(frozen_out(h.owner(name, args.clone()).await), "{name}: sent as it is copied");
        assert_eq!(vault_now(&h), was, "{name} wrote nothing");
        h.hub.record.freeze(false).await;
    }
    // Nor by the schedule, which is told nothing of it.
    h.hub.record.freeze(true).await;
    let source = h.hub.way.vault_source(&id).await.unwrap();
    let report = h.hub.way.run_source(&source, v::SyncRunMode::Both, Asked::Schedule, None).await;
    assert!(report.moving.is_some() && report.error.is_none(), "{report:?}");
    assert_eq!(vault_now(&h), was);
    h.hub.record.freeze(false).await;

    for (name, args) in &commands {
        let before = vault_now(&h);
        h.owner(name, args.clone()).await.unwrap_or_else(|why| panic!("{name}: {why:?}"));
        assert_ne!(vault_now(&h), before, "{name}");
    }
}

/// A move is not held up by a manager being asked, and what it answers after
/// the freeze is not kept: a pull is read again, and an edit sent is still
/// owed, found done by the next pull and never sent over it or in conflict.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_waits_for_no_manager_and_keeps_nothing_it_answers() {
    // How long what waits for no manager may take: it is held until told.
    const WAIT: std::time::Duration = std::time::Duration::from_secs(60);
    let _bound = BOUND.read().await;
    let onepassword = &adapters().onepassword;
    let h = Hub::start("move-mid-run").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "MoveMidRun", &["Edited", "Pulled"]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let overtaken = async |mode: &'static str| {
        let was = vault_now(&h);
        let manager = onepassword.hold(&id);
        let (way, member, args) = (h.hub.way.clone(), h.member.clone(), json!({ "id": id, "mode": mode }));
        let asked = tokio::spawn(async move { way.send(member, None, "vault.source_sync", args, vec![]).await });
        tokio::time::timeout(WAIT, manager.asked()).await.expect("the premise: its manager is asked");
        tokio::time::timeout(WAIT, h.hub.record.freeze(true)).await.expect("no manager is waited for");
        drop(tokio::time::timeout(WAIT, keys.vault_rekey.write()).await.expect("no manager is waited for"));
        assert!(!asked.is_finished(), "the premise: its manager is still being asked: {mode}");
        manager.answer();
        assert!(frozen_out(asked.await.unwrap()), "{mode}");
        assert_eq!(vault_now(&h), was, "{mode} kept nothing");
        onepassword.let_go(&id);
        h.hub.record.freeze(false).await;
    };

    let changed = login("MoveMidRun-Pulled", "Pulled", "upstream-two").with(|i| i.vault = Some("MoveMidRun".to_owned()));
    onepassword.put_upstream(&salt, changed);
    overtaken("pull").await;

    edit(&h, &names[0], "local-edit").await.unwrap();
    overtaken("push").await;
    assert_eq!(upstream_password("MoveMidRun", "Edited"), "local-edit", "the premise: its manager took it");
    assert_eq!(owed(&h, &id), [(names[0].clone(), 0)], "still owed, no try of it spent");

    // Wherever the hub is next.
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["conflicts"].as_u64(), ran["error"].as_str()), (Some(0), None), "{ran}");
    assert!(owed(&h, &id).is_empty());
    assert!(names.iter().all(|name| keys.provenance(name).unwrap().sync_state == SyncState::Synced));
    assert!(keys.try_secret_raw(&names[1]).unwrap().unwrap().0.contains("upstream-two"));
}

/// A source's change the record refuses leaves the credential it had.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_change_of_a_source_keeps_its_credential() {
    let h = Hub::start("refused-credential").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "RefusedCredential", &[]).await;
    let credential = || open_source(keys, &id).unwrap().credential.as_deref().map(|kept| kept.to_string());
    h.owner("vault.source_update", json!({ "id": id, "credential": "ops_first" })).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "credential": "ops_second", "label": "two\nlines" })).await.expect_err("no such label");
    assert_eq!(credential().as_deref(), Some("ops_first"));
}

/// Sends `name` as the owner, in a task of its own.
fn sent(h: &Hub, id: Option<&str>, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Applied, Rejected>> {
    let (way, member, id) = (h.hub.way.clone(), h.member.clone(), id.map(str::to_owned));
    tokio::spawn(async move { way.send(member, id, name, args, vec![]).await })
}

async fn later(ms: u64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}

/// The credential kept for source `id`.
fn credential_of(h: &Hub, id: &str) -> Option<String> {
    open_source(&h.hub.way.keys, id).unwrap().credential.as_deref().map(|kept| kept.to_string())
}

/// #84908 Minor 3: on the copy a move left behind, nothing of a source is
/// written, whoever asks, and it is refused for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_of_a_source_is_written_once_the_hub_moved() {
    let h = Hub::start("moved-sources").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "MovedSources", &["Edited", "Deleted", "Owed"]).await;
    edit(&h, &names[2], "local-edit").await.unwrap();
    let to = scratch("moved-sources-snapshot").join("hub");
    h.owner("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } })).await.unwrap();
    crate::mobility::export(&h.hub.record, keys, None, &h._dir, &to, &h.member, std::time::Duration::from_secs(5)).await.unwrap();
    assert!(h.hub.record.is_demoted(), "the premise");

    let was = vault_now(&h);
    let local = json!({ "username": "alice@example.com", "password": "too-late", "urls": ["https://example.com/login"] }).to_string();
    for (name, args) in [
        ("secret.save", json!({ "name": names[0], "kind": "password", "value": local, "replace": true })),
        ("secret.delete", json!({ "name": names[1] })),
        ("vault.source_sync", json!({ "id": id, "mode": "both" })),
        ("vault.source_add", json!({ "provider": "onepassword", "label": "Another", "locality": "hub", "schedule": { "every": "manual" }, "scope": { "vaults": ["MovedSourcesAnother"] }, "credential": "ops_another" })),
        ("vault.source_update", json!({ "id": id, "credential": "ops_changed" })),
        ("vault.source_delete", json!({ "id": id, "keep_items": false })),
        ("vault.source_delete", json!({ "id": id, "keep_items": true })),
    ] {
        let refused = h.owner(name, args).await.expect_err(name);
        assert!(refused.to_string().contains("moved to another machine"), "{name}: {refused:?}");
        assert_eq!(vault_now(&h), was, "{name} wrote nothing");
    }
    let source = h.hub.way.vault_source(&id).await.unwrap();
    let report = h.hub.way.run_source(&source, v::SyncRunMode::Both, Asked::Schedule, None).await;
    assert!(report.moving.is_some() && report.error.is_none(), "{report:?}");
    assert_eq!((vault_now(&h), upstream_password("MovedSources", "Owed")), (was, "upstream".to_owned()));
}

/// #84908 P1-2: a source's credential is changed by one at a time, never
/// beside a run or a delete of it. Refused, or told again, a change leaves
/// the one the record's last change gave; and none is kept for a source let
/// go as it waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_credential_waits_its_turn_and_leaves_none_behind() {
    let h = Hub::start("credential-turns").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "CredentialTurns", &[]).await;
    let change = |credential: &str| json!({ "id": id, "credential": credential });
    h.owner("vault.source_update", change("ops_first")).await.unwrap();

    let run = Running::take(&id).unwrap();
    let asked = sent(&h, None, "vault.source_update", change("ops_second"));
    later(400).await;
    assert!(!asked.is_finished(), "it waits for the run");
    assert_eq!(credential_of(&h, &id).as_deref(), Some("ops_first"), "with nothing written");
    drop(run);
    asked.await.unwrap().unwrap();
    assert_eq!(credential_of(&h, &id).as_deref(), Some("ops_second"));

    // Refused both, whichever is written and put back first.
    for _ in 0..5 {
        let refused = |credential: &str| sent(&h, None, "vault.source_update", json!({ "id": id, "credential": credential, "label": "two\nlines" }));
        let (one, other) = tokio::join!(refused("ops_one"), refused("ops_other"));
        assert!(one.unwrap().is_err() && other.unwrap().is_err(), "no such label");
        assert_eq!(credential_of(&h, &id).as_deref(), Some("ops_second"));
    }

    // Told again after another change: answered as it was, and not done.
    sent(&h, Some("told-twice"), "vault.source_update", change("ops_third")).await.unwrap().unwrap();
    h.owner("vault.source_update", change("ops_fourth")).await.unwrap();
    let again = sent(&h, Some("told-twice"), "vault.source_update", change("ops_third")).await.unwrap().unwrap();
    assert!(again.replayed, "the premise: {again:?}");
    assert_eq!(credential_of(&h, &id).as_deref(), Some("ops_fourth"));

    // Let go as the change waited, as its delete holds it.
    let run = Running::take(&id).unwrap();
    let asked = sent(&h, None, "vault.source_update", change("ops_late"));
    later(400).await;
    let delete: Command = serde_json::from_value(json!({ "name": "vault.source_delete", "args": { "id": id } })).unwrap();
    h.hub.record.apply(Envelope::new("let-go", h.member.clone(), delete)).await.unwrap();
    keys.drop_secret(&v::source_secret_name(&id)).unwrap();
    drop(run);
    asked.await.unwrap().expect_err("no such source any more");
    assert!(!keys.secret_kept(&v::source_secret_name(&id)), "no key is left of it");
}

/// #84908 P2-1: a source is let go by the record first. Refused there, by a
/// move that began since or for what it is, all it synced is as it was;
/// taken, its items go, and their policies with them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_the_record_keeps_loses_nothing() {
    let h = Hub::start("delete-refused").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "DeleteRefused", &["Edited", "Kept"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "credential": "ops_kept" })).await.unwrap();
    sent(&h, Some("had-already"), "secret.set_policy", json!({ "secret": names[1], "assistant": { "mode": "blanket" } })).await.unwrap().unwrap();
    let policy = policy_of(&h, &names[1]).await;
    let was = vault_now(&h);
    let intact = async || {
        assert_eq!(vault_now(&h), was);
        assert_eq!(credential_of(&h, &id).as_deref(), Some("ops_kept"));
        assert_eq!(policy_of(&h, &names[1]).await, policy);
        h.hub.way.vault_source(&id).await.expect("still there");
    };

    // Past the hub's own check of the move, as the record is told.
    for keep_items in [false, true] {
        let (way, member, args) = (h.hub.way.clone(), h.member.clone(), json!({ "id": id, "keep_items": keep_items }));
        let refused = crate::vault_unlock::moving::frozen_at_the_record(&h.hub, &h.member, async move { way.send(member, None, "vault.source_delete", args, vec![]).await }).await;
        assert!(frozen_out(refused));
        intact().await;
        h.hub.record.freeze(false).await;
    }
    // Under an id another command had.
    sent(&h, Some("had-already"), "vault.source_delete", json!({ "id": id })).await.unwrap().expect_err("the id is another's");
    intact().await;

    let gone = h.owner("vault.source_delete", json!({ "id": id })).await.unwrap();
    assert!(matches!(gone.output, Output::VaultSourceDeleted { items_dropped: 2, .. }), "{:?}", gone.output);
    assert!(names.iter().all(|name| !keys.secret_kept(name)) && !keys.secret_kept(&v::source_secret_name(&id)));
    assert!(keys.writebacks(&id).is_empty());
    assert!(h.workspace().await.vault_policies.iter().all(|policy| policy.secret != names[1]), "its policy goes with it");
}

/// #85052 P2: a source's delete whose caller is gone (its line closed) as the
/// record takes it, or before its turn, is done to its end: its key and
/// write-backs go, its items go or are kept as the owner's own, and the
/// policies of those that go with them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_whose_deleter_is_gone_leaves_nothing_behind() {
    let h = Hub::start("deleter-gone").await;
    let keys = &h.hub.way.keys;
    for (vault, keep_items, in_line) in [("GoneDrop", false, false), ("GoneKeep", true, false), ("GoneInLine", false, true)] {
        let (id, names) = synced_vault(&h, vault, &["Edited", "Granted"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        h.owner("vault.source_update", json!({ "id": id, "credential": "ops_kept" })).await.unwrap();
        h.owner("secret.set_policy", json!({ "secret": names[1], "assistant": { "mode": "blanket" } })).await.unwrap();
        policy_of(&h, &names[1]).await;
        assert!(credential_of(&h, &id).is_some() && !keys.writebacks(&id).is_empty(), "the premise");
        let args = json!({ "id": id, "keep_items": keep_items });

        let gone = if in_line {
            // Waiting for a run of it to end.
            let run = Running::wait(&id).await.unwrap();
            let asked = sent(&h, None, "vault.source_delete", args);
            later(500).await;
            assert!(!asked.is_finished(), "the premise: it waits its turn");
            asked.abort();
            let gone = asked.await;
            drop(run);
            gone
        } else {
            // The record's writer busy, so the delete waits in its queue.
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let (held, holding) = tokio::sync::oneshot::channel();
            let record = h.hub.record.clone();
            let busy = tokio::spawn(async move {
                let hold = move |_: &pill_record::SqliteStore| {
                    let _ = held.send(());
                    let _ = wait.recv();
                    Ok(())
                };
                record.maintain(hold).await
            });
            holding.await.expect("the writer is held");
            let queued = h.hub.record.write_queue_depth();
            let asked = sent(&h, None, "vault.source_delete", args);
            let waits = || h.hub.record.write_queue_depth() > queued && keys.vault_rekey.try_write().is_err();
            for _ in 0..500 {
                if waits() {
                    break;
                }
                later(20).await;
            }
            assert!(waits() && !asked.is_finished(), "the premise: it waits for the record, the vault held");
            asked.abort();
            let gone = asked.await;
            assert!(credential_of(&h, &id).is_some(), "the premise: nothing let go before the record's word");
            drop(go);
            let _ = busy.await;
            gone
        };
        assert!(gone.is_err_and(|err| err.is_cancelled()), "gone before it was answered");

        // Its policies are the last to go.
        let mut left = true;
        for _ in 0..500 {
            left = keys.secret_kept(&v::source_secret_name(&id)) || (!keep_items && h.workspace().await.vault_policies.iter().any(|policy| policy.secret == names[1]));
            if !left {
                break;
            }
            later(20).await;
        }
        assert!(!left, "{vault}: its key or a policy was left behind");
        h.hub.way.vault_source(&id).await.expect_err("the record let it go");
        assert!(keys.writebacks(&id).is_empty() && keys.synced_items(&id).is_empty(), "{vault}");
        assert!(names.iter().all(|name| keys.secret_kept(name) == keep_items), "{vault}");
        // Let go of too: its run, and the vault.
        assert!(Running::wait(&id).await.is_ok());
        drop(keys.vault_rekey.write().await);
    }
}

/// #84835 Minor 2: a move that begins once the record has a source's new
/// direction leaves its items as they were; the change stands, and is told on
/// each when the direction is next set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_direction_changed_as_the_hub_moves_writes_nothing_on_its_items() {
    let h = Hub::start("move-direction").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "MoveDirection", &["One", "Two"]).await;
    let read_only = || names.iter().map(|name| keys.provenance(name).unwrap().read_only).collect::<Vec<_>>();
    assert_eq!(read_only(), [false, false], "the premise");
    let was = vault_now(&h);
    let copying = keys.vault_rekey.write().await;
    let asked = sent(&h, None, "vault.source_update", json!({ "id": id, "direction": "pull_only" }));
    for _ in 0..500 {
        if h.hub.way.vault_source(&id).await.unwrap().direction == SyncDirection::PullOnly {
            break;
        }
        later(20).await;
    }
    later(300).await;
    assert!(!asked.is_finished(), "the premise: the record has it, and its items wait");
    h.hub.record.freeze(true).await;
    drop(copying);
    asked.await.unwrap().expect("the record's already");
    assert_eq!(vault_now(&h), was, "nothing written on them");
    h.hub.record.freeze(false).await;
    h.owner("vault.source_update", json!({ "id": id, "direction": "pull_only" })).await.unwrap();
    assert_eq!(read_only(), [true, true]);
}

/// #84835 Minor 2 and #84908 Minor 2: write-backs owed to a manager that
/// takes none any more are not let go as the hub moves, and the run ends
/// there: its manager is not asked for a pull that would not be kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stale_writebacks_are_not_let_go_as_the_hub_moves() {
    use pill_vault_sync::memory::{MEMORY_MODE, MEMORY_PULL_MS};
    let h = Hub::start("move-stale-writebacks").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "MoveStale", &["Edited"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    // Past the hub's own check, as one kept from before it.
    let settings = [(MEMORY_MODE.to_owned(), "read_only".to_owned()), (MEMORY_PULL_MS.to_owned(), "20000".to_owned())];
    let before = v::VaultSourceUpdate { id: id.clone(), settings: Some(settings.into()), ..Default::default() };
    h.hub.way.apply_now(Envelope::new("kept-before", h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();
    let was = vault_now(&h);

    let copying = keys.vault_rekey.write().await;
    let asked = sent(&h, None, "vault.source_sync", json!({ "id": id, "mode": "both" }));
    later(500).await;
    let copying = crate::vault_unlock::moving::one_step(keys, copying).await;
    later(300).await;
    assert_eq!(vault_now(&h), was, "the premise: it waits to let them go");
    h.hub.record.freeze(true).await;
    drop(copying);
    let refused = tokio::time::timeout(std::time::Duration::from_secs(10), asked).await.expect("its manager is not asked").unwrap();
    assert!(frozen_out(refused));
    assert_eq!(vault_now(&h), was);
    assert_eq!(owed(&h, &id), [(names[0].clone(), 0)]);
    h.hub.record.freeze(false).await;

    // Let go by its next run, wherever the hub is.
    let settings = [(MEMORY_MODE.to_owned(), "read_only".to_owned())];
    let before = v::VaultSourceUpdate { id: id.clone(), settings: Some(settings.into()), ..Default::default() };
    h.hub.way.apply_now(Envelope::new("kept-before-too", h.member.clone(), Command::VaultSourceUpdate(before))).await.unwrap();
    sync(&h, &id, "both").await;
    assert!(owed(&h, &id).is_empty());
}

/// #84835 Minor 2: a vault a push finds read alone is not told so on each of
/// its items as the hub moves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vault_found_read_alone_as_the_hub_moves_is_not_told_on_its_items() {
    use pill_vault_sync::memory::MEMORY_FILE;
    let h = Hub::start("move-found-read-only").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "MoveFoundReadOnly", &["Edited", "Other"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    set(&h, &id, json!({ MEMORY_FILE: "read_only" })).await;
    let mut copying = keys.vault_rekey.write().await;
    let asked = sent(&h, None, "vault.source_sync", json!({ "id": id, "mode": "push" }));
    for _ in 0..40 {
        later(300).await;
        if keys.provenance(&names[0]).unwrap().sync_state == SyncState::Failed {
            break;
        }
        copying = crate::vault_unlock::moving::one_step(keys, copying).await;
    }
    assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Failed, "the premise: its manager refused it for good");
    // Past its look for a next batch, to what it says of the vault.
    copying = crate::vault_unlock::moving::one_step(keys, copying).await;
    later(500).await;
    assert!(!asked.is_finished(), "the premise: it waits for the move");
    let was = vault_now(&h);
    h.hub.record.freeze(true).await;
    drop(copying);
    assert!(frozen_out(asked.await.unwrap()));
    assert_eq!(vault_now(&h), was);
    assert!(names.iter().all(|name| !keys.provenance(name).unwrap().read_only));
    h.hub.record.freeze(false).await;
}

// ------------------------------------------- what a source let go leaves

/// The record's writer, held until what is given is dropped: what is asked of
/// it waits in its queue.
async fn writer_held(h: &Hub) -> std::sync::mpsc::Sender<()> {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (held, holding) = tokio::sync::oneshot::channel();
    let record = h.hub.record.clone();
    tokio::spawn(async move {
        let hold = move |_: &pill_record::SqliteStore| {
            let _ = held.send(());
            let _ = wait.recv();
            Ok(())
        };
        record.maintain(hold).await
    });
    holding.await.expect("the writer is held");
    go
}

/// Waits until what `queued` tells of ([`crate::record::Record::wait_queued_for_tests`])
/// waits for the record: that command, never a write of the hub's own.
async fn queued_up(queued: tokio::sync::oneshot::Receiver<()>) {
    tokio::time::timeout(std::time::Duration::from_secs(10), queued).await.expect("it waits for the record").expect("it is told");
}

/// Waits until `many` of `h`'s pulls, sweeps and deletes are at the names of
/// 1Password's items: one holds them, and the rest are in the lock's queue
/// behind it, so whoever asks next comes after them all. Told by the lock's
/// own count: each keeps it from when it asks until it is done
/// ([`names_held`]). One that has only asked is counted too, and would let the
/// next past it, so none may be short of the queue (`names_unqueued`); and
/// that one has them is told by the lock itself.
async fn at_the_names(h: &Hub, many: usize) {
    let keys = &h.hub.way.keys;
    let (mut at, mut held, mut unqueued) = (0, false, 0);
    for _ in 0..3_000 {
        {
            // Both counts under the one lock each asks with: none is in the
            // first and not yet in the second.
            let all = keys.provider_names.lock().unwrap();
            (at, held) = all.get(&VaultProvider::OnePassword).map_or((0, false), |names| (Arc::strong_count(names) - 1, names.try_lock().is_err()));
            unqueued = keys.names_unqueued.load(std::sync::atomic::Ordering::SeqCst);
        }
        if at == many && held && unqueued == 0 {
            return;
        }
        later(20).await;
    }
    panic!("{at} at the names, not {many} (held: {held}, not queued yet: {unqueued})");
}

/// Two hubs in one process, as every test's here are, share no names.
#[tokio::test]
async fn a_hub_waits_for_no_other_hubs_names() {
    let dir = scratch("names-apart");
    let [one, other] = ["one", "other"].map(|hub| Keys::open(&dir.join(format!("{hub}.db")), &dir.join(format!("{hub}.key"))).unwrap());
    let _held = names_held(&one, [VaultProvider::OnePassword].into()).await;
    tokio::time::timeout(std::time::Duration::from_secs(10), names_held(&other, [VaultProvider::OnePassword].into())).await.expect("its own names are free");
}

/// Source `id` let go as by a hub that stops once the record has said so and
/// before anything kept of it goes: its delete, cut off as it waits for the
/// record's answer.
async fn cut_short(h: &Hub, id: &str, keep_items: bool) {
    let go = writer_held(h).await;
    let queued = h.hub.record.wait_queued_for_tests(format!("cut-{id}"));
    let args: Command = serde_json::from_value(json!({ "name": "vault.source_delete", "args": { "id": id, "keep_items": keep_items } })).unwrap();
    let Command::VaultSourceDelete(delete) = args.clone() else { panic!() };
    let (way, envelope) = (h.hub.way.clone(), Envelope::new(format!("cut-{id}"), h.member.clone(), args));
    let asked = tokio::spawn(async move { way.vault_source_let_go(envelope, delete, None).await });
    queued_up(queued).await;
    asked.abort();
    assert!(asked.await.is_err_and(|err| err.is_cancelled()), "the premise: it was not done");
    drop(go);
    for _ in 0..500 {
        if h.hub.way.vault_source(id).await.is_err() {
            assert!(h.hub.way.keys.secret_kept(&v::source_secret_name(id)), "the premise: its key is left");
            return;
        }
        later(20).await;
    }
    panic!("the record never let it go");
}

/// `name` given to the owner's assistant without asking.
async fn granted(h: &Hub, name: &str) {
    h.owner("secret.set_policy", json!({ "secret": name, "assistant": { "mode": "blanket" } })).await.unwrap();
    policy_of(h, name).await;
}

async fn has_policy(h: &Hub, name: &str) -> bool {
    h.workspace().await.vault_policies.iter().any(|policy| policy.secret == name)
}

/// Nothing is kept of source `id`: no key, item or write-back, nor a word on
/// what becomes of its items.
fn nothing_left(h: &Hub, id: &str) {
    let keys = &h.hub.way.keys;
    assert!(!keys.vault_source_ids().unwrap().iter().any(|kept| kept == id));
    assert!(!keys.secret_kept(&v::source_secret_name(id)) && keys.synced_items(id).is_empty() && keys.writebacks(id).is_empty());
    assert_eq!(keys.disposition(id).unwrap(), None);
}

/// #85052 Minor 1: an item synced anew under the name of one gone before is
/// granted nothing by that one's policy, left behind by a move; those kept,
/// changed or gone upstream, keep theirs at every sync.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_synced_item_is_granted_nothing_by_one_gone_before_it() {
    let h = Hub::start("left-policies").await;
    let keys = &h.hub.way.keys;
    let labels = ["Changed", "Gone", "Same"];
    let (first, names) = synced_vault(&h, "LeftPolicies", &labels).await;
    let (_, others) = synced_vault(&h, "LeftPoliciesOther", &["Other"]).await;
    for name in names.iter().chain(&others) {
        granted(&h, name).await;
    }
    // Let go with its items, their policies left, as a move leaves them.
    cut_short(&h, &first, false).await;
    source_let_go(keys, &first, &names, &Disposition::Drop);
    for name in &names {
        assert!(!keys.secret_kept(name) && has_policy(&h, name).await, "the premise");
    }

    // A policy that cannot be let go keeps the new item out: never there with
    // the old one's grants.
    let add = json!({ "provider": "onepassword", "label": "Again", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "scope": { "vaults": ["LeftPolicies"] } });
    let Output::VaultSourceKept { id } = h.owner("vault.source_add", add).await.unwrap().output else { panic!() };
    let was = vault_now(&h);
    let (way, member, args) = (h.hub.way.clone(), h.member.clone(), json!({ "id": id, "mode": "pull" }));
    let refused = crate::vault_unlock::moving::frozen_at_the_record(&h.hub, &h.member, async move { way.send(member, None, "vault.source_sync", args, vec![]).await }).await;
    assert!(frozen_out(refused));
    assert_eq!(vault_now(&h), was, "nothing of the pull is kept");
    h.hub.record.freeze(false).await;

    let ran = sync(&h, &id, "pull").await;
    assert_eq!((ran["changed"].as_u64(), ran["error"].as_str()), (Some(3), None), "{ran}");
    for name in &names {
        assert_eq!(keys.provenance(name).unwrap().source_id, id, "the premise: it took the name");
        assert!(!has_policy(&h, name).await, "{name}");
    }
    policy_of(&h, &others[0]).await;

    // The new items' own policies stay, whatever becomes of them upstream.
    for name in &names {
        granted(&h, name).await;
    }
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let in_vault = |label: &str, password: &str| login(&format!("LeftPolicies-{label}"), label, password).with(|i| i.vault = Some("LeftPolicies".to_owned()));
    adapters().onepassword.put_upstream(&salt, in_vault("Changed", "upstream-two"));
    adapters().onepassword.put_upstream(&salt, in_vault("New", "upstream"));
    adapters().onepassword.vault.lock().unwrap().items.remove("LeftPolicies-Gone").expect("the premise");
    let ran = sync(&h, &id, "pull").await;
    assert_eq!((ran["changed"].as_u64(), ran["tombstoned"].as_u64()), (Some(2), Some(1)), "{ran}");
    for name in &names {
        policy_of(&h, name).await;
    }
}

/// #85052 P2: what a hub that stopped as it let a source go left behind goes
/// at its next start: the key, items, write-backs and policies. Items the
/// owner keeps are his own then, but for one with no value here. A source
/// that is there is left as it is; swept again, nothing changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_source_let_go_left_behind_goes_at_the_next_start() {
    let h = Hub::start("orphans").await;
    let keys = h.hub.way.keys.clone();
    let (live, live_names) = synced_vault(&h, "OrphansLive", &["Edited", "Granted"]).await;
    let (dropped, dropped_names) = synced_vault(&h, "OrphansDropped", &["Edited", "Granted"]).await;
    let (kept, kept_names) = synced_vault(&h, "OrphansKept", &["Edited", "Granted"]).await;
    for names in [&live_names, &dropped_names, &kept_names] {
        edit(&h, &names[0], "local-edit").await.unwrap();
        granted(&h, &names[1]).await;
    }
    let live_fetched = "1p/orphanskept/live-fetched";
    let prov = Provenance { source_id: kept.clone(), external_id: "live-fetched".into(), ..Default::default() };
    keys.put_synced_secret(live_fetched, JIT_SEALED, 1, &Typed { kind: SecretKind::Password, ..Default::default() }, &prov).unwrap();
    let live_was = (keys.synced_items(&live), keys.writebacks(&live));
    cut_short(&h, &dropped, false).await;
    cut_short(&h, &kept, true).await;
    assert!(dropped_names.iter().chain(&kept_names).all(|name| keys.provenance(name).is_some()), "the premise: all of it is left");
    drop(keys);

    let h = h.again().await;
    let keys = &h.hub.way.keys;
    let mut left = true;
    for _ in 0..500 {
        left = keys.vault_source_ids().unwrap() != [live.clone()] || has_policy(&h, &dropped_names[1]).await;
        if !left {
            break;
        }
        later(20).await;
    }
    assert!(!left, "something was left behind");
    nothing_left(&h, &dropped);
    nothing_left(&h, &kept);
    assert!(dropped_names.iter().all(|name| !keys.secret_kept(name)));
    for name in &kept_names {
        assert!(keys.secret_kept(name) && keys.provenance(name).is_none(), "{name} is the owner's own");
    }
    assert!(keys.try_secret_raw(&kept_names[0]).unwrap().unwrap().0.contains("local-edit"));
    assert!(!keys.secret_kept(live_fetched), "it had no value to keep");
    policy_of(&h, &kept_names[1]).await;

    assert_eq!((keys.synced_items(&live), keys.writebacks(&live)), live_was);
    open_source(keys, &live).unwrap();
    policy_of(&h, &live_names[1]).await;
    let was = vault_now(&h);
    h.hub.way.vault_orphans_swept().await;
    assert_eq!(vault_now(&h), was);
}

/// A second source of `vault`, not pulled yet: a new item of it takes its
/// namesake's name once that is free.
async fn beside(h: &Hub, vault: &str) -> String {
    let add = json!({ "provider": "onepassword", "label": format!("{vault} beside"), "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "scope": { "vaults": [vault] } });
    let Output::VaultSourceKept { id } = h.owner("vault.source_add", add).await.unwrap().output else { panic!() };
    id
}

/// Each of `names` is kept with its policy: none is free while what was
/// granted under it still stands.
async fn all_granted(h: &Hub, names: &[String]) {
    for name in names {
        assert!(h.hub.way.keys.secret_kept(name) && has_policy(h, name).await, "`{name}` is free with its policy left");
    }
}

/// #85735 P2-1, #85746 P1-1: a pull waits while another source of its manager
/// is let go, by the start's sweep or the owner, so what it keeps under the
/// names that one held is granted nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_waits_for_the_policies_of_the_names_another_source_lets_go() {
    let h = Hub::start("names-let-go").await;
    let keys = &h.hub.way.keys;
    for (vault, swept) in [("NamesSwept", true), ("NamesDeleted", false)] {
        let (gone, names) = synced_vault(&h, vault, &["One", "Two", "Three"]).await;
        for name in &names {
            granted(&h, name).await;
        }
        let new = beside(&h, vault).await;
        if swept {
            cut_short(&h, &gone, false).await;
        }
        let go = writer_held(&h).await;
        let way = h.hub.way.clone();
        let going = if swept {
            tokio::spawn(async move { way.vault_orphans_swept().await })
        } else {
            let asked = sent(&h, None, "vault.source_delete", json!({ "id": gone }));
            tokio::spawn(async move { drop(asked.await.unwrap().unwrap()) })
        };
        at_the_names(&h, 1).await;
        let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
        at_the_names(&h, 2).await;
        assert!(!going.is_finished() && !pulling.is_finished(), "the premise");
        assert!(keys.synced_items(&new).is_empty(), "{vault}: it waits");
        all_granted(&h, &names).await;
        drop(go);
        going.await.unwrap();
        pulling.await.unwrap().unwrap();
        nothing_left(&h, &gone);
        for name in &names {
            assert_eq!(keys.provenance(name).unwrap().source_id, new, "the premise: it took the name");
            assert!(!has_policy(&h, name).await, "{vault}: `{name}` is granted what one gone before it was");
        }
    }
}

/// The other way round: a sweep waits for a pull of the same manager that
/// looked for policies left behind already, so no name is freed under it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_frees_no_name_under_a_pull_of_the_same_manager() {
    let h = Hub::start("names-pulled").await;
    let keys = &h.hub.way.keys;
    let (gone, names) = synced_vault(&h, "NamesPulled", &["One", "Two", "Three"]).await;
    let (before, left) = synced_vault(&h, "NamesPulledLeft", &["Left"]).await;
    for name in names.iter().chain(&left) {
        granted(&h, name).await;
    }
    // What the pull finds left behind, and is held up at.
    cut_short(&h, &before, false).await;
    source_let_go(keys, &before, &left, &Disposition::Drop);
    let new = beside(&h, "NamesPulled").await;
    cut_short(&h, &gone, false).await;

    let go = writer_held(&h).await;
    let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
    at_the_names(&h, 1).await;
    let way = h.hub.way.clone();
    let sweeping = tokio::spawn(async move { way.vault_orphans_swept().await });
    at_the_names(&h, 2).await;
    assert!(!sweeping.is_finished() && !pulling.is_finished(), "the premise");
    all_granted(&h, &names).await;
    drop(go);
    pulling.await.unwrap().unwrap();
    sweeping.await.unwrap();
    nothing_left(&h, &gone);
    let items = keys.synced_items(&new);
    assert_eq!(items.len(), names.len());
    for name in items.iter().map(|(name, _)| name).chain(&names).chain(&left) {
        assert!(!has_policy(&h, name).await, "{name}");
    }
}

/// #85735 P2-2: where nobody noted what becomes of a source's items, let go by
/// a hub from before it was noted, they may be ones the owner keeps: they are
/// his own, with their policies. The source's key and write-backs go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn items_nobody_said_go_are_the_owners_own() {
    let h = Hub::start("orphans-unsaid").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "OrphansUnsaid", &["Edited", "Granted"]).await;
    edit(&h, &names[0], "local-edit").await.unwrap();
    granted(&h, &names[1]).await;
    cut_short(&h, &id, false).await;
    keys.note_disposition(&id, None).unwrap();
    assert!(keys.writebacks(&id).len() == 1 && keys.secret_kept(&v::source_secret_name(&id)), "the premise");
    h.hub.way.vault_orphans_swept().await;
    nothing_left(&h, &id);
    for name in &names {
        assert!(keys.secret_kept(name) && keys.provenance(name).is_none(), "{name} is the owner's own");
    }
    assert!(keys.try_secret_raw(&names[0]).unwrap().unwrap().0.contains("local-edit"));
    policy_of(&h, &names[1]).await;
    edit(&h, &names[1], "his-own").await.expect("changed as any of his");
}

/// What the owner said of a source's items stands for one that could not be
/// let go, or made his own, with it: the next start does it. #85746 Minor 3:
/// another delete that waited for the first, saying otherwise, changes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_owner_said_of_items_stands_until_it_is_done() {
    let h = Hub::start("orphans-stuck").await;
    let keys = &h.hub.way.keys;
    let (dropped, dropped_names) = synced_vault(&h, "StuckDropped", &["Goes", "Stuck"]).await;
    let (kept, kept_names) = synced_vault(&h, "StuckKept", &["Kept", "Stuck"]).await;
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    db.execute_batch(&format!(
        "CREATE TRIGGER stuck_dropped BEFORE DELETE ON secret WHEN old.name = '{}' BEGIN SELECT RAISE(ABORT, 'stuck'); END;          CREATE TRIGGER stuck_kept BEFORE UPDATE ON secret_meta WHEN old.name = '{}' BEGIN SELECT RAISE(ABORT, 'stuck'); END;",
        dropped_names[1], kept_names[1]
    ))
    .unwrap();

    h.owner("vault.source_delete", json!({ "id": dropped })).await.expect_err("one is left");
    assert!(!keys.secret_kept(&dropped_names[0]) && keys.secret_kept(&dropped_names[1]));
    assert_eq!(keys.disposition(&dropped).unwrap(), Some(Disposition::Drop));

    let go = writer_held(&h).await;
    let queued = h.hub.record.wait_queued_for_tests("first-delete");
    let first = sent(&h, Some("first-delete"), "vault.source_delete", json!({ "id": kept, "keep_items": true }));
    queued_up(queued).await;
    let second = sent(&h, None, "vault.source_delete", json!({ "id": kept }));
    later(500).await;
    assert!(!second.is_finished(), "the premise: it waits for the first");
    drop(go);
    first.await.unwrap().expect_err("one is left");
    second.await.unwrap().expect_err("it is let go already");
    assert!(kept_names.iter().all(|name| keys.secret_kept(name)));
    assert_eq!(keys.disposition(&kept).unwrap(), Some(Disposition::Keep { valueless: vec![] }));

    db.execute_batch("DROP TRIGGER stuck_dropped; DROP TRIGGER stuck_kept;").unwrap();
    h.hub.way.vault_orphans_swept().await;
    nothing_left(&h, &dropped);
    nothing_left(&h, &kept);
    assert!(!keys.secret_kept(&dropped_names[1]));
    assert!(kept_names.iter().all(|name| keys.secret_kept(name) && keys.provenance(name).is_none()));
}

/// The sweep opens nothing a Vault password locks: it goes, or is kept as the
/// owner's own, all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_left_behind_goes_though_the_vault_password_locks_it() {
    let h = Hub::start("orphans-locked").await;
    let keys = &h.hub.way.keys;
    let (dropped, dropped_names) = synced_vault(&h, "OrphansLockedDropped", &["One"]).await;
    let (kept, kept_names) = synced_vault(&h, "OrphansLockedKept", &["One"]).await;
    cut_short(&h, &dropped, false).await;
    cut_short(&h, &kept, true).await;
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    assert!(keys.vault_sealed(&dropped_names[0]) && keys.vault_sealed(&kept_names[0]), "the premise");
    h.hub.way.vault_orphans_swept().await;
    nothing_left(&h, &dropped);
    nothing_left(&h, &kept);
    assert!(!keys.secret_kept(&dropped_names[0]));
    assert!(keys.vault_sealed(&kept_names[0]) && keys.provenance(&kept_names[0]).is_none());
}

/// A hub being copied for its move, or that has moved, sweeps nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_swept_as_the_hub_moves_nor_after() {
    let h = Hub::start("orphans-moving").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "OrphansMoving", &["One"]).await;
    cut_short(&h, &id, false).await;
    let was = vault_now(&h);
    // Overtaken as it waits for the vault, and begun after.
    let copying = keys.vault_rekey.write().await;
    let way = h.hub.way.clone();
    let sweeping = tokio::spawn(async move { way.vault_orphans_swept().await });
    later(500).await;
    assert!(!sweeping.is_finished(), "the premise: it waits for the move");
    h.hub.record.freeze(true).await;
    drop(copying);
    sweeping.await.unwrap();
    h.hub.way.vault_orphans_swept().await;
    assert_eq!(vault_now(&h), was);
    h.hub.record.freeze(false).await;

    let to = scratch("orphans-moving-snapshot").join("hub");
    h.owner("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } })).await.unwrap();
    crate::mobility::export(&h.hub.record, keys, None, &h._dir, &to, &h.member, std::time::Duration::from_secs(5)).await.unwrap();
    assert!(h.hub.record.is_demoted(), "the premise");
    h.hub.way.vault_orphans_swept().await;
    assert_eq!(vault_now(&h), was);
}

/// A source being added has its key before the record has it: the sweep waits
/// for it, though whoever added it is gone, and asks the record again. One
/// refused, or sent again, leaves no key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_being_added_is_never_swept() {
    let h = Hub::start("orphans-adding").await;
    let keys = &h.hub.way.keys;
    let add = |label: &str| json!({ "provider": "onepassword", "label": label, "locality": "hub", "schedule": { "every": "manual" }, "scope": { "vaults": ["OrphansAdding"] }, "credential": "ops_added" });
    let go = writer_held(&h).await;
    let queued = h.hub.record.wait_queued_for_tests("adding");
    let asked = sent(&h, Some("adding"), "vault.source_add", add("Added"));
    queued_up(queued).await;
    asked.abort();
    let _ = asked.await;
    let ids = keys.vault_source_ids().unwrap();
    let [id] = ids.as_slice() else { panic!("the premise: its key is kept: {ids:?}") };
    let way = h.hub.way.clone();
    let sweeping = tokio::spawn(async move { way.vault_orphans_swept().await });
    later(500).await;
    assert!(!sweeping.is_finished(), "it waits for the add");
    drop(go);
    sweeping.await.unwrap();
    h.hub.way.vault_source(id).await.expect("added");
    assert_eq!(credential_of(&h, id).as_deref(), Some("ops_added"));

    // Refused, or sent again under one id (each try is another source to the
    // record, so the second is refused): no key of it is left.
    h.owner("vault.source_add", add("two\nlines")).await.expect_err("no such label");
    let once = sent(&h, Some("added-once"), "vault.source_add", add("Once")).await.unwrap().unwrap();
    let again = sent(&h, Some("added-once"), "vault.source_add", add("Once")).await.unwrap();
    assert!(matches!(again, Err(Rejected::IdReused { .. })), "{again:?}");
    let Output::VaultSourceKept { id: other } = once.output else { panic!() };
    let mut both = vec![id.clone(), other];
    both.sort();
    assert_eq!(keys.vault_source_ids().unwrap(), both);
}

/// [`cut_short`], by a hub from before it noted what becomes of the items.
async fn cut_short_unsaid(h: &Hub, id: &str) {
    cut_short(h, id, false).await;
    h.hub.way.keys.note_disposition(id, None).unwrap();
}

/// #85863 M2: an item deleted here, its delete still owed, or gone upstream is
/// never made the owner's own as he keeps a source's items: it goes, and its
/// policy with it, whether he disconnects the source or the next start does
/// the rest of it. Those that are there stay with theirs, one in conflict too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_deleted_already_is_not_kept_with_the_rest() {
    let h = Hub::start("deleted-already").await;
    let keys = &h.hub.way.keys;
    for (vault, how) in [("DeletedAsked", "asked"), ("DeletedNoted", "noted"), ("DeletedUnsaid", "unsaid")] {
        let labels = ["Live", "Conflict", "EditedGone", "Deleted", "GivenUp", "Gone"];
        let (id, names) = synced_vault(&h, vault, &labels).await;
        for name in &names {
            granted(&h, name).await;
        }
        edit(&h, &names[1], "local-edit").await.unwrap();
        edit(&h, &names[2], "local-edit").await.unwrap();
        let salt = open_source(keys, &id).unwrap().salt.clone();
        adapters().onepassword.put_upstream(&salt, in_vault(vault, &format!("{vault}-Conflict"), "Conflict", "upstream-two"));
        for label in ["EditedGone", "Gone"] {
            adapters().onepassword.vault.lock().unwrap().items.remove(&format!("{vault}-{label}")).expect("the premise");
        }
        sync(&h, &id, "pull").await;
        for name in &names[3..5] {
            h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        }
        // Its delete given up on, and found again by a pull since.
        let found = Provenance { sync_state: SyncState::Failed, tombstoned_at: None, ..keys.provenance(&names[4]).unwrap() };
        keys.set_provenance(&names[4], &found).unwrap();
        let stands = |name: &String| (keys.provenance(name).unwrap().sync_state, keys.provenance(name).unwrap().tombstoned(), keys.writeback_of(&id, name).map(|queued| queued.op));
        assert_eq!(stands(&names[1]), (SyncState::Conflict, false, Some("upsert".into())), "the premise");
        assert_eq!(stands(&names[2]), (SyncState::Conflict, false, Some("upsert".into())), "the premise");
        assert_eq!(stands(&names[3]), (SyncState::Pending, true, Some("delete".into())), "the premise");
        assert_eq!(stands(&names[4]), (SyncState::Failed, false, Some("delete".into())), "the premise");
        assert_eq!(stands(&names[5]), (SyncState::Tombstoned, true, None), "the premise");

        match how {
            "asked" => {
                let done = h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
                assert!(matches!(done.output, Output::VaultSourceDeleted { items_dropped: 3, .. }), "{:?}", done.output);
            }
            "noted" => {
                cut_short(&h, &id, true).await;
                // As a hub from before it told these noted it.
                keys.note_disposition(&id, Some(&Disposition::Keep { valueless: vec![] })).unwrap();
                h.hub.way.vault_orphans_swept().await;
            }
            _ => {
                cut_short_unsaid(&h, &id).await;
                h.hub.way.vault_orphans_swept().await;
            }
        }
        nothing_left(&h, &id);
        for name in &names[..3] {
            assert!(keys.secret_kept(name) && keys.provenance(name).is_none(), "{how}: {name} is the owner's own");
            policy_of(&h, name).await;
        }
        for name in &names[3..] {
            assert!(!keys.secret_kept(name), "{how}: {name} came back");
            assert!(!has_policy(&h, name).await, "{how}: {name}");
        }
    }
}

/// One deleted already is told without opening it: locked by the Vault
/// password, it holds up no disconnect, as one that is there does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_item_deleted_already_holds_up_no_disconnect() {
    let h = Hub::start("deleted-locked").await;
    let keys = &h.hub.way.keys;
    let (deleted, deleted_names) = synced_vault(&h, "DeletedLocked", &["Deleted"]).await;
    let (live, live_names) = synced_vault(&h, "LiveLocked", &["Live"]).await;
    h.owner("secret.delete", json!({ "name": deleted_names[0] })).await.unwrap();
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    assert!(keys.vault_sealed(&deleted_names[0]) && keys.vault_sealed(&live_names[0]), "the premise");
    let let_go = |id: &str| {
        let args: Command = serde_json::from_value(json!({ "name": "vault.source_delete", "args": { "id": id, "keep_items": true } })).unwrap();
        let Command::VaultSourceDelete(delete) = args.clone() else { panic!() };
        (Envelope::new(format!("locked-{id}"), h.member.clone(), args), delete)
    };
    let (envelope, delete) = let_go(&live);
    let refused = h.hub.way.vault_source_let_go(envelope, delete, None).await.expect_err("it is not told whether it has a value");
    assert!(refused.to_string().contains(crate::vault_unlock::SETTINGS_LOCKED), "{refused:?}");
    assert!(keys.provenance(&live_names[0]).is_some_and(|prov| prov.source_id == live));
    let (envelope, delete) = let_go(&deleted);
    h.hub.way.vault_source_let_go(envelope, delete, None).await.unwrap();
    nothing_left(&h, &deleted);
    assert!(!keys.secret_kept(&deleted_names[0]));
}

/// #85863 M4: an item its source let go of, deleted by the owner, frees its
/// name only once its policy is gone too: a pull that would take the name
/// waits, and what it keeps there is granted nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_waits_for_the_policy_of_a_kept_item_the_owner_deletes() {
    let h = Hub::start("own-deleted").await;
    let keys = &h.hub.way.keys;
    let (gone, names) = synced_vault(&h, "OwnDeleted", &["One"]).await;
    granted(&h, &names[0]).await;
    h.owner("vault.source_delete", json!({ "id": gone, "keep_items": true })).await.unwrap();
    all_granted(&h, &names).await;
    let new = beside(&h, "OwnDeleted").await;

    let go = writer_held(&h).await;
    // The item gone, and its policy's clearing in the record's queue.
    let queued = h.hub.record.wait_queued_for_tests("own-deleted:policy");
    let deleting = sent(&h, Some("own-deleted"), "secret.delete", json!({ "name": names[0] }));
    queued_up(queued).await;
    let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
    at_the_names(&h, 2).await;
    assert!(!deleting.is_finished() && !pulling.is_finished(), "the premise");
    assert!(!keys.secret_kept(&names[0]) && has_policy(&h, &names[0]).await, "the premise: between the two");
    assert!(keys.synced_items(&new).is_empty(), "it waits");
    drop(go);
    let deleted = deleting.await.unwrap().unwrap();
    assert!(matches!(deleted.output, Output::SecretDeleted { gone: true, .. }), "{:?}", deleted.output);
    pulling.await.unwrap().unwrap();
    assert_eq!(keys.provenance(&names[0]).unwrap().source_id, new, "the premise: it took the name");
    assert!(!has_policy(&h, &names[0]).await);
}

/// The other way round: a name a pull takes as its delete waits is a synced
/// item by then, and is deleted as one: owed to its manager, never let go here
/// alone, to come back with the next pull.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_a_pull_takes_as_its_delete_waits_is_deleted_as_a_synced_item() {
    let h = Hub::start("deleted-pulled").await;
    let keys = &h.hub.way.keys;
    let (gone, names) = synced_vault(&h, "DeletedPulled", &["One"]).await;
    granted(&h, &names[0]).await;
    // Its policy left behind: what the pull is held up at.
    cut_short(&h, &gone, false).await;
    source_let_go(keys, &gone, &names, &Disposition::Drop);
    let new = beside(&h, "DeletedPulled").await;

    let go = writer_held(&h).await;
    let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
    at_the_names(&h, 1).await;
    let deleting = sent(&h, None, "secret.delete", json!({ "name": names[0] }));
    at_the_names(&h, 2).await;
    assert!(!deleting.is_finished() && !pulling.is_finished() && !keys.secret_kept(&names[0]), "the premise");
    drop(go);
    pulling.await.unwrap().unwrap();
    let deleted = deleting.await.unwrap().unwrap();
    assert!(matches!(deleted.output, Output::SecretDeleted { gone: true, .. }), "{:?}", deleted.output);
    let prov = keys.provenance(&names[0]).expect("kept until its manager has it");
    assert_eq!((prov.source_id.as_str(), prov.sync_state, prov.tombstoned()), (new.as_str(), SyncState::Pending, true));
    assert_eq!(keys.writeback_of(&new, &names[0]).map(|queued| queued.op).as_deref(), Some("delete"));
}

/// #85863 M1: an item the owner deletes as the sweep waits, its name taken by
/// another source's pull before the sweep goes on, is that source's: the sweep
/// lets go of what is left of its own alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_taken_by_another_source_as_the_sweep_waits_is_not_swept() {
    let h = Hub::start("swept-reclaimed").await;
    let keys = &h.hub.way.keys;
    let (gone, names) = synced_vault(&h, "SweptReclaimed", &["One", "Two"]).await;
    for name in &names {
        granted(&h, name).await;
    }
    let new = beside(&h, "SweptReclaimed").await;
    cut_short(&h, &gone, false).await;

    // Each waits for the names in turn: the delete, the pull, the sweep.
    let held = names_held(keys, [VaultProvider::OnePassword].into()).await;
    let deleting = sent(&h, None, "secret.delete", json!({ "name": names[0] }));
    at_the_names(&h, 2).await;
    let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
    at_the_names(&h, 3).await;
    let way = h.hub.way.clone();
    let sweeping = tokio::spawn(async move { way.vault_orphans_swept().await });
    at_the_names(&h, 4).await;
    assert!(!deleting.is_finished() && !pulling.is_finished() && !sweeping.is_finished(), "the premise");
    assert!(Running::take(&gone).is_none(), "the premise: the sweep is at it");
    assert_eq!(keys.synced_names(&gone).unwrap(), names, "the premise: all there as it looked");
    drop(held);
    deleting.await.unwrap().unwrap();
    pulling.await.unwrap().unwrap();
    sweeping.await.unwrap();

    nothing_left(&h, &gone);
    assert!(!keys.secret_kept(&names[1]) && !has_policy(&h, &names[1]).await, "what was left of its own");
    let prov = keys.provenance(&names[0]).expect("another's, and not swept");
    assert_eq!((prov.source_id.as_str(), prov.sync_state), (new.as_str(), SyncState::Synced));
    assert!(!has_policy(&h, &names[0]).await);
    assert_eq!(keys.synced_items(&new).len(), 2);
}

/// #85863 M3: where nobody noted what becomes of a source's items, one seen to
/// be fetched live has no value here, and goes with its policy. One the Vault
/// password locks is not seen to be, and is kept as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_fetched_live_is_not_made_the_owners_own_unsaid() {
    let h = Hub::start("unsaid-live").await;
    let keys = &h.hub.way.keys;
    for (vault, locked) in [("UnsaidLive", false), ("UnsaidLiveLocked", true)] {
        let (id, mut names) = synced_vault(&h, vault, &["Real"]).await;
        let live_fetched = format!("1p/{}/live-fetched", vault.to_lowercase());
        let prov = Provenance { source_id: id.clone(), external_id: "live-fetched".into(), ..Default::default() };
        keys.put_synced_secret(&live_fetched, JIT_SEALED, 1, &Typed { kind: SecretKind::Password, ..Default::default() }, &prov).unwrap();
        names.push(live_fetched);
        for name in &names {
            granted(&h, name).await;
        }
        cut_short_unsaid(&h, &id).await;
        if locked {
            let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
            keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
            assert!(names.iter().all(|name| keys.vault_sealed(name)), "the premise");
        }
        h.hub.way.vault_orphans_swept().await;
        nothing_left(&h, &id);
        assert!(keys.secret_kept(&names[0]) && keys.provenance(&names[0]).is_none(), "{vault}: the owner's own");
        policy_of(&h, &names[0]).await;
        assert_eq!((keys.secret_kept(&names[1]), has_policy(&h, &names[1]).await), (locked, locked), "{vault}");
        assert!(keys.provenance(&names[1]).is_none());
    }
}

/// #85866 Minor 1: a sweep whose policies the record refuses, the hub being
/// moved or having, ends there, and goes on to no other source.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_ends_at_the_first_policy_a_move_refuses() {
    let h = Hub::start("sweep-refused").await;
    let keys = &h.hub.way.keys;
    let mut ids = Vec::new();
    for vault in ["SweepRefusedOne", "SweepRefusedTwo"] {
        let (id, names) = synced_vault(&h, vault, &["One"]).await;
        granted(&h, &names[0]).await;
        cut_short(&h, &id, false).await;
        ids.push(id);
    }
    ids.sort();
    let was = vault_now(&h);
    // The second is held, so a sweep that goes on to it waits for it.
    let ends = async |why: &str| {
        let run = Running::take(&ids[1]).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(20), h.hub.way.vault_orphans_swept()).await.expect(why);
        drop(run);
        assert_eq!(vault_now(&h), was, "{why}");
        assert_eq!(h.workspace().await.vault_policies.len(), 2, "{why}");
    };
    h.hub.record.freeze(true).await;
    ends("being copied").await;
    h.hub.record.freeze(false).await;

    let to = scratch("sweep-refused-snapshot").join("hub");
    h.owner("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } })).await.unwrap();
    crate::mobility::export(&h.hub.record, keys, None, &h._dir, &to, &h.member, std::time::Duration::from_secs(5)).await.unwrap();
    assert!(h.hub.record.is_demoted(), "the premise");
    ends("moved").await;
}

/// A sweep with no item to let go asks nothing of the record's writer: its
/// items are the owner's own though the record is busy, with their policies.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_that_lets_no_item_go_writes_nothing_in_the_record() {
    let h = Hub::start("sweep-keeps").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "SweepKeeps", &["One", "Two"]).await;
    for name in &names {
        granted(&h, name).await;
    }
    cut_short_unsaid(&h, &id).await;
    let go = writer_held(&h).await;
    tokio::time::timeout(std::time::Duration::from_secs(20), h.hub.way.vault_orphans_swept()).await.expect("it waits for no write");
    drop(go);
    nothing_left(&h, &id);
    assert!(names.iter().all(|name| keys.provenance(name).is_none()));
    all_granted(&h, &names).await;
}

/// Item `name` of source `id`, deleted here, its delete given up on and the
/// item found again by a pull since: its write-back alone says so.
async fn deleted_and_found_again(h: &Hub, id: &str, name: &str) {
    let keys = &h.hub.way.keys;
    h.owner("secret.delete", json!({ "name": name })).await.unwrap();
    let found = Provenance { sync_state: SyncState::Failed, tombstoned_at: None, ..keys.provenance(name).unwrap() };
    keys.set_provenance(name, &found).unwrap();
    assert_eq!(keys.writeback_of(id, name).map(|queued| queued.op).as_deref(), Some("delete"), "the premise");
}

/// `keys.db`, beside the hub's own connection to it.
fn beside_the_hub(h: &Hub) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    db
}

/// #86032 M2, #86034 M1: a sweep that could not let one item go leaves the
/// write-backs too: the next still knows the owner deleted it, and does not
/// make it his own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_cut_short_forgets_no_delete_still_owed() {
    let h = Hub::start("sweep-partly").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "SweepPartly", &["Deleted", "Live"]).await;
    deleted_and_found_again(&h, &id, &names[0]).await;
    cut_short_unsaid(&h, &id).await;
    let db = beside_the_hub(&h);
    db.execute_batch(&format!("CREATE TRIGGER stuck BEFORE DELETE ON secret WHEN old.name = '{}' BEGIN SELECT RAISE(ABORT, 'stuck'); END;", names[0])).unwrap();

    h.hub.way.vault_orphans_swept().await;
    assert_eq!(keys.synced_names(&id).unwrap(), names[..1], "the premise: it alone is left");
    assert_eq!(keys.writeback_of(&id, &names[0]).map(|queued| queued.op).as_deref(), Some("delete"));

    db.execute_batch("DROP TRIGGER stuck;").unwrap();
    h.hub.way.vault_orphans_swept().await;
    nothing_left(&h, &id);
    assert!(!keys.secret_kept(&names[0]), "it came back");
    assert!(keys.secret_kept(&names[1]) && keys.provenance(&names[1]).is_none(), "the owner's own");
}

/// #86032 M1, #86034 M2: a write-back that cannot be read may be a delete: a
/// disconnect that keeps the items is refused, and the sweep leaves them,
/// until it is read again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writeback_that_cannot_be_read_makes_no_item_the_owners_own() {
    let h = Hub::start("unread-delete").await;
    let keys = &h.hub.way.keys;
    let db = beside_the_hub(&h);
    let reads = |id: &str, reads: bool| {
        let tries = if reads { rusqlite::types::Value::Integer(0) } else { rusqlite::types::Value::Blob(vec![0xff]) };
        assert_eq!(db.execute("UPDATE vault_sync_queue SET attempts = ?2 WHERE source_id = ?1", rusqlite::params![id, tries]).unwrap(), 1);
    };
    for (vault, swept) in [("UnreadAsked", false), ("UnreadSwept", true)] {
        let (id, names) = synced_vault(&h, vault, &["Deleted", "Live"]).await;
        for name in &names {
            granted(&h, name).await;
        }
        deleted_and_found_again(&h, &id, &names[0]).await;
        if swept {
            cut_short_unsaid(&h, &id).await;
        }
        reads(&id, false);
        let was = vault_now(&h);
        if swept {
            h.hub.way.vault_orphans_swept().await;
        } else {
            h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.expect_err("it is not told whether one was deleted");
            h.hub.way.vault_source(&id).await.expect("still connected");
        }
        assert_eq!(vault_now(&h), was, "{vault}");
        assert_eq!(keys.disposition(&id).unwrap(), None, "{vault}");
        all_granted(&h, &names).await;

        reads(&id, true);
        if swept {
            h.hub.way.vault_orphans_swept().await;
        } else {
            h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
        }
        nothing_left(&h, &id);
        assert!(!keys.secret_kept(&names[0]) && !has_policy(&h, &names[0]).await, "{vault}");
        assert!(keys.secret_kept(&names[1]) && keys.provenance(&names[1]).is_none(), "{vault}: the owner's own");
        policy_of(&h, &names[1]).await;
    }
}

/// #86034 M3: one deleted already is not opened to be told it is fetched live
/// as well: it is named once, as deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_deleted_already_is_not_opened_by_the_sweep() {
    let h = Hub::start("deleted-unopened").await;
    let keys = &h.hub.way.keys;
    let names: Vec<String> = ["deleted", "live", "real"].map(|label| format!("1p/unopened/{label}")).into();
    for (name, value) in names.iter().zip([JIT_SEALED, JIT_SEALED, "a-value"]) {
        let prov = Provenance { source_id: "vs_unopened".into(), external_id: name.clone(), tombstoned_at: name.ends_with("deleted").then_some(1), ..Default::default() };
        keys.put_synced_secret(name, value, 1, &Typed { kind: SecretKind::Password, ..Default::default() }, &prov).unwrap();
    }
    let Disposition::Keep { mut valueless } = h.hub.way.orphans_disposition("vs_unopened", &names).unwrap() else { panic!("kept, as nobody said") };
    valueless.sort();
    assert_eq!(valueless, names[..2]);
}

/// #86032 M3: an item deleted here whose delete met a change upstream is the
/// owner's again once he keeps Pill's copy: a push that fails, and a
/// disconnect that keeps the items after it, do not lose it. Where that could
/// not be owed, it stays the conflict it was, never there with its delete
/// still to be sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_item_whose_copy_here_is_kept_is_deleted_no_more() {
    use pill_vault_sync::memory::MEMORY_PUSH_FAILS;
    let h = Hub::start("keep-local").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "KeepLocal", &["Deleted"]).await;
    let name = &names[0];
    granted(&h, name).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    h.owner("secret.delete", json!({ "name": name })).await.unwrap();
    adapters().onepassword.put_upstream(&salt, in_vault("KeepLocal", "KeepLocal-Deleted", "Deleted", "upstream-two"));
    sync(&h, &id, "push").await;
    let stands = || (keys.provenance(name).unwrap().sync_state, keys.provenance(name).unwrap().tombstoned(), keys.writeback_of(&id, name).map(|queued| queued.op));
    let conflict = (SyncState::Conflict, true, Some("delete".to_owned()));
    assert_eq!(stands(), conflict, "the premise");
    set(&h, &id, json!({ MEMORY_PUSH_FAILS: "server_unreachable" })).await;
    let push_local = json!({ "name": name, "resolution": "push_local" });

    let db = beside_the_hub(&h);
    db.execute_batch("CREATE TRIGGER stuck BEFORE UPDATE ON vault_sync_queue BEGIN SELECT RAISE(ABORT, 'stuck'); END;").unwrap();
    h.owner("vault.conflict_resolve", push_local.clone()).await.expect_err("it could not be owed");
    assert_eq!(stands(), conflict, "to be settled still");
    db.execute_batch("DROP TRIGGER stuck; CREATE TRIGGER stuck BEFORE UPDATE ON secret_meta BEGIN SELECT RAISE(ABORT, 'stuck'); END;").unwrap();
    h.owner("vault.conflict_resolve", push_local.clone()).await.expect_err("it could not be told as there again");
    assert_eq!(stands(), conflict, "nor is it owed then: both or neither");
    db.execute_batch("DROP TRIGGER stuck;").unwrap();

    h.owner("vault.conflict_resolve", push_local).await.unwrap();
    let (state, tombstoned, op) = stands();
    assert_eq!((tombstoned, op.as_deref()), (false, Some("upsert")), "{state:?}");
    assert!(matches!(state, SyncState::Pending | SyncState::Failed), "the premise: its push failed: {state:?}");
    assert_eq!(upstream_password("KeepLocal", "Deleted"), "upstream-two", "the premise");

    let done = h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    assert!(matches!(done.output, Output::VaultSourceDeleted { items_dropped: 0, .. }), "{:?}", done.output);
    nothing_left(&h, &id);
    assert!(keys.provenance(name).is_none(), "the owner's own");
    let value = keys.try_secret_raw(name).unwrap().expect("kept").0;
    assert!(value.contains("upstream") && !value.contains("upstream-two"), "Pill's copy");
    policy_of(&h, name).await;
}

/// `name` dropped by the socket's own `secret` verb (`pill-hub secret
/// --drop`), as the owner: whether one was kept, or why it is refused.
fn dropped_on_the_socket(h: &Hub, name: &str) -> tokio::task::JoinHandle<Result<bool, String>> {
    let answer = secret_on_the_socket(h, json!({ "name": name, "drop": true }));
    tokio::spawn(async move {
        let answer = answer.await.unwrap();
        answer["result"]["dropped"].as_bool().ok_or_else(|| answer.to_string())
    })
}

/// `value` put under `name` by the socket's own `secret` verb (`pill-hub
/// secret`), as the owner: its version, or why it is refused.
fn put_on_the_socket(h: &Hub, name: &str, value: &str) -> tokio::task::JoinHandle<Result<u64, String>> {
    let answer = secret_on_the_socket(h, json!({ "name": name, "value": value }));
    tokio::spawn(async move {
        let answer = answer.await.unwrap();
        answer["result"]["version"].as_u64().ok_or_else(|| answer.to_string())
    })
}

/// What the socket answers the owner's `secret` verb with these `args`.
fn secret_on_the_socket(h: &Hub, mut args: Value) -> tokio::task::JoinHandle<Value> {
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
    let Actor::Member { member } = &h.member else { panic!() };
    args["do"] = json!("secret");
    args["as"] = json!({ "kind": "member", "member": member, "key": h.hub.keys.local_key() });
    let path = h.hub.config.socket.clone();
    tokio::spawn(async move {
        let mut line = tokio::io::BufReader::new(crate::vault_unlock::connected_to(&path).await);
        line.get_mut().write_all(format!("{args}\n").as_bytes()).await.unwrap();
        line.get_mut().flush().await.unwrap();
        let mut answer = String::new();
        line.read_line(&mut answer).await.unwrap();
        serde_json::from_str(&answer).unwrap()
    })
}

/// #86032 M4: the socket drops no item a source has, two-way or pull only: it
/// is as it was, nothing owed. One its source let go of goes with its policy,
/// unless the Vault password locks it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_socket_drops_no_item_a_source_has() {
    let h = Hub::start("socket-synced").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "SocketSynced", &["Free", "Locked"]).await;
    for name in &names {
        granted(&h, name).await;
    }
    for direction in ["two_way", "pull_only"] {
        h.owner("vault.source_update", json!({ "id": id, "direction": direction })).await.unwrap();
        let was = vault_now(&h);
        let refused = dropped_on_the_socket(&h, &names[0]).await.unwrap().expect_err("its source has it");
        assert!(refused.contains("synced from a password manager") && refused.contains("or in the password manager"), "{direction}: {refused}");
        assert_eq!(vault_now(&h), was, "{direction}");
        all_granted(&h, &names).await;
    }

    h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    all_granted(&h, &names).await;
    assert_eq!(dropped_on_the_socket(&h, &names[0]).await.unwrap(), Ok(true));
    assert!(!keys.secret_kept(&names[0]) && !has_policy(&h, &names[0]).await);
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    let refused = dropped_on_the_socket(&h, &names[1]).await.unwrap().expect_err("locked");
    assert!(refused.contains("locked by the Vault password"), "{refused}");
    all_granted(&h, &names[1..]).await;
}

/// #86032 M4: as `secret.delete` does, the socket's drop frees a name only
/// once its policy is gone too, a pull that would take it waiting; and a name
/// a pull takes as the drop waits is its source's by then, and refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_and_the_sockets_drop_of_a_name_wait_for_each_other() {
    let h = Hub::start("socket-pulled").await;
    let keys = &h.hub.way.keys;
    let (gone, names) = synced_vault(&h, "SocketPulled", &["One"]).await;
    let name = &names[0];
    granted(&h, name).await;
    h.owner("vault.source_delete", json!({ "id": gone, "keep_items": true })).await.unwrap();
    let new = beside(&h, "SocketPulled").await;

    let go = writer_held(&h).await;
    let dropping = dropped_on_the_socket(&h, name);
    at_the_names(&h, 1).await;
    let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
    at_the_names(&h, 2).await;
    // The drop has the names before it drops the item.
    for _ in 0..500 {
        if !keys.secret_kept(name) {
            break;
        }
        later(20).await;
    }
    assert!(!dropping.is_finished() && !pulling.is_finished(), "the premise");
    assert!(!keys.secret_kept(name) && has_policy(&h, name).await, "the premise: between the two");
    assert!(keys.synced_items(&new).is_empty(), "it waits");
    drop(go);
    assert_eq!(dropping.await.unwrap(), Ok(true));
    pulling.await.unwrap().unwrap();
    assert_eq!(keys.provenance(name).unwrap().source_id, new, "the premise: it took the name");
    assert!(!has_policy(&h, name).await);

    // The other way round: the pull has the names, held up at a policy left
    // behind, as the drop comes.
    let (gone, names) = synced_vault(&h, "SocketTaken", &["One"]).await;
    let name = &names[0];
    granted(&h, name).await;
    cut_short(&h, &gone, false).await;
    source_let_go(keys, &gone, &names, &Disposition::Drop);
    let new = beside(&h, "SocketTaken").await;
    let go = writer_held(&h).await;
    let pulling = sent(&h, None, "vault.source_sync", json!({ "id": new, "mode": "pull" }));
    at_the_names(&h, 1).await;
    let dropping = dropped_on_the_socket(&h, name);
    at_the_names(&h, 2).await;
    assert!(!dropping.is_finished() && !pulling.is_finished() && !keys.secret_kept(name), "the premise");
    drop(go);
    pulling.await.unwrap().unwrap();
    let refused = dropping.await.unwrap().expect_err("a source has it by then");
    assert!(refused.contains("synced from a password manager"), "{refused}");
    let prov = keys.provenance(name).expect("kept");
    assert_eq!((prov.source_id.as_str(), prov.sync_state, prov.tombstoned()), (new.as_str(), SyncState::Synced, false));
}

/// #87083 A: a login deleted here as its manager changed it, whose copy here
/// the owner keeps, is written over the manager's whole: it is as it was at its
/// last sync, and sent as no change it would be told as synced, and the next
/// pull would write the manager's over it. So is one a pull found meanwhile,
/// which is told as deleted no more, though its delete is still owed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_items_copy_pushed_is_what_both_sides_have() {
    let h = Hub::start("push-whole").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "PushWhole", &["Deleted", "Pulled"]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    for (name, label) in names.iter().zip(["Deleted", "Pulled"]) {
        let before = keys.try_secret_raw(name).unwrap().unwrap().0;
        h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        let there = in_vault("PushWhole", &format!("PushWhole-{label}"), label, "upstream-two").with(|i| i.username = "bob@example.com".into());
        adapters().onepassword.put_upstream(&salt, there);
        sync(&h, &id, "push").await;
        if label == "Pulled" {
            sync(&h, &id, "pull").await;
        }
        let prov = keys.provenance(name).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned()), (SyncState::Conflict, label == "Deleted"), "{label}: the premise");
        assert_eq!(keys.writeback_of(&id, name).unwrap().op, "delete", "{label}: the premise");

        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
        let prov = keys.provenance(name).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned()), (SyncState::Synced, false), "{label}: pushed");
        assert!(keys.writeback_of(&id, name).is_none(), "{label}");
        let there = adapters().onepassword.vault.lock().unwrap().items[&format!("PushWhole-{label}")].clone();
        assert_eq!((there.password.as_str(), there.username.as_str()), ("upstream", "alice@example.com"), "{label}: every field");
        for _ in 0..2 {
            sync(&h, &id, "pull").await;
            assert_eq!(keys.try_secret_raw(name).unwrap().unwrap().0, before, "{label}: Pill's copy");
            assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Synced, "{label}");
        }
    }
}

/// An edit made here is still sent field by field as its conflict is settled:
/// what its manager alone changed stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edits_conflict_pushed_sends_what_was_changed_here_alone() {
    let h = Hub::start("push-changed").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "PushChanged", &["Edited"]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    edit(&h, &names[0], "local-edit").await.unwrap();
    adapters().onepassword.put_upstream(&salt, in_vault("PushChanged", "PushChanged-Edited", "Edited", "upstream-two").with(|i| i.notes = Some("theirs".into())));
    sync(&h, &id, "pull").await;
    assert_eq!(keys.provenance(&names[0]).unwrap().sync_state, SyncState::Conflict, "the premise");
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.unwrap();
    let there = adapters().onepassword.vault.lock().unwrap().items["PushChanged-Edited"].clone();
    assert_eq!((there.password.as_str(), there.notes.as_deref()), ("local-edit", Some("theirs")));
}

/// #87083 A: Proton Pass, which takes no password from here, refuses a deleted
/// login's copy as the owner says to push it, never once it is owed. Nor is one
/// whose last sync was never noted taken for unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_items_copy_proton_cannot_take_is_refused_as_it_is_settled() {
    let _one = ONE_AT_A_TIME.lock().await;
    let proton = adapters().proton.clone();
    let h = Hub::start("proton-deleted").await;
    let keys = &h.hub.way.keys;
    let ids = ["straight", "pulled", "unnoted"].map(|one| format!("vDeleted:{one}"));
    let id = synced_proton(&h, "Deleted", ids.iter().map(|id| login(id, &id[9..], "one")).collect()).await;
    let salt = open_source(keys, &id).unwrap().salt;
    for external in &ids {
        let name = &keys.synced_name_of(&id, external).unwrap();
        h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        proton.put_upstream(&salt, login(external, &external[9..], "two").with(|i| i.vault = Some("Deleted".into())));
        sync(&h, &id, "push").await;
        if external.ends_with("pulled") {
            sync(&h, &id, "pull").await;
        }
        if external.ends_with("unnoted") {
            let prov = keys.provenance(name).unwrap();
            keys.set_provenance(name, &Provenance { field_hashes: None, ..prov }).unwrap();
            keys.queue_writeback(&id, name, "upsert", None, 1).unwrap();
        }
        let before = (keys.provenance(name).unwrap(), keys.writeback_of(&id, name));
        assert_eq!((before.0.sync_state, before.1.is_some()), (SyncState::Conflict, true), "{external}: the premise");
        let pushes = proton.vault.lock().unwrap().pushes;
        let refused = unsettled(&h, name, "push_local").await;
        assert!(refused.contains("pass_cli_cannot_update_secret_fields"), "{external}: {refused}");
        assert_eq!((keys.provenance(name).unwrap(), keys.writeback_of(&id, name)), before, "{external}: as it was");
        assert_eq!(proton.vault.lock().unwrap().pushes, pushes, "{external}: nothing sent");
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
        assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains("two"), "{external}: upstream's");
    }
}

/// A login fetched live has no value here to push: said so, its conflict left
/// as it was, and its manager's never written over with blank fields.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_fetched_live_is_never_pushed_over_its_managers() {
    let h = Hub::start("push-live").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "PushLive", &["Live"]).await;
    let name = &names[0];
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let there = |password: &str| adapters().onepassword.put_upstream(&salt, in_vault("PushLive", "PushLive-Live", "Live", password));
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    there("upstream-two");
    sync(&h, &id, "pull").await;
    assert!(crate::vault::is_jit(&keys.try_secret_raw(name).unwrap().unwrap().0), "the premise");
    h.owner("secret.delete", json!({ "name": name })).await.unwrap();
    there("upstream-three");
    sync(&h, &id, "push").await;
    let before = (keys.provenance(name).unwrap(), keys.writeback_of(&id, name));
    assert_eq!(before.0.sync_state, SyncState::Conflict, "the premise");
    let refused = unsettled(&h, name, "push_local").await;
    assert!(refused.contains("fetched live"), "{refused}");
    assert_eq!((keys.provenance(name).unwrap(), keys.writeback_of(&id, name)), before, "as it was");

    // Nor one owed all the same.
    keys.set_provenance(name, &Provenance { sync_state: SyncState::Pending, tombstoned_at: None, ..before.0 }).unwrap();
    keys.queue_writeback(&id, name, "upsert", None, 1).unwrap();
    sync(&h, &id, "push").await;
    let there = adapters().onepassword.vault.lock().unwrap().items["PushLive-Live"].clone();
    assert_eq!((there.password.as_str(), there.username.as_str()), ("upstream-three", "alice@example.com"));
}

/// The managers that fetch live, as a source names each, with their stand-ins.
fn live_managers() -> [(&'static str, VaultProvider, &'static pill_vault_sync::memory::MemoryAdapter); 5] {
    let made = adapters();
    [
        ("onepassword", VaultProvider::OnePassword, &made.onepassword),
        ("bitwarden", VaultProvider::Bitwarden, &made.bitwarden),
        ("dashlane", VaultProvider::Dashlane, &made.dashlane),
        ("keeper", VaultProvider::Keeper, &made.keeper),
        ("proton_pass", VaultProvider::ProtonPass, &made.proton),
    ]
}

/// A login with all three values, one with a password alone, and a TOTP key.
fn valued(vault: &str) -> [ExternalItem; 3] {
    let totp = || Some(format!("otpauth://totp/Whole:alice?secret={SEED}"));
    [
        in_vault(vault, &format!("v{vault}:whole"), "Whole", "whole-secret").with(|i| {
            i.totp_uri = totp();
            i.notes = Some("a private note".into());
        }),
        in_vault(vault, &format!("v{vault}:plain"), "Plain", "plain-secret"),
        in_vault(vault, &format!("v{vault}:code"), "Code", "").with(|i| i.totp_uri = totp()),
    ]
}

/// Each item of source `id`: its name, and whether no value of it is kept.
fn kept_live(keys: &Keys, id: &str, key: Option<&VaultSecretKey>) -> Vec<(String, bool)> {
    keys.synced_items(id).into_iter().map(|(name, _)| (name.clone(), crate::vault::is_jit(&keys.secret_for_upkeep(&name, key).unwrap().unwrap()))).collect()
}

/// A source of `provider` over `vault` alone, mirrored, never synced by itself.
async fn mirrored(h: &Hub, provider: &str, vault: &str, direction: &str) -> String {
    let add = json!({ "provider": provider, "label": vault, "locality": "hub", "direction": direction, "schedule": { "every": "manual" }, "scope": { "vaults": [vault] }, "credential": "a-credential-0123" });
    let Output::VaultSourceKept { id } = h.owner("vault.source_add", add).await.unwrap().output else { panic!() };
    id
}

/// The record's word alone that `id` is fetched live now, as a hub from before
/// its values went with the change left one.
async fn live_unsaid(h: &Hub, id: &str) {
    let update = v::VaultSourceUpdate { id: id.to_owned(), mode: Some(SyncMode::JitMetadata), ..Default::default() };
    h.hub.way.apply_now(Envelope::new(format!("live-{id}"), h.member.clone(), Command::VaultSourceUpdate(update))).await.unwrap();
}

/// A pull of a source changed to live fetch seals over each value it kept,
/// though nothing changed upstream, and though its manager's adapter (or a
/// machine from before this) sent the values all the same; again, it changes
/// nothing. Mirrored again, the values are back.
#[test]
fn a_pull_fetched_live_lets_go_of_each_value_kept_whatever_its_manager_sent() {
    for (name, provider, _) in live_managers() {
        let keys = keys_at(&format!("live-pull-{name}"));
        let mirror = VaultSource { provider, ..source(SyncDirection::PullOnly) };
        let live = VaultSource { mode: SyncMode::JitMetadata, ..mirror.clone() };
        let items = valued("Live").map(|item| item.with(|i| i.external_hash = format!("rev-of-{}", i.external_id)));
        assert_eq!(reconcile(&keys, &mirror, SALT, &items, true, false, 1_000).unwrap().added, 3, "{name}");
        assert!(kept_live(&keys, "vs_test", None).iter().all(|(_, live)| !live), "{name}: the premise");
        let typed = || keys.synced_items("vs_test").into_iter().map(|(name, _)| keys.secret_typed(&name).unwrap()).map(|typed| (typed.kind, typed.label.clone(), typed.meta.as_ref().map(|meta| meta["has_totp"].clone()))).collect::<Vec<_>>();
        let before = typed();
        let done = reconcile(&keys, &live, SALT, &items, true, false, 2_000).unwrap();
        assert_eq!((done.changed, done.unchanged, done.conflicts), (3, 0, 0), "{name}: {done:?}");
        assert!(kept_live(&keys, "vs_test", None).iter().all(|(_, live)| *live), "{name}");
        assert_eq!(typed(), before, "{name}: what is told of each stays");
        let done = reconcile(&keys, &live, SALT, &items, true, false, 3_000).unwrap();
        assert_eq!((done.changed, done.unchanged), (0, 3), "{name}: {done:?}");
        let done = reconcile(&keys, &mirror, SALT, &items, true, false, 4_000).unwrap();
        assert_eq!(done.changed, 3, "{name}: {done:?}");
        assert!(kept_live(&keys, "vs_test", None).iter().all(|(_, live)| !live), "{name}: mirrored again");
    }
}

/// Whatever the fingerprints say: a value is not left where it is fetched live,
/// nor a marker where it is mirrored.
#[test]
fn a_fingerprint_that_matches_leaves_no_value_kept_the_other_way() {
    let keys = keys_at("live-same-hash");
    let mirror = source(SyncDirection::PullOnly);
    let live = VaultSource { mode: SyncMode::JitMetadata, ..mirror.clone() };
    let items = [login("a", "Mail", "one")];
    reconcile(&keys, &mirror, SALT, &items, true, false, 1_000).unwrap();
    let name = keys.synced_name_of("vs_test", "a").unwrap();
    let raw = || keys.try_secret_raw(&name).unwrap().unwrap().0;
    let (value, typed, noted) = (raw(), keys.secret_typed(&name).unwrap(), keys.provenance(&name).unwrap());
    // As a hub from before left it: the marker, its fingerprint the value's.
    keys.put_synced_secret(&name, JIT_SEALED, 1_500, &typed, &noted).unwrap();
    assert_eq!(reconcile(&keys, &mirror, SALT, &items, true, false, 2_000).unwrap().changed, 1);
    assert_eq!(raw(), value);
    // And the other way about.
    reconcile(&keys, &live, SALT, &items, true, false, 3_000).unwrap();
    let noted = keys.provenance(&name).unwrap();
    keys.put_synced_secret(&name, &value, 3_500, &typed, &noted).unwrap();
    assert_eq!(reconcile(&keys, &live, SALT, &items, true, false, 4_000).unwrap().changed, 1);
    assert!(crate::vault::is_jit(&raw()));
}

/// On a hub, of each manager that fetches live: the owner's change to it lets
/// every value go at once, before any pull, one gone upstream included; what
/// is told of each stays, and a pull brings none back. Mirrored again, no edit
/// is taken until its values are here, which the next pull brings.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_changed_to_live_fetch_keeps_no_value_from_then_on() {
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start_with("live-switch", Some("vault_sync_ui,vault_sync_dashlane")).await;
    let keys = &h.hub.way.keys;
    for (provider, _, manager) in live_managers() {
        let vault = format!("Switch{provider}");
        let id = mirrored(&h, provider, &vault, "pull_only").await;
        let salt = open_source(keys, &id).unwrap().salt;
        for item in valued(&vault).into_iter().chain([in_vault(&vault, &format!("v{vault}:gone"), "Gone", "gone-secret")]) {
            manager.put_upstream(&salt, item);
        }
        sync(&h, &id, "pull").await;
        manager.remove_upstream(&format!("v{vault}:gone"));
        sync(&h, &id, "pull").await;
        let items = kept_live(keys, &id, None);
        assert_eq!((items.len(), items.iter().filter(|(_, live)| *live).count()), (4, 0), "{provider}: the premise");
        let told = || items.iter().map(|(name, _)| keys.secret_typed(name).unwrap()).map(|typed| (typed.kind, typed.label, typed.meta)).collect::<Vec<_>>();
        // Its own pulls alone: other tests pull from the same stand-in beside
        // this one. Read before they are compared: a failure that held the
        // stand-in would fail every other test on it.
        let pulls = || manager.vault.lock().unwrap().pulls_by.get(&id).copied();
        let (before, pulled) = (told(), pulls());

        h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
        assert!(kept_live(keys, &id, None).iter().all(|(_, live)| *live), "{provider}: gone with the change");
        assert_eq!(told(), before, "{provider}");
        let since = pulls();
        assert!(pulled.is_some(), "{provider}: the premise");
        assert_eq!(since, pulled, "{provider}: with no pull");

        for _ in 0..2 {
            let ran = sync(&h, &id, "pull").await;
            assert_eq!((ran["error"].is_null(), ran["conflicts"].as_u64()), (true, Some(0)), "{provider}: {ran}");
            assert!(kept_live(keys, &id, None).iter().all(|(_, live)| *live), "{provider}");
        }
        let whole = keys.synced_name_of(&id, &format!("v{vault}:whole")).unwrap();
        h.owner("secret.totp_code", json!({ "name": whole })).await.unwrap_or_else(|why| panic!("{provider}: still fetched when used: {why:?}"));

        h.owner("vault.source_update", json!({ "id": id, "mode": "mirror" })).await.unwrap();
        sync(&h, &id, "pull").await;
        assert!(keys.try_secret_raw(&whole).unwrap().unwrap().0.contains("whole-secret"), "{provider}: mirrored again");
    }
}

/// Mirrored again and not pulled yet, a login has no notes or TOTP key here to
/// be kept beside an edit: it is refused, never blanked upstream.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_mirrored_again_takes_no_edit_before_its_pull() {
    let h = Hub::start("live-mirror-edit").await;
    let (id, names) = synced_vault(&h, "MirrorAgain", &["One"]).await;
    for mode in ["jit_metadata", "mirror"] {
        h.owner("vault.source_update", json!({ "id": id, "mode": mode })).await.unwrap();
    }
    let refused = edit(&h, &names[0], "mine").await.expect_err("no value here yet");
    assert!(format!("{refused:?}").contains("sync 1Password first"), "{refused:?}");
    assert!(owed(&h, &id).is_empty());
    sync(&h, &id, "pull").await;
    edit(&h, &names[0], "mine").await.expect("its value is here");
}

/// One changed to live fetch by a hub from before this lets its values go at
/// its next run, though its manager does not answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn values_left_by_an_earlier_change_to_live_fetch_go_though_no_pull_does() {
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("live-left").await;
    let keys = &h.hub.way.keys;
    let id = synced_proton(&h, "LiveLeft", valued("LiveLeft").into()).await;
    live_unsaid(&h, &id).await;
    assert!(kept_live(keys, &id, None).iter().all(|(_, live)| !live), "the premise");
    adapters().proton.vault.lock().unwrap().fail_with = Some(vs::SyncError::Provider("down".into()));
    let ran = h.owner("vault.source_sync", json!({ "id": id, "mode": "pull" })).await;
    adapters().proton.vault.lock().unwrap().fail_with = None;
    assert!(ran.is_err() || !serde_json::to_value(&ran.unwrap().output).unwrap()["error"].is_null(), "the premise: no pull");
    let kept = kept_live(keys, &id, None);
    assert!(kept.len() == 3 && kept.iter().all(|(_, live)| *live), "{kept:?}");
}

/// A change made here and not sent yet is no copy of its manager's: it stays
/// through the change to live fetch, is sent with no conflict made of it, and
/// goes then. One in conflict goes once the owner settles it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edit_owed_as_its_source_is_fetched_live_is_sent_and_then_let_go() {
    let h = Hub::start("live-owed").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveOwed", &["Owed", "Settled", "Still"]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    edit(&h, &names[1], "mine").await.unwrap();
    adapters().onepassword.put_upstream(&salt, in_vault("LiveOwed", "LiveOwed-Settled", "Settled", "theirs"));
    // Told by every run until the owner settles it, mirrored or not.
    for _ in 0..2 {
        assert_eq!(sync(&h, &id, "pull").await["conflicts"], 1, "the premise");
    }
    edit(&h, &names[0], "local-edit").await.unwrap();
    let state = |name: &str| keys.provenance(name).unwrap().sync_state;
    let live = |name: &str| crate::vault::is_jit(&keys.try_secret_raw(name).unwrap().unwrap().0);
    assert_eq!((state(&names[0]), state(&names[1])), (SyncState::Pending, SyncState::Conflict), "the premise");

    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert_eq!([live(&names[0]), live(&names[1]), live(&names[2])], [false, false, true]);
    sync(&h, &id, "pull").await;
    assert_eq!((state(&names[0]), live(&names[0])), (SyncState::Pending, false), "a pull alone makes no conflict of it");
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["pushed"].as_u64(), ran["conflicts"].as_u64()), (Some(1), Some(1)), "the standing one alone: {ran}");
    assert_eq!(there_now("LiveOwed-Owed").password, "local-edit");
    assert_eq!((state(&names[0]), live(&names[0])), (SyncState::Synced, true), "sent, it goes");

    assert_eq!((state(&names[1]), live(&names[1])), (SyncState::Conflict, false), "the owner's to settle");
    h.owner("vault.conflict_resolve", json!({ "name": names[1], "resolution": "keep_upstream" })).await.unwrap();
    assert_eq!((state(&names[1]), live(&names[1])), (SyncState::Synced, true));
    assert_eq!(there_now("LiveOwed-Settled").password, "theirs");
}

/// Locked by the Vault password, a value is let go all the same, once the owner
/// unlocks Settings to make the change: sealing over it opens nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_value_is_let_go_as_its_source_is_fetched_live() {
    let h = Hub::start("live-locked").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveLocked", &["One", "Two"]).await;
    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    assert!(names.iter().all(|name| keys.vault_sealed(name)), "the premise");
    assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| !live), "the premise");
    let refused = h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.expect_err("locked");
    assert_eq!(refused, Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED));
    assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| !live), "refused, it lets nothing go");
    let unlocked = serde_json::to_value(h.owner("vault.settings_unlock", json!({ "password": "a vault password" })).await.unwrap().output).unwrap();
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata", "settings_token": unlocked["settings_token"] })).await.unwrap();
    assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| *live));
    assert!(names.iter().all(|name| keys.vault_sealed(name)), "still under the Vault password");
}

/// A run asked for before the change, and begun after it, goes by the source as
/// it is now: it seals no value again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_begun_on_the_source_as_it_was_brings_no_value_back() {
    let h = Hub::start("live-stale-run").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "LiveStale", &["One"]).await;
    let was = h.hub.way.vault_source(&id).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert_eq!(was.mode, SyncMode::Mirror, "the premise");
    h.hub.way.run_source(&was, v::SyncRunMode::Pull, Asked::Owner { allow_mass: false }, None).await;
    assert!(kept_live(keys, &id, None).iter().all(|(_, live)| *live));
}

/// How each item of source `id` stands, and whether no value of it is kept.
fn stands_live(h: &Hub, id: &str, names: &[String]) -> Vec<(SyncState, bool)> {
    let live: std::collections::HashMap<_, _> = kept_live(&h.hub.way.keys, id, None).into_iter().collect();
    names.iter().map(|name| (h.hub.way.keys.provenance(name).unwrap().sync_state, live[name])).collect()
}

/// Sets `id` up by the record's word alone, as a hub from before this left it.
async fn unsaid(h: &Hub, update: v::VaultSourceUpdate) {
    let id = format!("unsaid-{}", crate::keys::random_hex(4).unwrap());
    h.hub.way.apply_now(Envelope::new(id, h.member.clone(), Command::VaultSourceUpdate(update))).await.unwrap();
}

/// Each of `names` as it is sealed now.
fn seals(h: &Hub, names: &[String]) -> Vec<Vec<u8>> {
    names.iter().map(|name| h.hub.way.keys.sealed_row(name).unwrap()).collect()
}

/// Which of `seals` are in `keys.db` or its journal still.
fn seals_left(h: &Hub, seals: &[Vec<u8>]) -> Vec<bool> {
    let db = h.hub.config.keys_path();
    let files: Vec<Vec<u8>> = [db.clone(), db.with_extension("db-wal")].iter().map(|file| std::fs::read(file).unwrap_or_default()).collect();
    seals.iter().map(|seal| files.iter().any(|file| file.windows(48).any(|w| w == &seal[..48]))).collect()
}

/// Pull only and fetched live, what a source owed is never sent: an edit, one
/// given up on and a delete are each in conflict at once, whichever was changed
/// first and with no pull, and stay so at each pull. A delete keeps no value,
/// and an edit's goes as the owner keeps upstream's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_source_pull_only_and_fetched_live_owes_is_the_owners_to_settle() {
    use SyncState::{Conflict, Synced};
    let h = Hub::start("live-pull-only").await;
    let keys = &h.hub.way.keys;
    let both = json!({ "direction": "pull_only", "mode": "jit_metadata" });
    for (case, changes) in [("together", vec![both]), ("direction first", vec![json!({ "direction": "pull_only" }), json!({ "mode": "jit_metadata" })]), ("mode first", vec![json!({ "mode": "jit_metadata" }), json!({ "direction": "pull_only" })])] {
        let (id, names) = synced_vault(&h, &format!("LivePullOnly {case}"), &["Edited", "Failed", "Deleted", "Other"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        edit(&h, &names[1], "local-edit").await.unwrap();
        keys.set_provenance(&names[1], &Provenance { sync_state: SyncState::Failed, ..keys.provenance(&names[1]).unwrap() }).unwrap();
        h.owner("secret.delete", json!({ "name": names[2] })).await.unwrap();
        let sent = batches_of(&id);
        for mut change in changes {
            change["id"] = json!(id);
            h.owner("vault.source_update", change).await.unwrap();
        }
        let settles = [(Conflict, false), (Conflict, false), (Conflict, true), (Synced, true)];
        assert_eq!(stands_live(&h, &id, &names), settles, "{case}: with no pull");
        assert_eq!(status(&h, &id).await.conflict_count, 3, "{case}");
        for _ in 0..2 {
            assert_eq!(sync(&h, &id, "both").await["conflicts"], 3, "{case}");
            assert_eq!(stands_live(&h, &id, &names), settles, "{case}: pulled");
        }
        for name in &names[..3] {
            h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap_or_else(|why| panic!("{case}: {name}: {why:?}"));
        }
        assert_eq!(stands_live(&h, &id, &names), [(Synced, true); 4], "{case}: settled");
        assert!(names.iter().all(|name| !keys.provenance(name).unwrap().tombstoned()), "{case}: there again, as upstream has it");
        assert_eq!((owed(&h, &id).len(), batches_of(&id)), (0, sent), "{case}: nothing sent");
    }

    // Deleted once it was fetched live: the fingerprint matches upstream's, and
    // it is no less in conflict for that.
    let (id, names) = synced_vault(&h, "LivePullOnly after", &["Deleted"]).await;
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    sync(&h, &id, "pull").await;
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    h.owner("vault.source_update", json!({ "id": id, "direction": "pull_only" })).await.unwrap();
    for _ in 0..2 {
        sync(&h, &id, "pull").await;
        assert_eq!(stands_live(&h, &id, &names), [(Conflict, true)]);
    }
    h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "keep_upstream" })).await.unwrap();
    assert_eq!(stands_live(&h, &id, &names), [(Synced, true)]);
}

/// Fetched live from a manager that writes nothing back any more (`bws`), what
/// was owed is let go, and its value with it, as the source is changed: no run
/// is waited for, which a manual source may never have.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_owed_where_nothing_is_written_back_goes_with_its_value() {
    use pill_vault_sync::memory::MEMORY_MODE;
    let h = Hub::start("live-no-more").await;
    for case in ["set up so", "so before"] {
        let (id, names) = synced_vault(&h, &format!("LiveNoMore {case}"), &["Edited", "Deleted", "Other"]).await;
        edit(&h, &names[0], "local-edit").await.unwrap();
        h.owner("secret.delete", json!({ "name": names[1] })).await.unwrap();
        let mut change = json!({ "id": id, "mode": "jit_metadata" });
        if case == "so before" {
            writes_back_no_more(&h, &id).await;
        } else {
            change["direction"] = json!("pull_only");
            change["settings"] = json!({ MEMORY_MODE: "read_only" });
        }
        let sent = batches_of(&id);
        h.owner("vault.source_update", change).await.unwrap();
        assert_eq!(stands_live(&h, &id, &names), [(SyncState::Synced, true); 3], "{case}");
        assert!(owed(&h, &id).is_empty(), "{case}");
        assert_eq!(batches_of(&id), sent, "{case}: nothing sent");
    }
}

/// The owner keeps upstream's of a login fetched live: its value goes as it is
/// settled, whether it is gone upstream or the pull that follows cannot run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn upstreams_kept_of_a_login_fetched_live_leaves_no_value() {
    let h = Hub::start("live-keep").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveKeep", &["Gone", "Changed"]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    for name in &names {
        edit(&h, name, "local-edit").await.unwrap();
    }
    let edits = seals(&h, &names);
    adapters().onepassword.remove_upstream("LiveKeep-Gone");
    adapters().onepassword.put_upstream(&salt, in_vault("LiveKeep", "LiveKeep-Changed", "Changed", "theirs"));
    sync(&h, &id, "pull").await;
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert_eq!(stands_live(&h, &id, &names), [(SyncState::Conflict, false); 2], "the premise");
    assert_eq!(seals_left(&h, &edits), [true, true], "the premise: what is kept is found");
    let keep = |name: &str| json!({ "name": name, "resolution": "keep_upstream" });
    h.owner("vault.conflict_resolve", keep(&names[0])).await.unwrap();
    assert_eq!(stands_live(&h, &id, &names), [(SyncState::Tombstoned, true), (SyncState::Conflict, false)]);
    assert_eq!(seals_left(&h, &edits), [false, true], "nor in the file");
    // With no key of its source's, no pull runs.
    keys.drop_secret(&v::source_secret_name(&id)).unwrap();
    h.owner("vault.conflict_resolve", keep(&names[1])).await.unwrap();
    assert_eq!(stands_live(&h, &id, &names)[1], (SyncState::Synced, true));
    assert_eq!(seals_left(&h, &edits), [false, false]);
}

/// A save that waited as its source was changed to live fetch is refused for
/// it, though an edit made before is kept still: no value is kept anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_that_waited_as_its_source_was_fetched_live_is_refused() {
    let h = Hub::start("live-save-race").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveSaveRace", &["Pending", "Conflict", "Synced"]).await;
    for (name, state) in [(&names[0], SyncState::Pending), (&names[1], SyncState::Conflict)] {
        edit(&h, name, "first-edit").await.unwrap();
        keys.set_provenance(name, &Provenance { sync_state: state, ..keys.provenance(name).unwrap() }).unwrap();
    }
    let was = seals(&h, &names);
    let running = Running::take(&id).expect("no run of it");
    let saves: Vec<_> = names.iter().map(|name| sent(&h, None, "secret.save", edited(name, "too late"))).collect();
    later(400).await;
    assert!(saves.iter().all(|save| !save.is_finished()), "the premise: each waits for the run");
    live_unsaid(&h, &id).await;
    drop(running);
    for save in saves {
        let refused = format!("{:?}", save.await.unwrap().expect_err("fetched live by then"));
        assert!(refused.contains("is fetched live from 1Password"), "{refused}");
    }
    assert_eq!(seals(&h, &names), was, "nothing kept anew");
}

/// What a hub from before this kept of a source fetched live goes at a tick,
/// though the source never runs: one paused, one halted, one synced only when
/// asked, and those the Vault password locks. Once: the next tick seals
/// nothing again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tick_lets_go_of_the_values_of_a_source_that_never_runs() {
    let h = Hub::start("live-tick").await;
    let keys = &h.hub.way.keys;
    let mut sources = Vec::new();
    for case in ["manual", "paused", "halted", "pull only"] {
        let (id, names) = synced_vault(&h, &format!("LiveTick {case}"), &["One", "Edited"]).await;
        edit(&h, &names[1], "local-edit").await.unwrap();
        unsaid(&h, v::VaultSourceUpdate { id: id.clone(), mode: Some(SyncMode::JitMetadata), paused: (case == "paused").then_some(true), direction: (case == "pull only").then_some(SyncDirection::PullOnly), ..Default::default() }).await;
        if case == "halted" {
            seed(&h, &id, |status| status.halted = true).await;
        }
        // Tried out, its edit is owed still as the tick looks.
        keys.writeback_gave_up(&id, &names[1], "memory_refused", WRITEBACK_TRIES_MOST).unwrap();
        sources.push((case, id, names));
    }
    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    let look = |id: &str, key: Option<&VaultSecretKey>| kept_live(keys, id, key).into_iter().map(|(_, live)| live).collect::<Vec<_>>();
    assert!(sources.iter().all(|(_, id, _)| look(id, None) == [false, false]), "the premise");
    let values = seals(&h, &sources.iter().map(|(_, _, names)| names[0].clone()).collect::<Vec<_>>());
    h.hub.way.vault_sync_tick().await;
    for (case, id, names) in &sources {
        assert!(crate::vault::is_jit(&keys.try_secret_raw(&names[0]).unwrap().unwrap().0), "{case}");
        let state = if *case == "pull only" { SyncState::Conflict } else { SyncState::Pending };
        assert_eq!(stands_live(&h, id, names)[1], (state, false), "{case}: an edit is no copy of its manager's");
    }
    assert!(seals_left(&h, &values).iter().all(|left| !left), "nor in the file");

    let (id, names) = synced_vault(&h, "LiveTick locked", &["One", "Two"]).await;
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    live_unsaid(&h, &id).await;
    assert_eq!(look(&id, Some(&key)), [false, false], "the premise");
    h.hub.way.vault_sync_tick().await;
    assert_eq!(look(&id, Some(&key)), [true, true], "sealed over, unopened");
    sync(&h, &id, "pull").await;
    let all: Vec<String> = sources.iter().flat_map(|(_, _, names)| names.clone()).chain(names).collect();
    let once = seals(&h, &all);
    h.hub.way.vault_sync_tick().await;
    sync(&h, &id, "pull").await;
    h.hub.way.vault_sync_tick().await;
    assert_eq!(seals(&h, &all), once, "once");

    // Mirrored since, a value is kept again: what was noted is over.
    unsaid(&h, v::VaultSourceUpdate { id: id.clone(), mode: Some(SyncMode::Mirror), ..Default::default() }).await;
    sync(&h, &id, "pull").await;
    assert_eq!(look(&id, Some(&key)), [false, false], "the premise");
    unsaid(&h, v::VaultSourceUpdate { id: id.clone(), mode: Some(SyncMode::JitMetadata), ..Default::default() }).await;
    h.hub.way.vault_sync_tick().await;
    assert_eq!(look(&id, Some(&key)), [true, true]);
}

/// Of a value let go nothing is left in `keys.db` or its journal, however it
/// went: with the change, sent, deleted here, or gone upstream.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_let_go_is_in_the_file_no_more() {
    let h = Hub::start("live-scrub").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveScrub", &["Other", "Sent", "Sent too", "Deleted", "Gone"]).await;
    let pulled = seals(&h, &names);
    for name in &names[1..] {
        edit(&h, name, "local-edit").await.unwrap();
    }
    let edits = seals(&h, &names[1..]);
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert!(seals_left(&h, &pulled).iter().all(|left| !left), "with the change");
    assert!(seals_left(&h, &edits).iter().all(|left| *left), "the premise: an edit owed is kept");
    h.owner("secret.delete", json!({ "name": names[3] })).await.unwrap();
    assert_eq!(seals_left(&h, &edits), [true, true, false, true], "deleted here");
    // What it owed is lost: gone upstream, nothing of it is to be settled.
    keys.writeback_done(&id, &names[4]).unwrap();
    adapters().onepassword.remove_upstream("LiveScrub-Gone");
    sync(&h, &id, "pull").await;
    assert_eq!(keys.provenance(&names[4]).unwrap().sync_state, SyncState::Tombstoned, "the premise");
    assert_eq!(seals_left(&h, &edits), [true, true, false, false], "gone upstream");
    assert_eq!(sync(&h, &id, "push").await["pushed"], 3);
    assert_eq!(there_now("LiveScrub-Sent").password, "local-edit");
    assert_eq!(seals_left(&h, &edits), [false; 4], "sent");
}

/// Which of `seals` are in a copy of `keys.db` an update made.
fn seals_in_backups(h: &Hub, seals: &[Vec<u8>]) -> Vec<bool> {
    let backups = h.hub.config.keys_path().with_file_name("backups");
    let files: Vec<Vec<u8>> = std::fs::read_dir(backups).unwrap().flatten().filter(|dir| dir.path().is_dir()).flat_map(|dir| std::fs::read_dir(dir.path()).unwrap().flatten()).map(|file| std::fs::read(file.path()).unwrap()).collect();
    seals.iter().map(|seal| files.iter().any(|file| file.windows(48).any(|w| w == &seal[..48]))).collect()
}

/// What the owner deletes, fetches live from now on or disconnects is in no
/// copy an update made before by the time he is answered, and the rest is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_let_go_is_in_no_backup_any_more() {
    let h = Hub::start("backups-let-go").await;
    let keys = &h.hub.way.keys;
    let (live, live_names) = synced_vault(&h, "BackupsLive", &["One"]).await;
    let (dropped, dropped_names) = synced_vault(&h, "BackupsDropped", &["Two"]).await;
    for name in ["team-key", "kept-key"] {
        h.owner("secret.save", json!({ "name": name, "kind": "api_key", "value": format!("{name}-0123456789") })).await.unwrap();
    }
    let names = ["team-key".to_owned(), live_names[0].clone(), dropped_names[0].clone(), "kept-key".to_owned()];
    let (seals, credential) = (seals(&h, &names), keys.sealed_row(&v::source_secret_name(&dropped)).unwrap());
    let data = h.hub.config.keys_path().parent().unwrap().to_path_buf();
    for version in ["0.2.0", "0.3.0"] {
        pill_watchdog::snapshot(&data, version).unwrap();
    }
    assert_eq!(seals_in_backups(&h, &seals), [true; 4], "the premise");

    h.owner("secret.delete", json!({ "name": "team-key" })).await.unwrap();
    assert_eq!(seals_in_backups(&h, &seals), [false, true, true, true]);
    assert_eq!(seals_left(&h, &seals[..1]), [false], "nor in the file's free pages or journal");
    h.owner("vault.source_update", json!({ "id": live, "mode": "jit_metadata" })).await.unwrap();
    assert_eq!(seals_in_backups(&h, &seals), [false, false, true, true]);
    assert!(seals_in_backups(&h, std::slice::from_ref(&credential))[0], "the premise");
    h.owner("vault.source_delete", json!({ "id": dropped })).await.unwrap();
    assert_eq!(seals_in_backups(&h, &seals), [false, false, false, true]);
    assert_eq!(seals_in_backups(&h, &[credential]), [false], "nor its source's key");
    assert!(keys.gone_names().is_empty());

    // Let go with nobody asking (past its grace, by another command), a tick
    // does it.
    keys.drop_secret("kept-key").unwrap();
    h.hub.way.vault_sync_tick().await;
    assert_eq!(seals_in_backups(&h, &seals), [false; 4]);
}

/// A login deleted here stays in the file and the copies until its password
/// manager has taken the delete, or is disconnected: then it goes, and the
/// items kept as the owner's own stay, each where it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_its_manager_is_still_to_delete_stays_in_the_backups_until_it_has() {
    let h = Hub::start("backups-owed").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "BackupsOwed", &["Sent", "Owed", "Kept"]).await;
    let (seals, credential) = (seals(&h, &names), keys.sealed_row(&v::source_secret_name(&id)).unwrap());
    let data = h.hub.config.keys_path().parent().unwrap().to_path_buf();
    pill_watchdog::snapshot(&data, "0.2.0").unwrap();
    assert!(seals_in_backups(&h, &seals) == [true; 3] && seals_in_backups(&h, std::slice::from_ref(&credential)) == [true], "the premise");

    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    assert!(keys.provenance(&names[0]).unwrap().tombstoned() && seals_in_backups(&h, &seals) == [true; 3] && seals_left(&h, &seals) == [true; 3], "its manager has it still");
    assert_eq!(sync(&h, &id, "push").await["pushed"], 1);
    h.hub.way.vault_sync_tick().await;
    assert_eq!((seals_in_backups(&h, &seals), seals_left(&h, &seals)), (vec![false, true, true], vec![false, true, true]));

    h.owner("secret.delete", json!({ "name": names[1] })).await.unwrap();
    h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    assert_eq!((seals_in_backups(&h, &seals), seals_left(&h, &seals)), (vec![false, false, true], vec![false, false, true]));
    assert_eq!(seals_in_backups(&h, &[credential]), [false], "nor its source's key");
    assert!(keys.secret_kept(&names[2]) && keys.gone_names().is_empty());
}

/// Another program reading `keys.db` as a value is let go keeps it in the
/// journal: the source is noted as having some left there until the file is
/// scrubbed, which a tick does when that program has ended, however it went.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scrub_another_program_held_up_is_done_by_a_tick_once_it_ends() {
    let h = Hub::start("live-held-up").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveHeldUp", &["Other", "Sent", "Deleted", "Settled"]).await;
    let pulled = seals(&h, &names[..1]);
    for name in &names[1..] {
        edit(&h, name, "local-edit").await.unwrap();
        // Tried out, no tick sends it.
        keys.writeback_gave_up(&id, name, "memory_refused", WRITEBACK_TRIES_MOST).unwrap();
    }
    let edits = seals(&h, &names[1..]);
    let other = beside_the_hub(&h);
    let reads = || other.execute_batch("BEGIN; SELECT count(*) FROM secret;").unwrap();
    let ends = || other.execute_batch("COMMIT").unwrap();

    // Sealed over and noted so, and whether the file is owed a scrub still.
    let noted = || (keys.holds_no_value(&id), keys.left_in_file(&id));
    let (held_up, clean) = ((true, true), (true, false));
    reads();
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert_eq!(stands_live(&h, &id, &names)[0], (SyncState::Synced, true), "sealed over all the same");
    for _ in 0..2 {
        assert_eq!((seals_left(&h, &pulled), noted()), (vec![true], held_up), "in the journal still, and noted as left there");
        h.hub.way.vault_sync_tick().await;
    }
    ends();
    h.hub.way.vault_sync_tick().await;
    assert_eq!((seals_left(&h, &pulled), noted()), (vec![false], clean));

    // Noted since, and let go by a delete, a push or the owner's settling.
    let provenance = keys.provenance(&names[3]).unwrap();
    keys.set_provenance(&names[3], &Provenance { sync_state: SyncState::Conflict, ..provenance }).unwrap();
    for (n, case) in [(1, "deleted"), (0, "sent"), (2, "settled")] {
        assert_eq!((seals_left(&h, &edits[n..=n]), noted()), (vec![true], clean), "{case}: the premise");
        reads();
        match case {
            "sent" => assert_eq!(sync(&h, &id, "push").await["pushed"], 1),
            "deleted" => drop(h.owner("secret.delete", json!({ "name": names[2] })).await.unwrap()),
            _ => drop(h.owner("vault.conflict_resolve", json!({ "name": names[3], "resolution": "keep_upstream" })).await.unwrap()),
        }
        assert_eq!((seals_left(&h, &edits[n..=n]), noted()), (vec![true], held_up), "{case}: held up");
        ends();
        h.hub.way.vault_sync_tick().await;
        assert_eq!((seals_left(&h, &edits[n..=n]), noted()), (vec![false], clean), "{case}");
    }
}

/// While another program holds that scrub up, each tick tries the scrub alone:
/// logins the Vault password locks, which do not say what they are, are sealed
/// over once, and no unlock of theirs is ended each minute.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scrub_held_up_seals_no_locked_login_again() {
    let h = Hub::start("live-held-locked").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveHeldLocked", &["One", "Two"]).await;
    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    let values = seals(&h, &names);
    let other = beside_the_hub(&h);
    other.execute_batch("BEGIN; SELECT count(*) FROM secret;").unwrap();
    live_unsaid(&h, &id).await;
    h.hub.way.vault_sync_tick().await;
    assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| *live), "sealed over all the same");
    let once = seals(&h, &names);
    for _ in 0..2 {
        assert_eq!((seals_left(&h, &values), keys.left_in_file(&id)), (vec![true; 2], true), "the premise: held up");
        h.hub.way.vault_sync_tick().await;
        assert_eq!(seals(&h, &names), once, "sealed over once");
    }
    other.execute_batch("COMMIT").unwrap();
    h.hub.way.vault_sync_tick().await;
    assert_eq!((seals_left(&h, &values), keys.left_in_file(&id), keys.holds_no_value(&id)), (vec![false; 2], false, true));
    assert_eq!(seals(&h, &names), once, "nor by the scrub that is done");
}

/// Going back to Mirror waits for no sync under way, and is not told as failed
/// once the record has it. What such a run noted of the source since does not
/// keep its values once it is fetched live again, locked as they are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn going_back_to_mirror_waits_for_no_sync() {
    let h = Hub::start("live-back-at-once").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "LiveBack", &["One"]).await;
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert!(keys.holds_no_value(&id), "the premise");
    let running = Running::take(&id).unwrap();
    let back = h.owner("vault.source_update", json!({ "id": id, "mode": "mirror" }));
    tokio::time::timeout(std::time::Duration::from_secs(60), back).await.expect("at once").unwrap();
    assert_eq!((h.hub.way.vault_source(&id).await.unwrap().mode, keys.holds_no_value(&id)), (SyncMode::Mirror, false));
    drop(running);
    sync(&h, &id, "pull").await;

    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| !live), "the premise: mirrored again");
    keys.note_holds_no_value(&id, &BTreeSet::new()).unwrap();
    // With no key at hand: nothing opens to say it is a value, and only the
    // source being looked through again has it go.
    let change = async |said: &str, mode: SyncMode| {
        let update = v::VaultSourceUpdate { id: id.clone(), mode: Some(mode), ..Default::default() };
        h.hub.way.vault_source_changed(Envelope::new(said, h.member.clone(), Command::VaultSourceUpdate(update.clone())), update, None, None).await.unwrap()
    };
    change("live-again", SyncMode::JitMetadata).await;
    assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| *live));
    assert!(keys.holds_no_value(&id));

    // Told again once it is fetched live since, going back changes nothing.
    assert!(!change("back", SyncMode::Mirror).await.replayed && !keys.holds_no_value(&id), "the premise");
    change("live-once-more", SyncMode::JitMetadata).await;
    assert!(keys.holds_no_value(&id), "the premise");
    assert!(change("back", SyncMode::Mirror).await.replayed, "the premise");
    assert_eq!((h.hub.way.vault_source(&id).await.unwrap().mode, keys.holds_no_value(&id)), (SyncMode::JitMetadata, true));
}

/// Going back to Mirror with a new direction in one change: the source is the
/// record's, and looked through again, while a sync is under way. Its items
/// alone wait for that, and follow the direction once it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn going_back_to_mirror_with_a_direction_waits_for_its_items_alone() {
    let h = Hub::start("live-back-direction").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveBackDirection", &["One"]).await;
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    assert!(keys.holds_no_value(&id) && !keys.provenance(&names[0]).unwrap().read_only, "the premise");
    let running = Running::take(&id).unwrap();
    let back = sent(&h, None, "vault.source_update", json!({ "id": id, "mode": "mirror", "direction": "pull_only" }));
    let at_once = async {
        while keys.holds_no_value(&id) {
            later(20).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), at_once).await.expect("before the run ends");
    let source = h.hub.way.vault_source(&id).await.unwrap();
    assert_eq!((source.mode, source.direction), (SyncMode::Mirror, SyncDirection::PullOnly));
    later(250).await;
    assert!(!back.is_finished() && !keys.provenance(&names[0]).unwrap().read_only, "its items wait for the run");
    // As such a run may note of it, by the source as it was.
    keys.note_holds_no_value(&id, &BTreeSet::new()).unwrap();
    drop(running);
    back.await.unwrap().unwrap();
    assert!(keys.provenance(&names[0]).unwrap().read_only && !keys.holds_no_value(&id));
}

/// Deleted here while only its password changed in the manager: fetched live,
/// its fingerprint does not tell, and no pull has the delete sent over the
/// change. In conflict, or given up on before the change, it is the owner's to
/// settle: back as it is there, and deleted again only as they say so then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_fetched_live_is_never_sent_over_a_password_changed_there() {
    let h = Hub::start("live-delete-changed").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "LiveChanged", &[]).await;
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let of = |label: &str, password: &str| in_vault("LiveChanged", &format!("LiveChanged-{label}"), label, password);

    let conflicted = deleted_in_conflict(&h, &id, of("Conflicted", "one"), of("Conflicted", "two")).await;

    adapters().onepassword.put_upstream(&salt, of("Given up", "one"));
    sync(&h, &id, "pull").await;
    let given_up = keys.synced_name_of(&id, "LiveChanged-Given up").unwrap();
    h.owner("secret.delete", json!({ "name": given_up })).await.unwrap();
    keys.writeback_gave_up(&id, &given_up, "memory_refused", WRITEBACK_TRIES_MOST).unwrap();
    sync(&h, &id, "pull").await;
    assert_eq!(keys.provenance(&given_up).unwrap().sync_state, SyncState::Failed, "the premise");
    adapters().onepassword.put_upstream(&salt, of("Given up", "two"));

    for mode in ["pull", "push", "both", "both"] {
        sync(&h, &id, mode).await;
        let prov = keys.provenance(&conflicted).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned()), (SyncState::Conflict, true), "{mode}");
        for label in ["Conflicted", "Given up"] {
            assert_eq!(there_now(&format!("LiveChanged-{label}")).password, "two", "{mode}: {label}");
        }
    }
    let prov = keys.provenance(&given_up).unwrap();
    assert_eq!((prov.sync_state, prov.tombstoned()), (SyncState::Conflict, true));

    for name in [&conflicted, &given_up] {
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
        let prov = keys.provenance(name).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned()), (SyncState::Synced, false), "{name}");
    }
    h.owner("secret.delete", json!({ "name": conflicted })).await.unwrap();
    sync(&h, &id, "push").await;
    let there = |label: &str| adapters().onepassword.vault.lock().unwrap().items.contains_key(&format!("LiveChanged-{label}"));
    assert_eq!((there("Conflicted"), there("Given up")), (false, true), "as the owner said of each");
    assert!(!keys.secret_kept(&conflicted) && !keys.provenance(&given_up).unwrap().tombstoned());
}

/// Deleted here, and its source then pull only and fetched live: found there
/// still at each pull, a login is used by no thread it was given to, mirrored
/// again or not, until the owner keeps upstream's. Gone there too, it stays so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_deleted_here_is_used_by_no_one_until_the_owner_settles_it() {
    let h = Hub::start("live-deleted").await;
    let keys = &h.hub.way.keys;
    let Output::Created { row: project } = h.owner("project.create", json!({ "name": "Trips" })).await.unwrap().output else { panic!() };
    let Output::Created { row: thread } = h.owner("thread.create", json!({ "project": project.id, "title": "Log in" })).await.unwrap().output else { panic!() };
    let agent = Actor::Thread { thread: pill_proto::ThreadId::parse(&thread.id).unwrap() };
    let (id, _) = synced_vault(&h, "LiveDeleted", &[]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let externals = ["LiveDeleted-Kept", "LiveDeleted-Gone"];
    for external in externals {
        adapters().onepassword.put_upstream(&salt, in_vault("LiveDeleted", external, &external[12..], "one").with(|i| i.totp_uri = Some(format!("otpauth://totp/One:alice?secret={SEED}"))));
    }
    sync(&h, &id, "pull").await;
    let names = externals.map(|external| keys.synced_name_of(&id, external).unwrap());
    let code = |name: &str| h.send(&agent, "secret.totp_code", json!({ "name": name }));
    for name in &names {
        h.owner("secret.set_policy", json!({ "secret": name, "projects": { project.id.as_str(): { "mode": "blanket" } } })).await.unwrap();
        code(name).await.expect("the premise: given to the thread");
        h.owner("secret.delete", json!({ "name": name })).await.unwrap();
        code(name).await.expect_err("the premise: deleted");
    }
    let stands = |name: &str| (keys.provenance(name).unwrap().sync_state, keys.provenance(name).unwrap().tombstoned());

    for change in [json!({ "direction": "pull_only", "mode": "jit_metadata" }), json!({ "direction": "two_way" }), json!({ "mode": "mirror" }), json!({ "direction": "pull_only", "mode": "jit_metadata" })] {
        let mut update = change.clone();
        update["id"] = json!(id);
        h.owner("vault.source_update", update).await.unwrap();
        for _ in 0..2 {
            sync(&h, &id, "pull").await;
            for name in &names {
                assert_eq!(stands(name), (SyncState::Conflict, true), "{change}");
                code(name).await.expect_err("deleted, and not settled");
                assert!(has_policy(&h, name).await, "{change}: it is not for want of a grant");
            }
        }
    }
    let keep = |name: &str| json!({ "name": name, "resolution": "keep_upstream" });
    h.owner("vault.conflict_resolve", keep(&names[0])).await.unwrap();
    assert_eq!(stands(&names[0]), (SyncState::Synced, false));
    code(&names[0]).await.expect("the owner has it again");

    adapters().onepassword.remove_upstream(externals[1]);
    sync(&h, &id, "pull").await;
    assert_eq!((stands(&names[1]), keys.provenance(&names[1]).unwrap().external_hash), ((SyncState::Conflict, true), None), "told as gone there");
    h.owner("vault.conflict_resolve", keep(&names[1])).await.unwrap();
    assert_eq!(stands(&names[1]), (SyncState::Tombstoned, true));
    code(&names[1]).await.expect_err("gone there and here");

    // Two-way, and mirrored again with the Vault password on: a pull on its
    // schedule opens nothing, so it does not see that no value is here.
    let (id, _) = synced_vault(&h, "LockedDeleted", &[]).await;
    h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let externals = ["LockedDeleted-Conflicted", "LockedDeleted-Given up"];
    let there = |external: &str, password: &str| in_vault("LockedDeleted", external, &external[14..], password).with(|i| i.totp_uri = Some(format!("otpauth://totp/One:alice?secret={SEED}")));
    for external in externals {
        adapters().onepassword.put_upstream(&salt, there(external, "one"));
    }
    sync(&h, &id, "pull").await;
    let names = externals.map(|external| keys.synced_name_of(&id, external).unwrap());
    for name in &names {
        h.owner("secret.set_policy", json!({ "secret": name, "projects": { project.id.as_str(): { "mode": "blanket" } } })).await.unwrap();
        code(name).await.expect("the premise: given to the thread");
    }
    h.owner("secret.delete", json!({ "name": names[0] })).await.unwrap();
    adapters().onepassword.put_upstream(&salt, there(externals[0], "two"));
    sync(&h, &id, "push").await;
    h.owner("secret.delete", json!({ "name": names[1] })).await.unwrap();
    keys.writeback_gave_up(&id, &names[1], "memory_refused", WRITEBACK_TRIES_MOST).unwrap();
    sync(&h, &id, "pull").await;
    assert_eq!([stands(&names[0]), stands(&names[1])], [(SyncState::Conflict, true), (SyncState::Failed, true)], "the premise");
    // Mirrored all along, its delete given up on: locked, it stays so too.
    let (mirrored, mail) = synced_vault(&h, "LockedMirror", &["Mail"]).await;
    h.owner("secret.delete", json!({ "name": mail[0] })).await.unwrap();
    keys.writeback_gave_up(&mirrored, &mail[0], "memory_refused", WRITEBACK_TRIES_MOST).unwrap();

    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    unsaid(&h, v::VaultSourceUpdate { id: id.clone(), mode: Some(SyncMode::Mirror), ..Default::default() }).await;
    assert!(names.iter().chain(&mail).all(|name| keys.secret_for_upkeep(name, None).is_err()), "the premise: locked");
    for _ in 0..2 {
        for id in [&id, &mirrored] {
            let source = h.hub.way.vault_source(id).await.unwrap();
            let report = h.hub.way.run_source(&source, v::SyncRunMode::Pull, Asked::Schedule, None).await;
            assert_eq!(report.error, None);
        }
        assert!(names.iter().all(|name| keys.provenance(name).unwrap().tombstoned()), "{:?}", names.each_ref().map(|name| stands(name)));
        assert_eq!(stands(&mail[0]), (SyncState::Failed, true));
    }
    keys.vault_lock_disable(&keys.vault_lock_row().unwrap().unwrap(), &key, 2).unwrap();
    for name in &names {
        code(name).await.expect_err("deleted, and not settled");
        assert!(has_policy(&h, name).await, "it is not for want of a grant");
        h.owner("vault.conflict_resolve", keep(name)).await.unwrap();
        assert_eq!(stands(name), (SyncState::Synced, false));
    }
    assert_eq!(sync(&h, &mirrored, "push").await["pushed"], 1, "sent still on the owner's own sync");
}

/// Deleted here and in conflict over it, its source pull only since: upstream
/// back as it was, it is the owner's to settle still, and never owed again to
/// a source that sends nothing.
#[test]
fn a_delete_in_conflict_is_never_owed_again_by_a_source_pull_only() {
    let keys = keys_at("delete-pull-only");
    let src = source(SyncDirection::PullOnly);
    let there = [login("a", "Mail", "one")];
    reconcile(&keys, &src, SALT, &there, true, false, 1_000).unwrap();
    let name = keys.synced_name_of("vs_test", "a").unwrap();
    keys.set_provenance(&name, &Provenance { sync_state: SyncState::Conflict, tombstoned_at: Some(1_500), ..keys.provenance(&name).unwrap() }).unwrap();
    keys.queue_writeback("vs_test", &name, "delete", None, 1_500).unwrap();
    for synced_hash in [keys.provenance(&name).unwrap().synced_hash, None] {
        keys.set_provenance(&name, &Provenance { synced_hash, ..keys.provenance(&name).unwrap() }).unwrap();
        reconcile(&keys, &src, SALT, &there, true, false, 2_000).unwrap();
        let prov = keys.provenance(&name).unwrap();
        assert_eq!((prov.sync_state, prov.tombstoned_at), (SyncState::Conflict, Some(1_500)));
        assert!(keys.writeback_of("vs_test", &name).is_some());
    }
}

/// What is let go of once it is gone upstream, and what is taken to be there
/// still, differ by one alone: an edit made here that met a delete there.
#[test]
fn what_may_go_and_what_is_there_still_differ_by_an_edit_met_by_a_delete() {
    use SyncState::{Conflict, Failed, Pending, Synced, Tombstoned};
    for (sync_state, deleted, there, goes, still) in [
        (Synced, false, true, true, true),
        (Pending, false, true, true, true),
        (Failed, false, true, true, true),
        (Conflict, false, true, true, true),
        (Conflict, false, false, true, false),
        (Conflict, true, true, true, true),
        (Conflict, true, false, false, false),
        (Pending, true, true, false, false),
        (Failed, true, true, false, false),
        (Tombstoned, true, true, false, false),
    ] {
        let prov = Provenance { sync_state, tombstoned_at: deleted.then_some(1_000), external_hash: there.then(|| "rev".to_owned()), ..Default::default() };
        assert_eq!((may_go(&prov), there_still(&prov)), (goes, still), "{prov:?}");
    }
}

/// Deleted here and in conflict over it, and its owner's to settle still once
/// upstream is back as it was: what they compare is what is there now, never
/// what was there as the conflict was told, nor nothing once it was gone.
#[test]
fn a_conflict_kept_as_upstream_goes_back_shows_what_is_there_now() {
    let keys = keys_at("conflict-shown-now");
    let (mirror, pull_only) = (source(SyncDirection::TwoWay), source(SyncDirection::PullOnly));
    let live = VaultSource { mode: SyncMode::JitMetadata, ..mirror.clone() };
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    for (case, src) in [("pull only", &pull_only), ("live", &live), ("locked", &mirror)] {
        let pull = |items: &[ExternalItem], now: Millis| reconcile(&keys, src, SALT, items, true, true, now).unwrap();
        let was = login(case, "Mail", "one");
        let renamed = login(case, "Renamed", "one").with(|i| i.username = "bob@example.com".into());
        pull(std::slice::from_ref(&was), 1_000);
        let name = keys.synced_name_of("vs_test", case).unwrap();
        keys.set_provenance(&name, &Provenance { sync_state: SyncState::Conflict, tombstoned_at: Some(1_500), ..keys.provenance(&name).unwrap() }).unwrap();
        keys.queue_writeback("vs_test", &name, "delete", None, 1_500).unwrap();
        if case == "locked" {
            keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
        }
        let shown = || {
            let prov = keys.provenance(&name).unwrap();
            assert_eq!((prov.sync_state, prov.tombstoned_at), (SyncState::Conflict, Some(1_500)), "{case}");
            prov.upstream_meta
        };
        pull(std::slice::from_ref(&renamed), 2_000);
        assert_eq!(shown(), upstream_meta_of(&renamed), "{case}: the premise");
        pull(std::slice::from_ref(&was), 3_000);
        assert_eq!(shown(), upstream_meta_of(&was), "{case}: back");
        pull(&[], 4_000);
        assert_eq!(shown(), None, "{case}: the premise, gone there");
        pull(std::slice::from_ref(&was), 5_000);
        assert_eq!(shown(), upstream_meta_of(&was), "{case}: there again");
    }
}

/// Mirrored again, a source may keep values, though its pulls bring none: one
/// whose only login was in conflict keeps the owner's copy once it is pushed.
/// Fetched live once more, that goes too, locked by the Vault password or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_mirrored_again_is_looked_through_once_it_is_fetched_live() {
    let h = Hub::start("live-and-back").await;
    let keys = &h.hub.way.keys;
    let live = |id: &str| v::VaultSourceUpdate { id: id.to_owned(), mode: Some(SyncMode::JitMetadata), ..Default::default() };
    for said in [true, false] {
        let (id, names) = synced_vault(&h, &format!("LiveAndBack {said}"), &["Edited"]).await;
        let salt = open_source(keys, &id).unwrap().salt.clone();
        edit(&h, &names[0], "mine").await.unwrap();
        let vault = format!("LiveAndBack {said}");
        adapters().onepassword.put_upstream(&salt, in_vault(&vault, &format!("{vault}-Edited"), "Edited", "theirs"));
        sync(&h, &id, "pull").await;
        h.owner("vault.source_update", json!({ "id": id, "mode": "jit_metadata" })).await.unwrap();
        assert_eq!((stands_live(&h, &id, &names), keys.holds_no_value(&id)), (vec![(SyncState::Conflict, false)], true), "the premise");
        if said {
            h.owner("vault.source_update", json!({ "id": id, "mode": "mirror" })).await.unwrap();
            assert!(!keys.holds_no_value(&id), "with the change");
        } else {
            unsaid(&h, v::VaultSourceUpdate { id: id.clone(), mode: Some(SyncMode::Mirror), ..Default::default() }).await;
        }
        h.owner("vault.conflict_resolve", json!({ "name": names[0], "resolution": "push_local" })).await.unwrap();
        assert_eq!((stands_live(&h, &id, &names), keys.holds_no_value(&id)), (vec![(SyncState::Synced, false)], false), "{said}: kept");

        let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
        keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
        unsaid(&h, live(&id)).await;
        h.hub.way.vault_sync_tick().await;
        assert!(kept_live(keys, &id, Some(&key)).iter().all(|(_, live)| *live), "{said}: locked, it goes all the same");
        keys.vault_lock_disable(&keys.vault_lock_row().unwrap().unwrap(), &key, 2).unwrap();
    }
}

/// A login whose source is not read as the values of it go is no reason to take
/// the source as holding none: once it is read, a tick lets its value go too.
/// Meanwhile the rest, locked by the Vault password, are sealed over once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_not_read_as_the_values_go_is_let_go_once_it_is() {
    let h = Hub::start("live-unread").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveUnread", &["One", "Unread"]).await;
    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    provenance_reads(&h, &names[1], false);
    live_unsaid(&h, &id).await;
    let is_live = |name: &str| crate::vault::is_jit(&keys.secret_for_upkeep(name, Some(&key)).unwrap().unwrap());
    h.hub.way.vault_sync_tick().await;
    assert_eq!((is_live(&names[0]), is_live(&names[1]), keys.holds_no_value(&id)), (true, false, false));
    let once = seals(&h, &names);
    h.hub.way.vault_sync_tick().await;
    assert_eq!(seals(&h, &names), once, "sealed over once");

    provenance_reads(&h, &names[1], true);
    h.hub.way.vault_sync_tick().await;
    assert_eq!((is_live(&names[0]), is_live(&names[1]), keys.holds_no_value(&id)), (true, true, true));
    assert_eq!(seals_left(&h, &once[1..]), [false], "nor in the file");
}

/// A value a pull itself seals over, as no pass before it did, is told of: the
/// file is scrubbed for it, and not for a marker sealed over a marker.
#[test]
fn a_pull_tells_of_a_value_it_sealed_over() {
    let keys = keys_at("live-told");
    let mirror = source(SyncDirection::PullOnly);
    let live = VaultSource { mode: SyncMode::JitMetadata, ..mirror.clone() };
    let pull = |source: &VaultSource, label: &str, now: Millis| reconcile(&keys, source, SALT, &[login("a", label, "one")], true, false, now).unwrap();
    assert!(!pull(&mirror, "Mail", 1_000).let_go && !pull(&mirror, "Mail two", 2_000).let_go, "a value over a value");
    assert!(pull(&live, "Mail two", 3_000).let_go);
    let renamed = pull(&live, "Mail three", 4_000);
    assert_eq!((renamed.changed, renamed.let_go), (1, false));
}

/// A password that reads as what stands for one fetched live is no change both
/// sides made: it is not settled with its value left here.
#[test]
fn a_password_that_reads_as_the_stand_in_is_not_taken_for_upstreams() {
    let keys = keys_at("live-stand-in");
    let mirror = source(SyncDirection::TwoWay);
    let live = VaultSource { mode: SyncMode::JitMetadata, ..mirror.clone() };
    reconcile(&keys, &mirror, SALT, &[login("a", "Mail", "one")], true, false, 1_000).unwrap();
    let name = keys.synced_name_of("vs_test", "a").unwrap();
    let stand_in = normalize(&login("a", "Mail", vs::JIT_PLACEHOLDER)).unwrap();
    keys.put_synced_secret(&name, &stand_in.sealed, 1_500, &stand_in.typed, &Provenance { sync_state: SyncState::Pending, ..keys.provenance(&name).unwrap() }).unwrap();
    keys.queue_writeback("vs_test", &name, "upsert", None, 1_500).unwrap();
    let done = reconcile(&keys, &live, SALT, &[login("a", "Mail", "two")], true, false, 2_000).unwrap();
    assert_eq!((done.conflicts, done.unchanged), (1, 0), "{done:?}");
    assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Conflict);
}

/// The values go though whoever asked for the change has gone by the time the
/// record has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_to_live_fetch_nobody_waits_for_lets_the_values_go() {
    let h = Hub::start("live-dropped").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveDropped", &["One"]).await;
    let copying = keys.vault_rekey.write().await;
    let asked = sent(&h, None, "vault.source_update", json!({ "id": id, "mode": "jit_metadata" }));
    for _ in 0..500 {
        if h.hub.way.vault_source(&id).await.unwrap().mode == SyncMode::JitMetadata {
            break;
        }
        later(20).await;
    }
    assert!(!asked.is_finished(), "the premise: the record has it, and its items wait");
    asked.abort();
    assert!(asked.await.is_err_and(|err| err.is_cancelled()), "the premise");
    drop(copying);
    for _ in 0..500 {
        if stands_live(&h, &id, &names) == [(SyncState::Synced, true)] {
            return;
        }
        later(20).await;
    }
    panic!("its value is kept still");
}

/// A change to live fetch the hub's move kept from its items is done by a tick
/// once the move is called off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_to_live_fetch_as_the_hub_moves_is_finished_by_a_tick() {
    let h = Hub::start("live-move").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveMove", &["One"]).await;
    let copying = keys.vault_rekey.write().await;
    let asked = sent(&h, None, "vault.source_update", json!({ "id": id, "mode": "jit_metadata" }));
    for _ in 0..500 {
        if h.hub.way.vault_source(&id).await.unwrap().mode == SyncMode::JitMetadata {
            break;
        }
        later(20).await;
    }
    later(300).await;
    h.hub.record.freeze(true).await;
    drop(copying);
    asked.await.unwrap().expect("the record's already");
    h.hub.way.vault_sync_tick().await;
    assert_eq!(stands_live(&h, &id, &names), [(SyncState::Synced, false)], "nothing written as it moves");
    h.hub.record.freeze(false).await;
    h.hub.way.vault_sync_tick().await;
    assert_eq!(stands_live(&h, &id, &names), [(SyncState::Synced, true)]);
}

/// A run whose source the record has no more as it begins goes by nothing it
/// was before: its manager is not asked, and no value is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_of_a_source_not_read_again_does_not_run() {
    let h = Hub::start("live-not-read").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "LiveNotRead", &["One"]).await;
    let was = h.hub.way.vault_source(&id).await.unwrap();
    let key = keys.try_secret_raw(&v::source_secret_name(&id)).unwrap().unwrap().0;
    h.owner("vault.source_delete", json!({ "id": id })).await.unwrap();
    // Its key there still, as of one not read for a moment.
    keys.put_secret(&v::source_secret_name(&id), &key, 1).unwrap();
    let report = h.hub.way.run_source(&was, v::SyncRunMode::Both, Asked::Owner { allow_mass: false }, None).await;
    assert_eq!((report.error.as_deref(), report.reconciled.pulled), (Some("source_key_missing"), 0));
    assert!(!keys.secret_kept(&names[0]));
}

/// What `onepassword` has of `external_id` now.
fn there_now(external_id: &str) -> ExternalItem {
    adapters().onepassword.vault.lock().unwrap().items[external_id].clone()
}

/// `was`, pulled, then deleted here while its manager changed it to `then`: a
/// conflict. The name it is kept under.
async fn deleted_in_conflict(h: &Hub, id: &str, was: ExternalItem, then: ExternalItem) -> String {
    let keys = &h.hub.way.keys;
    let salt = open_source(keys, id).unwrap().salt.clone();
    let external = was.external_id.clone();
    adapters().onepassword.put_upstream(&salt, was);
    sync(h, id, "pull").await;
    let name = keys.synced_name_of(id, &external).unwrap();
    h.owner("secret.delete", json!({ "name": name })).await.unwrap();
    adapters().onepassword.put_upstream(&salt, then);
    sync(h, id, "push").await;
    let prov = keys.provenance(&name).unwrap();
    assert_eq!((prov.sync_state, keys.writeback_of(id, &name).unwrap().op.as_str()), (SyncState::Conflict, "delete"), "{external}: the premise");
    name
}

const KEY_URI: &str = "otpauth://totp/One:alice?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=One";

/// #88102 P1-1: a TOTP key alone keeps no username, website or note, and is
/// sealed in a form of Pill's own. Its copy pushed over its manager's writes
/// the key, as the URI any app reads, and blanks nothing beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_code_key_alone_pushed_is_a_uri_and_blanks_nothing_beside_it() {
    let h = Hub::start("push-key").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "PushKey", &[]).await;
    let was = in_vault("PushKey", "PushKey-One", "One", "").with(|i| {
        i.kind = SecretKind::Totp;
        i.totp_uri = Some(KEY_URI.into());
        i.notes = Some("recovery one".into());
    });
    let then = was.clone().with(|i| {
        i.notes = Some("recovery two".into());
        i.totp_uri = Some(KEY_URI.replace("JBSW", "KRSX"));
    });
    let name = deleted_in_conflict(&h, &id, was, then).await;
    let (before, typed) = (keys.try_secret_raw(&name).unwrap().unwrap().0, keys.secret_typed(&name).unwrap());
    assert_eq!(typed.kind, SecretKind::Totp, "the premise");
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
    for pulled in [false, true, true] {
        if pulled {
            sync(&h, &id, "pull").await;
        }
        let there = there_now("PushKey-One");
        let uri = there.totp_uri.clone().unwrap();
        assert!(uri.starts_with("otpauth://totp/One:alice?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&"), "{uri}");
        assert_eq!(*crate::vault::parse(SecretKind::Totp, &uri, None, &[]).unwrap().value, before, "the same key");
        assert_eq!((there.username.as_str(), there.urls.len(), there.notes.as_deref()), ("alice@example.com", 1, Some("recovery two")));
        assert_eq!(keys.try_secret_raw(&name).unwrap().unwrap().0, before, "Pill's copy");
        assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Synced);
    }
}

/// #88102 P1-1: one gone upstream meanwhile is made again there with the key
/// as a URI too, never as it is sealed here, and is the same item after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_code_key_alone_made_again_upstream_is_a_uri() {
    let h = Hub::start("remake-key").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "RemakeKey", &[]).await;
    let was = in_vault("RemakeKey", "RemakeKey-One", "One", "").with(|i| {
        i.kind = SecretKind::Totp;
        i.totp_uri = Some(KEY_URI.into());
    });
    let name = deleted_in_conflict(&h, &id, was.clone(), was.with(|i| i.totp_uri = Some(KEY_URI.replace("JBSW", "KRSX")))).await;
    let before = keys.try_secret_raw(&name).unwrap().unwrap().0;
    sync(&h, &id, "pull").await;
    adapters().onepassword.remove_upstream("RemakeKey-One");
    sync(&h, &id, "pull").await;
    let prov = keys.provenance(&name).unwrap();
    assert_eq!((prov.sync_state, prov.external_hash), (SyncState::Conflict, None), "the premise");
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
    let made = keys.provenance(&name).unwrap().external_id;
    assert_ne!(made, "RemakeKey-One");
    let uri = there_now(&made).totp_uri.clone().unwrap();
    assert!(uri.starts_with("otpauth://totp/"), "{uri}");
    sync(&h, &id, "pull").await;
    let prov = keys.provenance(&name).unwrap();
    assert_eq!((prov.sync_state, prov.external_id.as_str()), (SyncState::Synced, made.as_str()));
    assert_eq!(keys.try_secret_raw(&name).unwrap().unwrap().0, before);
}

/// #88102 P1-2, P2-1: a login's copy pushed whole leaves alone what Pill has
/// no whole copy of: a code key it cannot read, a key and a note added
/// upstream since, and a label, a note and websites a pull cut. What it does
/// have is written, and the next pull brings the rest in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_items_copy_pushed_erases_nothing_pill_has_no_whole_copy_of() {
    let h = Hub::start("push-held").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "PushHeld", &[]).await;
    let item = |label: &str, password: &str| in_vault("PushHeld", &format!("PushHeld-{}", &label[..4]), label, password);
    let steam = |i: &mut ExternalItem| i.totp_uri = Some("steam://JBSWY3DPEHPK3PXP".into());
    let added = |i: &mut ExternalItem| {
        i.totp_uri = Some(KEY_URI.into());
        i.notes = Some("added there".into());
    };
    let long = format!("Long {}", "label ".repeat(30));
    let cut = |i: &mut ExternalItem| {
        i.notes = Some("\u{20ac}".repeat(9_000));
        i.urls = (0..40).map(|n| format!("https://{n}.example.com/")).collect();
    };
    let cases = [
        (item("Steam", "one").with(steam), item("Steam", "two").with(steam)),
        (item("Added", "one"), item("Added", "two").with(added)),
        (item(&long, "one").with(cut), item(&long, "two").with(cut)),
    ];
    for (was, then) in cases {
        let (external, theirs) = (was.external_id.clone(), then.clone());
        let name = deleted_in_conflict(&h, &id, was, then).await;
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
        for _ in 0..2 {
            let there = there_now(&external);
            assert_eq!(there.password, "one", "{external}: what Pill has is written");
            assert_eq!((&there.totp_uri, &there.notes, &there.label, &there.urls), (&theirs.totp_uri, &theirs.notes, &theirs.label, &theirs.urls), "{external}: the rest as it was");
            sync(&h, &id, "pull").await;
            assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Synced, "{external}");
            let here = keys.try_secret_raw(&name).unwrap().unwrap().0;
            assert!(here.contains(r#""password":"one""#), "{external}");
            assert_eq!(here.contains("added there"), external.ends_with("Adde"), "{external}: what was added there is here too");
        }
    }
}

/// #88440: a copy pushed whole renames nothing upstream whose name reads as
/// Pill's here: one with no title, or with joiners in it, which the owner was
/// shown no difference in. One named otherwise there is still given Pill's
/// name, told anew where upstream renames it as the push is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_pushed_whole_renames_nothing_that_reads_the_same_here() {
    let h = Hub::start("push-named").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "PushNamed", &[]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let item = |external: &str, label: &str, password: &str| in_vault("PushNamed", external, label, password);
    let persian = "\u{646}\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}";
    let cases = [("blank", "", "", ""), ("joined", persian, persian, persian), ("padded", "Padded", " Padded\u{200b}", " Padded\u{200b}"), ("renamed", "Mine", "Theirs", "Mine")];
    for (n, was, then, after) in cases {
        let external = format!("PushNamed-{n}");
        let name = deleted_in_conflict(&h, &id, item(&external, was, "one"), item(&external, then, "two")).await;
        let here = keys.secret_typed(&name).unwrap().label.unwrap();
        h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
        for _ in 0..2 {
            let there = there_now(&external);
            assert_eq!((there.label.as_str(), there.password.as_str()), (after, "one"), "{n}");
            sync(&h, &id, "pull").await;
            assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Synced, "{n}");
            assert_eq!(keys.secret_typed(&name).unwrap().label.unwrap(), here, "{n}: as it was here");
        }
    }

    // Owed with its name left out, then renamed upstream before it is sent:
    // in conflict again, and settled so once more, it is given Pill's.
    let external = "PushNamed-again";
    let name = deleted_in_conflict(&h, &id, item(external, "Again\u{200b}", "one"), item(external, "Again\u{200b}", "two")).await;
    let prov = keys.provenance(&name).unwrap();
    let local = item(external, "Again", "one");
    let noted = noted_as_whole(&salt, &local, &prov);
    assert!(noted.is_some() && !all_noted(noted.as_deref()), "the premise");
    let owed = Provenance { sync_state: SyncState::Pending, tombstoned_at: None, field_hashes: noted, ..prov };
    assert!(!as_sent(&salt, local, &owed).unwrap().1.contains(&v::ItemField::Label), "left out");
    assert!(keys.owe_upsert_as(&name, &owed, 1).unwrap());
    adapters().onepassword.put_upstream(&salt, item(external, "Theirs", "three"));
    sync(&h, &id, "push").await;
    assert_eq!(keys.provenance(&name).unwrap().sync_state, SyncState::Conflict, "the premise");
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
    let there = there_now(external);
    assert_eq!((there.label.as_str(), there.password.as_str()), ("Again", "one"));
}

/// #88102 P2-2: an edit undone before its conflict is settled has nothing
/// changed since its last sync, and is sent whole all the same: sent as no
/// change, the next pull would write its manager's over it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edit_undone_before_its_conflict_is_pushed_is_what_both_sides_have() {
    let _one = ONE_AT_A_TIME.lock().await;
    let h = Hub::start("push-undone").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "PushUndone", &["Undone"]).await;
    let name = &names[0];
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let before = keys.try_secret_raw(name).unwrap().unwrap().0;
    edit(&h, name, "local-edit").await.unwrap();
    adapters().onepassword.put_upstream(&salt, in_vault("PushUndone", "PushUndone-Undone", "Undone", "upstream-two").with(|i| i.notes = Some("theirs".into())));
    sync(&h, &id, "pull").await;
    save(&h, name, "Undone", value_with("upstream", &["https://undone.com/login"])).await.unwrap();
    let prov = keys.provenance(name).unwrap();
    assert_eq!((prov.sync_state, keys.writeback_of(&id, name).unwrap().op.as_str()), (SyncState::Conflict, "upsert"), "the premise");
    assert_eq!(keys.try_secret_raw(name).unwrap().unwrap().0, before, "the premise: undone");
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
    for _ in 0..2 {
        let there = there_now("PushUndone-Undone");
        assert_eq!((there.password.as_str(), there.notes.as_deref()), ("upstream", Some("theirs")));
        sync(&h, &id, "pull").await;
        assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains(r#""password":"upstream""#));
        assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Synced);
    }

    // Proton Pass, which takes no password from here, is asked of the same:
    // refused as it is settled, never sent as no change and lost.
    let id = synced_proton(&h, "Undone", vec![login("vUndone:one", "Renamed", "one")]).await;
    let salt = open_source(keys, &id).unwrap().salt;
    let name = &keys.synced_name_of(&id, "vUndone:one").unwrap();
    let value = || value_with("one", &["https://renamed.com/login"]);
    save(&h, name, "Another", value()).await.unwrap();
    adapters().proton.put_upstream(&salt, login("vUndone:one", "Renamed", "two").with(|i| i.vault = Some("Undone".into())));
    sync(&h, &id, "pull").await;
    save(&h, name, "Renamed", value()).await.unwrap();
    let before = (keys.provenance(name).unwrap(), keys.writeback_of(&id, name));
    assert_eq!(before.0.sync_state, SyncState::Conflict, "the premise");
    let refused = unsettled(&h, name, "push_local").await;
    assert!(refused.contains("pass_cli_cannot_update_secret_fields"), "{refused}");
    assert_eq!((keys.provenance(name).unwrap(), keys.writeback_of(&id, name)), before, "as it was");
}

/// #87895 M1: one the Vault password locks is not owed unread, with nothing
/// asked of it: refused as locked, its conflict as it was. Unlocked, it goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_items_conflict_is_not_pushed_unread() {
    let h = Hub::start("push-locked").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "PushLocked", &[]).await;
    let item = |password: &str| in_vault("PushLocked", "PushLocked-One", "One", password);
    let name = deleted_in_conflict(&h, &id, item("one"), item("two")).await;
    let (lock, key, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    assert!(keys.vault_sealed(&name), "the premise");
    let before = (keys.provenance(&name).unwrap(), keys.writeback_of(&id, &name));
    let push = || serde_json::from_value::<v::VaultConflictResolve>(json!({ "name": name, "resolution": "push_local" })).unwrap();
    let refused = h.hub.way.vault_conflict_resolve(push(), None).await.expect_err("locked");
    assert_eq!(refused, Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED));
    assert_eq!((keys.provenance(&name).unwrap(), keys.writeback_of(&id, &name)), before, "as it was");
    h.hub.way.vault_conflict_resolve(push(), Some(&key)).await.unwrap();
    assert_eq!(there_now("PushLocked-One").password, "one");
}

/// SEC-7A: whether a delete or an edit is owed tells what a push sends, so a
/// conflict where that cannot be read, nor one whose value cannot, is not
/// pushed: refused, its conflict as it was. Read again it goes, and upstream's
/// can be kept meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_whose_writeback_cannot_be_read_is_not_pushed() {
    let h = Hub::start("push-unread").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "PushUnread", &[]).await;
    let item = |label: &str, password: &str| in_vault("PushUnread", &format!("PushUnread-{label}"), label, password);
    let name = deleted_in_conflict(&h, &id, item("One", "one"), item("One", "two")).await;
    let before = keys.provenance(&name).unwrap();
    let push = || h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" }));
    let as_it_was = |what: &str| {
        assert_eq!((keys.provenance(&name).unwrap(), owed_for(&h, &name)), (before.clone(), 1), "{what}");
        assert_eq!(there_now("PushUnread-One").password, "two", "{what}");
    };
    for (column, was) in [("op", "delete"), ("source_id", id.as_str())] {
        queue_reads(&h, &name, column, None);
        not_read(push().await.expect_err(column));
        as_it_was(column);
        queue_reads(&h, &name, column, Some(was));
    }
    let value: rusqlite::types::Value = keys.test_conn().query_row("SELECT value FROM secret WHERE name = ?1", [&name], |row| row.get(0)).unwrap();
    let put = |value: &rusqlite::types::Value| assert_eq!(keys.test_conn().execute("UPDATE secret SET value = ?2 WHERE name = ?1", rusqlite::params![name, value]).unwrap(), 1);
    put(&rusqlite::types::Value::Blob(vec![0xff; 40]));
    // Read, and does not open: asked again, it is no better.
    let refused = push().await.expect_err("its value does not open");
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    as_it_was("value");
    put(&value);
    push().await.unwrap();
    assert_eq!((there_now("PushUnread-One").password.as_str(), owed_for(&h, &name)), ("one", 0));

    let name = deleted_in_conflict(&h, &id, item("Two", "one"), item("Two", "two")).await;
    queue_reads(&h, &name, "op", None);
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "keep_upstream" })).await.unwrap();
    assert_eq!((keys.provenance(&name).unwrap().sync_state, owed_for(&h, &name)), (SyncState::Synced, 0));
    assert!(keys.try_secret_raw(&name).unwrap().unwrap().0.contains("two"), "upstream's is kept");
}

/// #87895 M2: a source disconnected, its items kept, while a conflict of one
/// waits for its run: the item is the owner's own by then, and is never given
/// back to a source that is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conflict_settled_as_its_source_goes_gives_nothing_back_to_it() {
    let h = Hub::start("push-gone").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "PushGone", &["One"]).await;
    let name = &names[0];
    let salt = open_source(keys, &id).unwrap().salt.clone();
    edit(&h, name, "local-edit").await.unwrap();
    adapters().onepassword.put_upstream(&salt, in_vault("PushGone", "PushGone-One", "One", "two"));
    sync(&h, &id, "pull").await;
    let run = Running::take(&id).unwrap();
    let push = serde_json::from_value(json!({ "name": name, "resolution": "push_local" })).unwrap();
    let mut settling = Box::pin(h.hub.way.vault_conflict_resolve(push, None));
    assert!(tokio::time::timeout(std::time::Duration::from_secs(1), &mut settling).await.is_err(), "it waits for the run");
    drop(run);
    h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    let refused = settling.await.expect_err("its source is gone");
    assert!(refused.to_string().contains("no source is kept"), "{refused:?}");
    assert!(keys.secret_kept(name) && keys.provenance(name).is_none(), "the owner's own");
    assert!(keys.writebacks(&id).is_empty(), "nothing owed");

    let prov = Provenance { source_id: String::new(), ..Default::default() };
    assert!(keys.owe_upsert_as(name, &prov, 1).is_err(), "nor is one of no source ever owed");
    assert!(keys.provenance(name).is_none());
}

/// A sealed code key is written as a URI that reads back as the same one,
/// whatever its issuer and account are named.
#[test]
fn a_sealed_code_key_is_a_uri_that_reads_back_the_same() {
    for (issuer, account) in [("", ""), ("", "alice"), ("", "a:b"), ("One", ""), ("One", "alice@example.com"), ("A:B", "c:d"), ("Caf\u{e9} & Co + 100%", "a?b=c&secret=x #1")] {
        for (digits, period, algorithm) in [(6, 30, "SHA1"), (8, 60, "SHA256"), (7, 15, "SHA512")] {
            let given = json!({ "secret": SEED, "issuer": issuer, "account": account, "digits": digits, "period": period, "algorithm": algorithm }).to_string();
            let sealed = crate::vault::parse(SecretKind::Totp, &given, None, &[]).unwrap().value;
            let uri = crate::vault::totp_uri_of(&sealed).unwrap();
            assert!(uri.starts_with("otpauth://totp/"), "{issuer:?} {account:?}");
            assert_eq!(*crate::vault::parse(SecretKind::Totp, &uri, None, &[]).unwrap().value, *sealed, "{issuer:?} {account:?}");
        }
    }
    assert!(crate::vault::totp_uri_of(JIT_SEALED).is_err(), "a marker is no key");
}

/// #87083 B: the socket writes over no item a source has or had, nor puts a new
/// secret under a manager's names. One its source let go of is the owner's own,
/// written over with its policy kept, unless the Vault password locks it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_socket_writes_over_no_item_a_source_has() {
    let h = Hub::start("socket-put").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "SocketPut", &["Free", "Locked"]).await;
    for name in &names {
        granted(&h, name).await;
    }
    let raw = |name: &str| keys.try_secret_raw(name).unwrap().map(|(text, _)| text);
    let refuses = |name: String, what: &'static str| {
        let (h, raw) = (&h, &raw);
        async move {
            let was = (vault_now(h), raw(&name));
            let refused = put_on_the_socket(h, &name, "socket-value").await.unwrap().expect_err(what);
            assert!(refused.contains("in a password manager's namespace") && !refused.contains("socket-value"), "{what}: {refused}");
            assert_eq!((vault_now(h), raw(&name)), was, "{what}");
        }
    };
    for direction in ["two_way", "pull_only"] {
        h.owner("vault.source_update", json!({ "id": id, "direction": direction })).await.unwrap();
        refuses(names[0].clone(), direction).await;
    }
    refuses("1p/SocketPut-new".into(), "nothing is kept there").await;
    // One whose source the record has no more, not swept yet.
    let (gone, orphans) = synced_vault(&h, "SocketOrphan", &["One"]).await;
    cut_short(&h, &gone, true).await;
    refuses(orphans[0].clone(), "not let go yet").await;

    h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.unwrap();
    put_on_the_socket(&h, &names[0], "socket-value").await.unwrap().expect("the owner's own");
    assert_eq!(raw(&names[0]).as_deref(), Some("socket-value"));
    all_granted(&h, &names).await;
    let (lock, _, _) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
    keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
    let refused = put_on_the_socket(&h, &names[1], "socket-value").await.unwrap().expect_err("locked");
    assert!(refused.contains("locked by the Vault password"), "{refused}");
}

/// #87083 B: the socket's write of a manager's name has its names until it is
/// written, so no pull takes one between; and waits for who holds them, going
/// by what they left there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sockets_write_waits_for_the_names() {
    let h = Hub::start("socket-put-waits").await;
    let keys = &h.hub.way.keys;
    let (gone, names) = synced_vault(&h, "SocketWaits", &["One"]).await;
    let name = &names[0];
    let prov = keys.provenance(name).unwrap();
    h.owner("vault.source_delete", json!({ "id": gone, "keep_items": true })).await.unwrap();

    // Held up at the vault, right before it writes.
    let copying = keys.vault_rekey.write().await;
    let putting = put_on_the_socket(&h, name, "socket-first");
    at_the_names(&h, 1).await;
    let next = tokio::time::timeout(std::time::Duration::from_millis(500), names_held(keys, [VaultProvider::OnePassword].into())).await;
    assert!(next.is_err(), "the names are held until it is written");
    assert!(!putting.is_finished() && keys.try_secret_raw(name).unwrap().unwrap().0.contains("upstream"), "the premise: not written yet");
    drop(copying);
    putting.await.unwrap().expect("the owner's own");
    assert_eq!(keys.try_secret_raw(name).unwrap().unwrap().0, "socket-first");

    // The other way round.
    let held = names_held(keys, [VaultProvider::OnePassword].into()).await;
    let putting = put_on_the_socket(&h, name, "socket-value");
    at_the_names(&h, 2).await;
    assert!(!putting.is_finished(), "it waits");
    keys.set_provenance(name, &prov).unwrap();
    drop(held);
    let refused = putting.await.unwrap().expect_err("a source has it by then");
    assert!(refused.contains("in a password manager's namespace"), "{refused}");
    assert_eq!(keys.try_secret_raw(name).unwrap().unwrap().0, "socket-first", "as it was");
}

/// #87032 M2: a password manager's own key is never put nor dropped by its
/// name on the socket, however it is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_socket_touches_no_password_managers_key() {
    let h = Hub::start("socket-source-key").await;
    let add = json!({ "provider": "onepassword", "label": "Keyed", "locality": "hub", "schedule": { "every": "manual" }, "scope": { "vaults": ["SocketKeyed"] }, "credential": "ops_first" });
    let Output::VaultSourceKept { id } = h.owner("vault.source_add", add).await.unwrap().output else { panic!() };
    let key = v::source_secret_name(&id);
    let was = vault_now(&h);
    for name in [key.clone(), key.to_uppercase(), format!(" {key} "), v::source_secret_name("vs_none")] {
        let put = put_on_the_socket(&h, &name, "planted").await.unwrap().expect_err("put");
        let dropped = dropped_on_the_socket(&h, &name).await.unwrap().expect_err("dropped");
        assert!(put.contains("password managers' keys") && dropped.contains("password managers' keys"), "{name}: {put} {dropped}");
    }
    assert_eq!(vault_now(&h), was);
    assert_eq!(credential_of(&h, &id).as_deref(), Some("ops_first"));
}

/// What each write-back of the 1Password source `id` was told of the urls Pill
/// had, in order: its own alone, as every other test's run beside it.
fn urls_told(id: &str) -> Vec<Option<BTreeSet<String>>> {
    adapters().onepassword.vault.lock().unwrap().push_urls_given.iter().filter(|(source, _)| source == id).map(|(_, given)| given.clone()).collect()
}

/// #89617: websites let go one push after another, with no pull between, on a
/// login with more than a pull carries: each push is told what was here at the
/// last sync, and takes nothing that never was. The next pull brings it in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn websites_let_go_push_after_push_take_none_that_was_never_here() {
    let h = Hub::start("push-oversized").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "Oversized", &[]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let external = "Oversized-Many";
    let urls: Vec<String> = (0..vs::URLS_MOST + 2).map(|n| format!("https://h{n:02}.example.com/")).collect();
    let all: Vec<&str> = urls.iter().map(String::as_str).collect();
    let item = |urls: &[&str]| with_urls(external, "Many", "one", urls).with(|i| i.vault = Some("Oversized".into()));
    adapters().onepassword.put_upstream(&salt, item(&all));
    sync(&h, &id, "pull").await;
    let name = &keys.synced_name_of(&id, external).unwrap();
    let sorted = |mut urls: Vec<String>| {
        urls.sort();
        urls
    };
    for gone in 1..=3 {
        save(&h, name, "Many", value_with("one", &all[gone..vs::URLS_MOST])).await.unwrap();
        sync(&h, &id, "push").await;
        assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Synced, "{gone}");
        assert_eq!(sorted(there_now(external).urls.clone()), urls[gone..], "{gone} let go, and nothing else");
        let told = urls_told(&id);
        assert_eq!((told.len(), told.last()), (gone, Some(&Some(vs::url_fingerprints(&salt, &urls[gone - 1..vs::URLS_MOST])))), "{gone}");
    }
    sync(&h, &id, "pull").await;
    let here = keys.try_secret_raw(name).unwrap().unwrap().0;
    assert!(all[3..].iter().all(|url| here.contains(url)), "{here}");

    // In conflict, and settled as here: a website added there meanwhile, which
    // the owner was shown, goes too.
    save(&h, name, "Many", value_with("one", &all[4..8])).await.unwrap();
    adapters().onepassword.put_upstream(&salt, item(&[&all[3..], &[PAY]].concat()));
    sync(&h, &id, "pull").await;
    assert_eq!(keys.provenance(name).unwrap().sync_state, SyncState::Conflict, "the premise");
    h.owner("vault.conflict_resolve", json!({ "name": name, "resolution": "push_local" })).await.unwrap();
    assert_eq!(sorted(there_now(external).urls.clone()), urls[4..8]);
}

/// A write-back is told the urls noted only as it changes them: none for
/// another field's, nor for a delete. They stay noted all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_is_told_the_urls_here_only_as_it_changes_them() {
    let h = Hub::start("push-urls-told").await;
    let keys = &h.hub.way.keys;
    let (id, _) = synced_vault(&h, "UrlsTold", &[]).await;
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let external = "UrlsTold-Bank";
    let urls = ["https://one.example.com/", "https://two.example.com/"];
    adapters().onepassword.put_upstream(&salt, with_urls(external, "Bank", "one", &urls).with(|i| i.vault = Some("UrlsTold".into())));
    sync(&h, &id, "pull").await;
    let name = &keys.synced_name_of(&id, external).unwrap();
    save(&h, name, "Bank", value_with("two", &urls)).await.unwrap();
    sync(&h, &id, "push").await;
    assert_eq!((there_now(external).password.as_str(), urls_told(&id)), ("two", vec![None]), "its password alone");
    save(&h, name, "Bank", value_with("two", &urls[..1])).await.unwrap();
    sync(&h, &id, "push").await;
    let noted = Some(vs::url_fingerprints(&salt, &urls.map(str::to_owned)));
    assert_eq!((urls_told(&id), there_now(external).urls.clone()), (vec![None, noted.clone()], vec![urls[0].to_owned()]));
    h.owner("secret.delete", json!({ "name": name })).await.unwrap();
    sync(&h, &id, "push").await;
    assert_eq!(urls_told(&id), [None, noted, None], "its delete");
}

/// What was noted before the urls were ([`URLS_GIVEN`]) reads as it did, and
/// tells of none.
#[test]
fn urls_noted_beside_the_fields_change_none_of_them() {
    let item = login("a", "GitHub", "one");
    let noted = field_hashes(SALT, &item);
    assert_eq!(urls_given(Some(&noted)), Some(vs::url_fingerprints(SALT, &item.urls)));
    assert_eq!(urls_given(Some(&field_hashes(SALT, &item.clone().with(|i| i.urls.clear())))), Some(BTreeSet::new()));
    let before = without_urls_given(Some(&noted));
    assert_eq!((urls_given(before.as_deref()), urls_given(None)), (None, None));
    assert!(all_noted(before.as_deref()) && changed_fields(SALT, &item, before.as_deref()).is_empty());
    assert!(!noted.contains("github.com"), "no url in the clear");
}

/// Asks for `name` again of its manager, the owner agreeing to `agreed`: what
/// came of it, and the error's code.
async fn retake(h: &Hub, name: &str, agreed: Option<&str>) -> (v::RetakeOutcome, Option<String>) {
    match h.owner("vault.item_retake", json!({ "name": name, "agreed": agreed })).await.unwrap().output {
        Output::VaultItemRetaken { name: told, outcome, error } => {
            assert_eq!(told, name);
            (outcome, error)
        }
        other => panic!("{other:?}"),
    }
}

/// Has the manager hold `label` of `vault` with another password.
fn changed_upstream(h: &Hub, id: &str, vault: &str, label: &str, password: &str) {
    let salt = open_source(&h.hub.way.keys, id).unwrap().salt.clone();
    adapters().onepassword.put_upstream(&salt, login(&format!("{vault}-{label}"), label, password).with(|i| i.vault = Some(vault.to_owned())));
}

/// Makes `column` of `name`'s provenance hold what it never does.
fn lost(h: &Hub, name: &str, column: &str) {
    assert_eq!(h.hub.way.keys.test_conn().execute(&format!("UPDATE secret_meta SET {column} = x'ff' WHERE name = ?1"), [name]).unwrap(), 1);
    assert!(h.hub.way.keys.try_provenance(name).is_err(), "the premise");
}

/// A login that can't be read is taken again from its manager, by its id, as
/// it is there now: under its own name, with the access the owner gave it, and
/// synced from then on. Done too where what source it is of is not read, and
/// its source's status says no more that one can't be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_that_cannot_be_read_is_taken_again_with_its_access() {
    let h = Hub::start("retake").await;
    let keys = &h.hub.way.keys;
    // Another source of the same manager, which does not have it.
    synced_vault(&h, "RetakeBeside", &["Lost"]).await;
    for (vault, columns) in [("RetakeKnown", &["read_only"][..]), ("RetakeUnknown", &["source_id"][..]), ("RetakeBoth", &["source_id", "field_hashes"][..])] {
        let (id, names) = synced_vault(&h, vault, &["Lost", "Other"]).await;
        granted(&h, &names[0]).await;
        let access = policy_of(&h, &names[0]).await;
        for column in columns {
            lost(&h, &names[0], column);
        }
        changed_upstream(&h, &id, vault, "Lost", "theirs");
        assert_eq!(sync(&h, &id, "pull").await["error"], STORE_FAILED, "{vault}: no sync mends it");
        assert_eq!(status(&h, &id).await.last_error_code.as_deref(), Some(STORE_FAILED), "{vault}");

        assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::Taken, None), "{vault}");
        let prov = keys.try_provenance(&names[0]).unwrap().unwrap();
        assert_eq!((&prov.source_id, &prov.external_id, prov.sync_state, prov.read_only), (&id, &format!("{vault}-Lost"), SyncState::Synced, false));
        assert!(keys.try_secret_raw(&names[0]).unwrap().unwrap().0.contains("theirs"), "{vault}");
        assert_eq!(policy_of(&h, &names[0]).await, access, "{vault}");
        assert_eq!(status(&h, &id).await.last_error_code, None, "{vault}");

        edit(&h, &names[0], "mine").await.unwrap();
        let ran = sync(&h, &id, "both").await;
        assert_eq!((ran["pushed"].as_u64(), ran["conflicts"].as_u64(), ran["error"].as_str()), (Some(1), Some(0), None), "{vault}: {ran}");
        assert_eq!(upstream_password(vault, "Lost"), "mine", "{vault}");
        assert_eq!(keys.synced_names(&id).unwrap().len(), 2, "{vault}: none twice");
    }
}

/// Its manager's id for it not read either, it is told by what it held at its
/// last sync, else by the name it would be kept under: neither where the pull
/// is not of every login, as another left out of it may be as like.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_whose_id_is_lost_is_told_by_what_it_is() {
    let h = Hub::start("retake-no-id").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "RetakeNoId", &["Same", "Changed", "Gone"]).await;
    for name in &names {
        lost(&h, name, "external_id");
    }
    changed_upstream(&h, &id, "RetakeNoId", "Changed", "theirs");
    adapters().onepassword.remove_upstream("RetakeNoId-Gone");

    IN_PART.lock().unwrap().insert(id.clone());
    for name in &names {
        for agreed in [None, Some("not_found")] {
            assert_eq!(retake(&h, name, agreed).await, (v::RetakeOutcome::Failed, Some("pull_incomplete".into())));
        }
        assert!(keys.secret_kept(name) && keys.try_provenance(name).is_err(), "left as it was");
    }
    IN_PART.lock().unwrap().remove(&id);
    assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::Taken, None), "as it was at its last sync");
    assert_eq!(retake(&h, &names[1], None).await, (v::RetakeOutcome::Taken, None), "by its name");
    assert!(keys.try_secret_raw(&names[1]).unwrap().unwrap().0.contains("theirs"));
    assert_eq!(retake(&h, &names[2], None).await, (v::RetakeOutcome::NotFound, None));
    for (name, label) in names.iter().zip(["Same", "Changed"]) {
        assert_eq!(keys.try_provenance(name).unwrap().unwrap().external_id, format!("RetakeNoId-{label}"));
    }
}

/// Its manager's id for it known, and no more there, another login is never
/// taken for it, however like it, nor where the pull is of a part: fetched
/// live, two are alike as soon as their name, username and websites are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_gone_by_its_id_is_no_other_like_it() {
    for mode in ["mirror", "jit_metadata"] {
        let h = Hub::start(&format!("retake-twin-{mode}")).await;
        let keys = &h.hub.way.keys;
        let vault = &format!("RetakeTwin{mode}");
        let (id, names) = synced_vault(&h, vault, &["Lost"]).await;
        h.owner("vault.source_update", json!({ "id": id, "mode": mode })).await.unwrap();
        sync(&h, &id, "pull").await;
        granted(&h, &names[0]).await;
        let (value, access) = (keys.try_secret_raw(&names[0]).unwrap().unwrap().0, policy_of(&h, &names[0]).await);
        lost(&h, &names[0], "read_only");
        // Another, with all it held.
        let salt = open_source(keys, &id).unwrap().salt.clone();
        adapters().onepassword.remove_upstream(&format!("{vault}-Lost"));
        adapters().onepassword.put_upstream(&salt, in_vault(vault, &format!("{vault}-Twin"), "Lost", "upstream"));

        IN_PART.lock().unwrap().insert(id.clone());
        for agreed in [None, Some("change"), Some("not_found")] {
            assert_eq!(retake(&h, &names[0], agreed).await, (v::RetakeOutcome::Failed, Some("pull_incomplete".into())), "{mode}");
        }
        IN_PART.lock().unwrap().remove(&id);
        assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::NotFound, None), "{mode}");
        assert_eq!((keys.try_secret_raw(&names[0]).unwrap().unwrap().0, policy_of(&h, &names[0]).await), (value, access), "{mode}: as it was");
        assert!(keys.try_provenance(&names[0]).is_err(), "{mode}");

        // Let go, its name is the other's from then on, its access not.
        assert_eq!(retake(&h, &names[0], Some("not_found")).await, (v::RetakeOutcome::Removed, None), "{mode}");
        sync(&h, &id, "pull").await;
        assert_eq!(keys.synced_name_of(&id, &format!("{vault}-Twin")).as_ref(), Some(&names[0]), "{mode}");
        assert!(!has_policy(&h, &names[0]).await, "{mode}");
    }
}

/// Asks for `name` again whatever the owner agreed to: `code` each time, and
/// neither its value, its access nor anything else kept is touched.
async fn not_retaken(h: &Hub, name: &str, code: &str, case: &str) {
    let now = || (h.hub.way.keys.try_secret_raw(name).unwrap().map(|(value, _)| value.to_string()), vault_now(h));
    let was = (now(), policy_of(h, name).await);
    for agreed in [None, Some("change"), Some("not_found")] {
        assert_eq!(retake(h, name, agreed).await, (v::RetakeOutcome::Failed, Some(code.to_owned())), "{case}, {agreed:?}");
        assert_eq!((now(), policy_of(h, name).await), was, "{case}, {agreed:?}");
    }
}

/// One of a vault its credential opens no more is not known to be gone: it is
/// never let go of, whatever the owner agreed to, and is taken again once the
/// vault is back. With no id to say which vault it was in, any lost may be it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_of_a_lost_vault_is_never_said_to_be_gone() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _lists = ListsAll;
    let h = Hub::start("retake-lost-vault").await;
    let keys = &h.hub.way.keys;
    let both = ["vRetakeA", "vRetakeB"];
    let b = |id: &str, label: &str| in_vault("RetakeB", &format!("vRetakeB:{id}"), label, "one");
    let id = proton_of_every_vault(&h, "mirror", &both, vec![in_vault("RetakeA", "vRetakeA:1", "Mail", "one"), b("1", "Bank"), b("2", "Shop")]).await;
    granted(&h, "pp/bank").await;
    lost(&h, "pp/bank", "read_only");
    proton_lists(Some(&both[..1]));
    not_retaken(&h, "pp/bank", SHARE_NOT_FOUND, "by the vault its id names").await;
    lost(&h, "pp/bank", "external_id");
    not_retaken(&h, "pp/bank", SHARE_NOT_FOUND, "by another of that vault").await;
    sync(&h, &id, "pull").await;
    assert!(tells_lost(&status(&h, &id).await), "the premise");
    keys.drop_secret("pp/shop").unwrap();
    not_retaken(&h, "pp/bank", SHARE_NOT_FOUND, "by what its source says").await;

    proton_lists(Some(&both));
    assert_eq!(retake(&h, "pp/bank", None).await, (v::RetakeOutcome::Taken, None));
    assert_eq!(keys.try_provenance("pp/bank").unwrap().unwrap().external_id, "vRetakeB:1");
    // Gone from a vault that is open, it is.
    lost(&h, "pp/bank", "read_only");
    adapters().proton.remove_upstream("vRetakeB:1");
    assert_eq!(retake(&h, "pp/bank", None).await, (v::RetakeOutcome::NotFound, None));
}

/// One its manager has, but as nothing Pill keeps (its password taken off for
/// a passkey), is not gone: it is said to be not supported, and left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_there_but_not_kept_is_never_said_to_be_gone() {
    let h = Hub::start("retake-passkey").await;
    let keys = &h.hub.way.keys;
    for mode in ["mirror", "jit_metadata"] {
        let vault = &format!("RetakePasskey{mode}");
        let (id, names) = synced_vault(&h, vault, &["Passkey"]).await;
        h.owner("vault.source_update", json!({ "id": id, "mode": mode })).await.unwrap();
        sync(&h, &id, "pull").await;
        granted(&h, &names[0]).await;
        let salt = open_source(keys, &id).unwrap().salt.clone();
        let there = |password: &str, with: &dyn Fn(&mut ExternalItem)| {
            adapters().onepassword.put_upstream(&salt, in_vault(vault, &format!("{vault}-Passkey"), "Passkey", password).with(|item| with(item)));
        };
        // Left out of the pull: a mirror has no password to keep, and a vault
        // read for its names alone keeps only logins.
        lost(&h, &names[0], "read_only");
        there("", &|item| item.kind = SecretKind::Generic);
        not_retaken(&h, &names[0], "not_yet_implemented", &format!("{mode}, left out")).await;
        if mode == "mirror" {
            there("", &|_| ());
            not_retaken(&h, &names[0], "not_yet_implemented", "a login with no password").await;
        }
        // In the pull, but refused: told by its id, or its name.
        there("upstream", &|item| item.username = "u".repeat(300));
        not_retaken(&h, &names[0], "not_yet_implemented", &format!("{mode}, by its id")).await;
        lost(&h, &names[0], "external_id");
        not_retaken(&h, &names[0], "not_yet_implemented", &format!("{mode}, by its name")).await;
        // As one Pill keeps again, it is taken.
        there("theirs", &|_| ());
        assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::Taken, None), "{mode}");
        assert_eq!(keys.try_provenance(&names[0]).unwrap().unwrap().source_id, id, "{mode}");
    }
}

/// An older machine's pull leaves out what Pill does not keep and does not say
/// so: one it does not have is not known to be gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_that_does_not_tell_what_it_left_out_says_none_is_gone() {
    use super::retake::{found_in, Answer};
    let h = Hub::start("retake-untold").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "RetakeUntold", &["Lost"]).await;
    lost(&h, &names[0], "read_only");
    let source = h.hub.way.vault_sources().await.unwrap().into_iter().find(|source| source.id == id).unwrap();
    let salt = open_source(keys, &id).unwrap().salt.clone();
    let pulled = |not_kept| Pulled { items: Vec::new(), complete: true, truncated: false, writeback: true, vaults_listed: None, vaults_open: None, not_kept, ran: Ran::Hub };
    let code = |not_kept| match found_in(keys, &source, &salt, &pulled(not_kept), &names[0], crate::now_ms()).unwrap() {
        Answer::Unsure(why) => Some(why.0),
        Answer::Gone => None,
        Answer::Found(_) => panic!("nothing is there"),
    };
    assert_eq!(code(None), Some("pull_incomplete"));
    assert_eq!(code(Some(Vec::new())), None, "told of none");
    assert_eq!(code(Some(vec!["RetakeUntold-Lost".into()])), Some("not_yet_implemented"));
}

/// Of a login whose source is not known, each it may be of is asked: two that
/// have it by one id are a tie, whichever is asked first, unless one keeps it
/// under another name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_two_sources_have_by_one_id_is_taken_from_neither() {
    let h = Hub::start("retake-tie").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "RetakeTie", &["Lost"]).await;
    granted(&h, &names[0]).await;
    lost(&h, &names[0], "source_id");
    let add = json!({ "provider": "onepassword", "label": "Too", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "scope": { "vaults": ["RetakeTie"] } });
    let Output::VaultSourceKept { id: too } = h.owner("vault.source_add", add).await.unwrap().output else { panic!() };
    not_retaken(&h, &names[0], "ambiguous_item_id", "a tie").await;
    h.owner("vault.source_delete", json!({ "id": too, "keep_items": false })).await.unwrap();
    assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::Taken, None));
    assert_eq!(keys.try_provenance(&names[0]).unwrap().unwrap().source_id, id);

    // The other keeps its own of it: this one is the first's.
    let (_, twin) = synced_vault(&h, "RetakeTie", &["Lost"]).await;
    assert_ne!(twin, names, "the premise");
    lost(&h, &names[0], "source_id");
    assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::Taken, None));
    assert_eq!(keys.try_provenance(&names[0]).unwrap().unwrap().source_id, id);
}

/// Every source a login not read may have been of said so: once it is taken
/// again none does, nor that it is tried again after failures that are over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_source_a_login_may_be_of_is_well_once_it_is_taken_again() {
    let h = Hub::start("retake-sibling").await;
    let (id, names) = synced_vault(&h, "RetakeSibling", &["Lost"]).await;
    let (beside, _) = synced_vault(&h, "RetakeSiblingToo", &["Other"]).await;
    lost(&h, &names[0], "source_id");
    for id in [&id, &beside] {
        sync(&h, id, "pull").await;
        seed(&h, id, |status| status.consecutive_failures = 2).await;
        assert_eq!(status(&h, id).await.last_error_code.as_deref(), Some(STORE_FAILED), "the premise");
    }
    assert_eq!(retake(&h, &names[0], None).await, (v::RetakeOutcome::Taken, None));
    for id in [&id, &beside] {
        let now = status(&h, id).await;
        assert_eq!((now.last_error_code.as_deref(), now.consecutive_failures, now.unread), (None, 0, false), "{now:?}");
    }
}

/// A change made in Pill that did not reach the manager is lost with Pill's
/// copy: the owner is asked first, and nothing is changed until they agree.
/// Then neither it nor a delete still owed is sent any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_that_may_be_lost_is_asked_about_first() {
    let h = Hub::start("retake-change").await;
    let keys = &h.hub.way.keys;
    let (id, names) = synced_vault(&h, "RetakeChange", &["Edited", "Deleted", "Unsure"]).await;
    edit(&h, &names[0], "mine").await.unwrap();
    deleted_and_found_again(&h, &id, &names[1]).await;
    for name in &names[..2] {
        lost(&h, name, "read_only");
    }
    // Whether it holds a change is itself not read.
    lost(&h, &names[2], "sync_state");
    for name in &names {
        let was = vault_now(&h);
        assert_eq!(retake(&h, name, None).await, (v::RetakeOutcome::ChangeMayBeLost, None), "{name}");
        assert_eq!(vault_now(&h), was, "{name}");
        assert_eq!(retake(&h, name, Some("change")).await, (v::RetakeOutcome::Taken, None), "{name}");
        assert!(keys.try_secret_raw(name).unwrap().unwrap().0.contains("upstream"), "{name}");
    }
    assert_eq!(owed(&h, &id), []);
    let ran = sync(&h, &id, "both").await;
    assert_eq!((ran["pushed"].as_u64(), ran["error"].as_str()), (Some(0), None), "{ran}");
    for label in ["Edited", "Deleted", "Unsure"] {
        assert_eq!(upstream_password("RetakeChange", label), "upstream", "{label}");
    }
}

/// One its manager does not have is let go only once the owner agrees, its
/// access with it: a login that comes under its name later is given none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_its_manager_does_not_have_goes_once_the_owner_agrees() {
    let h = Hub::start("retake-gone").await;
    let keys = &h.hub.way.keys;
    for (vault, column) in [("RetakeGone", "read_only"), ("RetakeGoneUnknown", "source_id")] {
        let (id, names) = synced_vault(&h, vault, &["Gone", "Live"]).await;
        for name in &names {
            granted(&h, name).await;
        }
        lost(&h, &names[0], column);
        adapters().onepassword.remove_upstream(&format!("{vault}-Gone"));
        for agreed in [None, Some("change")] {
            let was = vault_now(&h);
            assert_eq!(retake(&h, &names[0], agreed).await, (v::RetakeOutcome::NotFound, None), "{vault}");
            assert_eq!(vault_now(&h), was, "{vault}");
        }
        all_granted(&h, &names).await;
        assert_eq!(retake(&h, &names[0], Some("not_found")).await, (v::RetakeOutcome::Removed, None), "{vault}");
        assert!(!keys.secret_kept(&names[0]) && !has_policy(&h, &names[0]).await, "{vault}");
        all_granted(&h, &names[1..]).await;
        assert_eq!(sync(&h, &id, "pull").await["error"].as_str(), None, "{vault}");
    }
}

/// A manager that can't be asked changes nothing, whatever the owner agreed
/// to. Of a login whose source is not known, one that does not answer may be
/// the one that has it, though another that does has it by its id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_manager_that_cannot_be_asked_changes_no_login() {
    let h = Hub::start("retake-away").await;
    let keys = &h.hub.way.keys;
    let (away, mut names) = synced_vault(&h, "RetakeAway", &["Lost", "Unknown"]).await;
    names.extend(synced_vault(&h, "RetakeThere", &["There"]).await.1);
    lost(&h, &names[0], "read_only");
    lost(&h, &names[1], "source_id");
    lost(&h, &names[2], "source_id");
    keys.drop_secret(&v::source_secret_name(&away)).unwrap();
    let was = vault_now(&h);
    for name in &names {
        for agreed in [None, Some("change"), Some("not_found")] {
            assert_eq!(retake(&h, name, agreed).await, (v::RetakeOutcome::Failed, Some("source_key_missing".into())), "{name}");
        }
    }
    assert_eq!(vault_now(&h), was);
}

/// Only a synced login that can't be read is taken again, and by the owner
/// alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_login_that_cannot_be_read_is_taken_again() {
    let h = Hub::start("retake-refused").await;
    let (id, names) = synced_vault(&h, "RetakeRefused", &["Read", "Lost"]).await;
    h.owner("secret.save", json!({ "name": "mine", "kind": "password", "value": json!({ "username": "a", "password": "b" }).to_string() })).await.unwrap();
    lost(&h, &names[1], "read_only");
    let was = vault_now(&h);
    for (name, why) in [(names[0].as_str(), "can be read"), ("mine", "no password manager"), ("1p/nowhere", "no password manager")] {
        let refused = h.owner("vault.item_retake", json!({ "name": name, "agreed": "not_found" })).await.expect_err(name);
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains(why)), "{name}: {refused:?}");
    }
    let (_, thread) = project_and_thread(&h, "Retake").await;
    h.send(&Actor::Thread { thread }, "vault.item_retake", json!({ "name": names[1], "agreed": "not_found" })).await.expect_err("never a thread");
    assert_eq!(vault_now(&h), was);

    // Its source disconnected with what source it is of not read, it is left.
    lost(&h, &names[1], "source_id");
    h.owner("vault.source_delete", json!({ "id": id, "keep_items": false })).await.unwrap();
    let refused = h.owner("vault.item_retake", json!({ "name": names[1] })).await.expect_err("nowhere to ask");
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("not connected")), "{refused:?}");
}

/// A disconnect that keeps the logins, refused as one of them can't be read,
/// says so in words the app shows, and what lets it through does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_refused_for_an_unread_login_says_what_to_do() {
    let h = Hub::start("keep-unread").await;
    let (id, names) = synced_vault(&h, "KeepUnread", &["Lost", "Live"]).await;
    lost(&h, &names[0], "sync_state");
    let refused = h.owner("vault.source_delete", json!({ "id": id, "keep_items": true })).await.expect_err("one may have been deleted");
    // As it is sent: the app knows it by these words alone.
    assert_eq!(refused.to_string(), v::KEEP_LOGINS_UNREAD);
    h.owner("vault.source_delete", json!({ "id": id, "keep_items": false })).await.unwrap();
    nothing_left(&h, &id);
    assert!(names.iter().all(|name| !h.hub.way.keys.secret_kept(name)));
}
