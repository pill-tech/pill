//! The hub's integrations, tested: what each part's tests share, and the
//! machine and hubs other modules' tests are run on ([`Machine`], [`Unread`],
//! [`UnreadHub`], [`bundled`]).

use super::*;
use super::{planning::*, suggest::*, tools::*};
use pill_proto::integrations_exec::{http_probe_said, tier_allows, SeedPart};
use pill_proto::ProfileAuthState;

mod catalog;
mod isolation;
mod planning;
mod setup;
mod suggest;
mod tools;

pub(super) fn bundled() -> Catalog {
    Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"))
}

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn profile(n: u8, name: &str) -> IntegrationProfileRow {
    serde_json::from_value(json!({
        "id": format!("ipf_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "integration_id": "aws", "name": name, "slug": name.to_lowercase(),
        "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0,
    }))
    .unwrap()
}

fn access() -> EffectiveIntegrationAccess {
    EffectiveIntegrationAccess { integration_id: "aws".into(), profile: None, capability_tier: CapabilityTier::Standard, node_id: None, via: pill_proto::IntegrationAccessVia::WholeIntegration }
}

/// A real manifest, read and checked as the catalog checks it.
fn checked(raw: Value) -> Entry {
    let manifest = IntegrationManifest::from_json(&raw.to_string()).expect("it reads");
    manifest.check(None, true).expect("it passes the manifest's own checks");
    Entry { id: catalog_id(&manifest.id, "x"), manifest, raw: raw.into(), package_dir: None }
}

fn with_values(n: u8, integration: &str, provider: Option<&str>, fields: &[(&str, &str)]) -> IntegrationProfileRow {
    let mut row = profile(n, "Work");
    row.integration_id = integration.into();
    row.provider = provider.map(str::to_owned);
    row.fields = fields.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    row
}

async fn send_wiped(hub: &crate::Hub, actor: &Actor, id: &str, command: Value) -> pill_proto::Output {
    hub.record.apply(pill_proto::Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}")).output
}

// ------------------------------- a machine that keeps each sign-in by name

/// What a [`Machine`] does with an order to wipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wiping {
    Does,
    /// Does, and says some of it is on the machine still.
    Leaves,
    Refuses,
    /// Not yet: it does as it is told next.
    Holds,
}

/// A machine on the hub's own line that keeps each profile's sign-in by
/// its integration and slug, as one does: read by a run or an MCP server
/// it starts, written as a secret is saved, gone as it is wiped. Each order
/// is done as it comes, beside the others, so one sent too early shows.
#[derive(Clone)]
pub(crate) struct Machine {
    kept: std::sync::Arc<std::sync::Mutex<BTreeMap<(String, String), String>>>,
    catalog: std::sync::Arc<std::sync::Mutex<(usize, BTreeMap<String, String>)>>,
    seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    wiping: std::sync::Arc<tokio::sync::watch::Sender<Wiping>>,
}

impl Machine {
    /// `node` connected on `conn`, with nothing kept.
    pub(crate) fn connect(hub: &crate::Hub, node: &NodeId, conn: u64) -> Machine {
        let machine = Machine { kept: Default::default(), catalog: Default::default(), seen: Default::default(), wiping: std::sync::Arc::new(tokio::sync::watch::channel(Wiping::Does).0) };
        machine.back(hub, node, conn);
        machine
    }

    /// The same machine, connected again.
    fn back(&self, hub: &crate::Hub, node: &NodeId, conn: u64) {
        use pill_proto::integrations_exec::{IntegrationAnswer, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
        use pill_proto::wire::{HubFrame, NodeFrame};
        let (line, mut sent) = hub.way.outbox.line();
        let files = hub.way.files().unwrap().clone();
        let mcp = hub.way.mcp().unwrap().clone();
        files.note_agent_managed(node, None);
        files.note_features(node, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE].map(str::to_owned), false);
        hub.way.outbox.put(node, conn, line);
        let (machine, node) = (self.clone(), node.clone());
        tokio::spawn(async move {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                match serde_json::from_str(&text) {
                    Ok(HubFrame::Integration(order)) => {
                        let (machine, files, node) = (machine.clone(), files.clone(), node.clone());
                        tokio::spawn(async move {
                            let result = machine.done(order.op).await;
                            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result }));
                        });
                    }
                    Ok(HubFrame::McpHostCatalog(catalog)) => {
                        let servers = catalog.servers.into_iter().filter_map(|server| Some((server.id.to_string(), server.integration?))).map(|(id, run)| (id, format!("{}/{}", run.integration_id, run.profile))).collect();
                        let mut held = machine.catalog.lock().unwrap();
                        *held = (held.0 + 1, servers);
                    }
                    Ok(HubFrame::McpProxyReq(asked)) if asked.message["method"] == "initialize" => mcp.take_reply(&node, machine.started(asked)),
                    _ => {}
                }
            }
        });
    }

    async fn done(&self, op: IntegrationOp) -> IntegrationResult {
        let note = |seen: String| self.seen.lock().unwrap().push(seen);
        match op {
            IntegrationOp::ProfileSecretSet { integration_id, profile, secrets, .. } => {
                let value = secrets.0.values().next().cloned().unwrap_or_default();
                note(format!("set {profile}: {value}"));
                self.keep(&integration_id, &profile, &value);
                IntegrationResult::SecretsSaved { saved: secrets.0.keys().cloned().collect() }
            }
            IntegrationOp::ProfileSecretClear { integration_id, profile, keys } => {
                note(format!("clear {profile}"));
                self.kept.lock().unwrap().remove(&(integration_id, profile));
                IntegrationResult::SecretsCleared { cleared: keys }
            }
            IntegrationOp::Exec { run, .. } => {
                let read = self.kept(&run.integration_id, &run.profile).unwrap_or_else(|| "nothing".into());
                note(format!("run {}: {read}", run.profile));
                IntegrationResult::Ran(pill_proto::integrations_exec::IntegrationRunOutput { exit_code: Some(0), stdout: read, ..Default::default() })
            }
            IntegrationOp::OwnerStep { run, step: OwnerStep::Logout, .. } => {
                note(format!("sign out {}", run.profile));
                self.kept.lock().unwrap().remove(&(run.integration_id, run.profile));
                IntegrationResult::Ran(pill_proto::integrations_exec::IntegrationRunOutput { exit_code: Some(0), ..Default::default() })
            }
            IntegrationOp::ProfileWipe { integration_id, profile } => {
                let mut told = self.wiping.subscribe();
                let does = *told.wait_for(|wiping| *wiping != Wiping::Holds).await.unwrap();
                note(format!("wipe {profile}: {does:?}"));
                if does == Wiping::Refuses {
                    return IntegrationResult::Refused { reason: "a file of it is in use".into() };
                }
                let had = self.kept.lock().unwrap().remove(&(integration_id, profile)).is_some();
                IntegrationResult::ProfileWiped { removed_secrets: had, removed_profile_dir: had, left: (does == Wiping::Leaves).then(|| "part of its folder was moved aside".to_owned()) }
            }
            _ => IntegrationResult::Refused { reason: "not of this test".into() },
        }
    }

    /// An MCP server started, only where the last catalog holds it: named
    /// by the sign-in it found.
    fn started(&self, asked: pill_proto::McpProxyReq) -> pill_proto::McpProxyReply {
        let held = self.catalog.lock().unwrap().1.get(asked.server.as_str()).cloned();
        let found = held.as_deref().and_then(|held| held.split_once('/')).map(|(integration, profile)| (profile.to_owned(), self.kept(integration, profile).unwrap_or_else(|| "nothing".into())));
        let message = match found {
            Some((profile, read)) => {
                self.seen.lock().unwrap().push(format!("start {profile}: {read}"));
                json!({ "jsonrpc": "2.0", "id": asked.message["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": read, "version": "1" } } })
            }
            None => json!({ "jsonrpc": "2.0", "id": asked.message["id"], "error": { "code": -32000, "message": "no such server here" } }),
        };
        pill_proto::McpProxyReply { call_id: asked.call_id, session_id: asked.session_id, message: Some(message), error: None }
    }

    pub(crate) fn wipes(&self, wiping: Wiping) {
        self.wiping.send_replace(wiping);
    }

    pub(crate) fn keep(&self, integration: &str, profile: &str, value: &str) {
        self.kept.lock().unwrap().insert((integration.into(), profile.into()), value.into());
    }

    pub(crate) fn kept(&self, integration: &str, profile: &str) -> Option<String> {
        self.kept.lock().unwrap().get(&(integration.to_owned(), profile.to_owned())).cloned()
    }

    pub(crate) fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn wiped(&self) -> usize {
        self.seen().iter().filter(|seen| *seen == "wipe work: Does").count()
    }

    pub(crate) fn starts(&self) -> usize {
        self.seen().iter().filter(|seen| seen.starts_with("start ")).count()
    }

    /// How many catalogs it has been sent.
    pub(crate) fn told(&self) -> usize {
        self.catalog.lock().unwrap().0
    }

    /// Whether it may start a server of the profile `slug` by itself, for
    /// a thread of its own.
    pub(crate) fn may_start(&self, slug: &str) -> bool {
        self.catalog.lock().unwrap().1.values().any(|held| held.ends_with(&format!("/{slug}")))
    }

    /// Until it has been sent more than `before` catalogs.
    pub(crate) async fn told_since(&self, before: usize) {
        until_so("a catalog", || self.told() > before).await;
    }
}

async fn until_so(what: &str, so: impl Fn() -> bool) {
    for _ in 0..4_000 {
        if so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{what} never came");
}

/// A workspace whose integrations' rows are made not to read, one
/// integration's at a time: a machine, and a project with a thread on it.
pub(crate) struct Unread {
    pub(crate) store: SqliteStore,
    pub(crate) node: NodeId,
    pub(crate) project: pill_proto::ProjectId,
    /// The thread's row, as it runs on the machine.
    pub(crate) row: Thread,
    owner: Actor,
    sent: u32,
    dir: std::path::PathBuf,
}

impl Unread {
    pub(crate) const NOW: pill_proto::Millis = 1_800_000_000_000;
    pub(crate) const CONNECTIONS: &str = "r_integration_connection";
    pub(crate) const PROFILES: &str = "r_integration_profile";
    pub(crate) const POLICIES: &str = "r_integration_access";
    pub(crate) const GRANTS: &str = "r_integration_thread_grant";

    /// With each of `integrations` as [`Unread::give`] gives it.
    pub(crate) fn new(name: &str, integrations: &[&str]) -> Unread {
        let dir = crate::nodes::door_tests::scratch(name);
        let mut store = SqliteStore::open(dir.join("record.db")).unwrap();
        let owner = Actor::Member { member: store.init("A workspace", "Its owner", Unread::NOW).unwrap() };
        let mut sent = 0;
        let mut made = |name: &str, args: Value| Unread::tell(&mut store, &mut sent, &owner, name, args);
        let node: NodeId = made("node.pair", json!({ "name": "Studio", "public_key": crate::keys::digest("a-studios-key") })).parse().unwrap();
        let project = made("project.create", json!({ "name": "Ops" }));
        let thread = made("thread.create", json!({ "title": "look", "project": project }));
        let row = Thread { node: Some(node.clone()), ..store.find::<Thread>(&thread).unwrap().unwrap() };
        let mut world = Unread { store, node, project: project.parse().unwrap(), row, owner, sent, dir };
        integrations.iter().for_each(|integration| world.give(integration));
        world
    }

    fn tell(store: &mut SqliteStore, sent: &mut u32, by: &Actor, name: &str, args: Value) -> String {
        use pill_record::RecordStore;
        *sent += 1;
        let command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        match store.apply(&pill_proto::Envelope::new(format!("c-{sent}"), by.clone(), command), Unread::NOW).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
            pill_proto::Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    /// What the owner does: the id of what it made, if anything.
    pub(crate) fn owner(&mut self, name: &str, args: Value) -> String {
        Unread::tell(&mut self.store, &mut self.sent, &self.owner, name, args)
    }

    pub(crate) fn hub(&mut self, name: &str, args: Value) -> String {
        Unread::tell(&mut self.store, &mut self.sent, &Actor::Hub, name, args)
    }

    /// Connected on the machine, its one profile (`work`) signed in, and
    /// the whole of it given the project to read.
    pub(crate) fn give(&mut self, integration: &str) {
        self.owner("integration.connect", json!({ "integration_id": integration, "default_node": self.node }));
        self.owner("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "capability_tier": "standard" }));
        self.found(integration, ProfileAuthState::Ok);
        self.owner("integration.set_access", json!({ "place": { "kind": "project", "project": self.project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": "read_only" }));
    }

    /// Its profile's sign-in as a check finds it.
    pub(crate) fn found(&mut self, integration: &str, state: ProfileAuthState) {
        let profile = self.profiles(integration).remove(0).id;
        self.hub("hub.integration_profile_checked", json!({ "profile": profile, "auth_state": state }));
    }

    /// Allowed once to the thread, at more than its project is given.
    pub(crate) fn once(&mut self, integration: &str) {
        let ask = json!({ "thread": self.row.id, "integration_id": integration, "all_profiles": true, "requested_tier": "standard", "reason": "To open one issue." });
        let request = self.hub("hub.integration_request_access", ask);
        self.owner("integration.resolve_access_request", json!({ "request": request, "decision": "allow_once" }));
    }

    pub(crate) fn profiles(&self, integration: &str) -> Vec<IntegrationProfileRow> {
        self.store.integration_profiles_of(integration).unwrap()
    }

    pub(crate) fn runtime(&self) -> EffectiveRuntime {
        EffectiveRuntime::Node { node: self.node.clone() }
    }

    /// What `read` says while the one row of `integration` in `table`
    /// does not read.
    pub(crate) fn spoiled<T>(&self, table: &str, integration: &str, read: impl FnOnce() -> T) -> T {
        let set = |body: &str| crate::remote_mcp_oauth::tests::in_one_row(&self.dir.join("record.db"), &format!("UPDATE {table} SET body = {body} WHERE integration_id = '{integration}'"));
        set("'~' || body");
        let whole = match table {
            Unread::CONNECTIONS => self.store.all::<IntegrationConnectionRow>().map(|rows| rows.len()),
            Unread::PROFILES => self.store.all::<IntegrationProfileRow>().map(|rows| rows.len()),
            Unread::POLICIES => self.store.all::<pill_proto::IntegrationAccessPolicy>().map(|rows| rows.len()),
            _ => self.store.all::<pill_proto::IntegrationThreadGrant>().map(|rows| rows.len()),
        };
        assert!(whole.is_err(), "{integration}'s {table}: the premise, the whole table does not read");
        let said = read();
        set("substr(body, 2)");
        said
    }

    /// What `read` says while the row `id` of `table` does not read: one
    /// that is no integration's own.
    pub(crate) fn spoiled_row<T>(&self, table: &str, id: &str, read: impl FnOnce() -> T) -> T {
        let set = |body: &str| crate::remote_mcp_oauth::tests::in_one_row(&self.dir.join("record.db"), &format!("UPDATE {table} SET body = {body} WHERE id = '{id}'"));
        set("'~' || body");
        let said = read();
        set("substr(body, 2)");
        said
    }

    /// What `read` says while the store has no `table`: an error, and no
    /// row's own fault.
    pub(crate) fn refused_without<T>(&self, table: &str, read: impl FnOnce() -> Result<T, pill_record::StoreError>) {
        let raw = rusqlite::Connection::open(self.dir.join("record.db")).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute_batch(&format!("PRAGMA legacy_alter_table = ON; ALTER TABLE {table} RENAME TO its_away")).unwrap();
        let said = read().map(|_| ());
        raw.execute_batch(&format!("ALTER TABLE its_away RENAME TO {table}")).unwrap();
        assert!(matches!(&said, Err(err @ pill_record::StoreError::Sql(_)) if !crate::mcp_proxy::is_unreadable_row_error(err)), "no {table}: {said:?}");
    }
}

impl Drop for Unread {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The bundled catalog, with each of `also` bounding what Pill keeps as
/// Google Workspace does.
pub(crate) fn also_bounding(also: &[&str]) -> Catalog {
    let mut catalog = bundled();
    let retention = catalog.get("google-workspace").unwrap().manifest.retention.clone();
    assert!(retention.is_some(), "the premise");
    for id in also {
        catalog.entries.get_mut(*id).unwrap().manifest.retention.clone_from(&retention);
    }
    catalog
}

/// [`Unread`] on a hub that runs: a thread of a project, at a machine that
/// is not connected.
pub(crate) struct UnreadHub {
    pub(crate) hub: crate::Hub,
    pub(crate) node: NodeId,
    pub(crate) project: pill_proto::ProjectId,
    pub(crate) thread: ThreadId,
    pub(crate) owner: Actor,
    dir: PathBuf,
}

impl UnreadHub {
    /// With each of `integrations` connected on the machine, its one
    /// profile (`work`) signed in, and the whole of it given the project
    /// at `standard`.
    pub(crate) async fn new(name: &str, integrations: &[&str]) -> UnreadHub {
        UnreadHub::at(name, integrations, std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000))).await
    }

    /// [`UnreadHub::new`] on a clock its test moves.
    pub(crate) async fn at(name: &str, integrations: &[&str], clock: std::sync::Arc<crate::ManualClock>) -> UnreadHub {
        UnreadHub::told(name, integrations, clock, None).await
    }

    /// [`UnreadHub::at`], told which features it offers.
    pub(crate) async fn told(name: &str, integrations: &[&str], clock: std::sync::Arc<crate::ManualClock>, features: Option<&str>) -> UnreadHub {
        let (dir, hub, owner) = crate::remote_mcp_oauth::tests::a_hub_told(name, None, clock, features).await;
        let made = async |id: String, name: &str, args: Value| match send_wiped(&hub, &owner, &id, json!({ "name": name, "args": args })).await {
            pill_proto::Output::Created { row } => row.id,
            _ => String::new(),
        };
        let node: NodeId = made("pair".into(), "node.pair", json!({ "name": "Studio", "public_key": crate::keys::digest("a-studios-key") })).await.parse().unwrap();
        let project: pill_proto::ProjectId = made("project".into(), "project.create", json!({ "name": "Ops" })).await.parse().unwrap();
        let thread: ThreadId = made("thread".into(), "thread.create", json!({ "title": "look", "project": project, "target": format!("node:{node}") })).await.parse().unwrap();
        for integration in integrations {
            made(format!("connect-{integration}"), "integration.connect", json!({ "integration_id": integration, "default_node": node })).await;
            let profile = made(format!("add-{integration}"), "integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "capability_tier": "standard" })).await;
            let found = pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), ProfileAuthState::Ok, None);
            hub.record.hub(format!("found-{integration}"), Command::HubIntegrationProfileChecked(found)).await.unwrap();
            made(format!("access-{integration}"), "integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": "standard" })).await;
        }
        UnreadHub { hub, node, project, thread, owner, dir }
    }

    /// What the owner does: the id of what it made, if anything.
    pub(crate) async fn owner(&self, id: &str, name: &str, args: Value) -> String {
        match send_wiped(&self.hub, &self.owner, id, json!({ "name": name, "args": args })).await {
            pill_proto::Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    /// Its one profile of `integration` (`work`), by id.
    pub(crate) async fn profile(&self, integration: &'static str) -> String {
        self.hub.record.read(move |store| store.integration_profiles_of(integration)).await.unwrap().remove(0).id.to_string()
    }

    /// The hub's check finds `profile` in `state`, for `reason`.
    pub(crate) async fn finds(&self, id: &str, profile: &str, state: ProfileAuthState, reason: Option<&str>) {
        let found = pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), state, reason.map(str::to_owned));
        self.hub.record.hub(id.to_owned(), Command::HubIntegrationProfileChecked(found)).await.unwrap();
    }

    /// A thread of Personal & Home on the same machine, given nothing.
    pub(crate) async fn outsider(&self) -> ThreadId {
        self.owner("outsider", "thread.create", json!({ "title": "Morning things", "target": format!("node:{}", self.node) })).await.parse().unwrap()
    }

    /// What `read` says while the one row of `integration` in `table`
    /// does not read.
    pub(crate) async fn spoiled<T>(&self, table: &'static str, integration: &str, read: impl std::future::Future<Output = T>) -> T {
        let path = self.hub.config.record_path();
        let set = |body: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = {body} WHERE integration_id = '{integration}'"));
        set("'~' || body");
        let whole = self.hub.record.read(move |store| match table {
            Unread::CONNECTIONS => store.all::<IntegrationConnectionRow>().map(|rows| rows.len()),
            Unread::PROFILES => store.all::<IntegrationProfileRow>().map(|rows| rows.len()),
            _ => store.all::<pill_proto::IntegrationAccessPolicy>().map(|rows| rows.len()),
        });
        assert!(whole.await.is_err(), "{integration}'s {table}: the premise, the whole table does not read");
        let said = read.await;
        set("substr(body, 2)");
        said
    }

    /// What `read` says while the row `id` of `table` does not read: one
    /// that is no integration's own.
    pub(crate) async fn spoiled_row<T>(&self, table: &str, id: &str, read: impl std::future::Future<Output = T>) -> T {
        let path = self.hub.config.record_path();
        let set = |body: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = {body} WHERE id = '{id}'"));
        set("'~' || body");
        let said = read.await;
        set("substr(body, 2)");
        said
    }

    /// What `read` says while the store has no `table`.
    pub(crate) async fn without<T>(&self, table: &str, read: impl std::future::Future<Output = T>) -> T {
        let raw = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute_batch(&format!("PRAGMA legacy_alter_table = ON; ALTER TABLE {table} RENAME TO its_away")).unwrap();
        let said = read.await;
        raw.execute_batch(&format!("ALTER TABLE its_away RENAME TO {table}")).unwrap();
        said
    }

    pub(crate) async fn end(self) {
        self.hub.stop().await;
        let _ = std::fs::remove_dir_all(self.dir);
    }
}
