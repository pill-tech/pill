//! The record as the hub keeps it: a real `pill-record` store in memory,
//! its clock moved only by the test, and short ways to say the commands a
//! test sets its scene up with (as `pill/crates/record/tests/common` does).
//!
//! Determinism: the store takes its time from here, never the wall clock.
//! Its ids carry random bits, so nothing here hands an id to tear: a test
//! names its threads `t1`, `t2`, … and its turns by the order it first saw
//! them. Every command moves the clock on by a millisecond, so ids made by
//! different commands sort by time, as their revisions do.

use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};

pub const MINUTE: Millis = 60_000;

/// Tuesday 17 Nov 2026, 09:00 UTC, as the record's own tests start.
pub const START: Millis = 1_794_873_600_000 + 9 * 60 * MINUTE;

pub struct Rec {
    pub store: SqliteStore,
    pub owner: MemberId,
    pub now: Millis,
    sent: u64,
}

impl Rec {
    pub fn new() -> Result<Rec, String> {
        let mut store = SqliteStore::in_memory().map_err(|e| format!("an in-memory record: {e}"))?;
        let owner = store.init("A workspace", "The owner", START).map_err(|e| format!("a workspace: {e}"))?;
        Ok(Rec { store, owner, now: START, sent: 0 })
    }

    pub fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    pub fn agent(thread: &ThreadId) -> Actor {
        Actor::Thread { thread: thread.clone() }
    }

    pub fn pass(&mut self, by: Millis) {
        self.now += by;
    }

    /// Applies a command at the record's time, then moves the clock on by a
    /// millisecond.
    pub fn send(&mut self, actor: Actor, command: Command) -> Result<Applied, Rejected> {
        self.sent += 1;
        let envelope = Envelope::new(format!("c{}", self.sent), actor, command);
        let applied = self.store.apply(&envelope, self.now);
        self.now += 1;
        applied
    }

    /// A command the scene needs: refused, the trial cannot start.
    pub fn ok(&mut self, actor: Actor, command: Command) -> Result<Applied, String> {
        let name = command.name();
        self.send(actor, command).map_err(|rejected| format!("`{name}` was refused while setting the scene: {rejected}"))
    }

    pub fn hub(&mut self, command: Command) -> Result<Applied, Rejected> {
        self.send(Actor::Hub, command)
    }

    /// A command the hub sends under an id of its own making, as it does
    /// for what a node said (`turn-begun:{thread}:{seq}`): sent again under
    /// the same id, the record answers as it did the first time
    /// (`replayed`), and nothing changes.
    pub fn hub_as(&mut self, id: String, command: Command) -> Result<Applied, Rejected> {
        let envelope = Envelope::new(id, Actor::Hub, command);
        let applied = self.store.apply(&envelope, self.now);
        self.now += 1;
        applied
    }

    /// A machine paired with the hub and running it, as a hub on a Mac has,
    /// switched on, and its place, which runs `at_once` turns at once and
    /// queues the rest: the node a turn it began runs on (the record lets
    /// such a turn in only at that node's own places).
    pub fn local_node(&mut self, name: &str, at_once: u32) -> Result<(NodeId, PlaceId), String> {
        let applied = self.ok(self.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", "51".repeat(32)) }))?;
        let node: NodeId = made(&applied)?;
        self.hub(Command::HubLocalNode(HubLocalNode { node: node.clone() })).map_err(|r| format!("`hub.local_node` was refused: {r}"))?;
        self.ok(self.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some(name.into()) }))?;
        let place = self
            .store
            .all::<Place>()
            .map_err(|e| format!("places: {e}"))?
            .into_iter()
            .find(|p| p.kind == PlaceKind::Node && p.location == Where::Here)
            .map(|p| p.id)
            .ok_or_else(|| "switching the hub's node on makes its place".to_owned())?;
        let update = PlaceUpdate {
            place: place.clone(),
            name: None,
            kind: None,
            at_once: Some(at_once),
            when_full: Some(WhenFull::Queue),
            state: None,
            keeps_idle: None,
            updates: None,
            clear_keeps_idle: false,
            region: None,
        };
        self.ok(self.member(), Command::PlaceUpdate(update))?;
        Ok((node, place))
    }

    /// The hub's sweep (lapsed leases, queue upkeep) at the record's time.
    pub fn tick(&mut self) -> Result<Vec<Event>, String> {
        self.store.tick(self.now).map_err(|e| format!("the hub's tick: {e}"))
    }

    pub fn thread(&self, id: &ThreadId) -> Option<Thread> {
        self.store.find::<Thread>(id.as_str()).ok().flatten()
    }

    pub fn item(&self, id: &ItemId) -> Option<Item> {
        self.store.find::<Item>(id.as_str()).ok().flatten()
    }

    pub fn project(&mut self, name: &str) -> Result<ProjectId, String> {
        let applied = self.ok(
            self.member(),
            Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None }),
        )?;
        made(&applied)
    }

    pub fn outcome(&mut self, project: &ProjectId, title: &str) -> Result<OutcomeId, String> {
        let applied = self.ok(
            self.member(),
            Command::OutcomeCreate(OutcomeCreate { id: None, project: project.clone(), parent: None, title: title.into(), rank: None }),
        )?;
        made(&applied)
    }

    /// The first discussion with the project's Hive, started now.
    pub fn hive(&mut self, project: &ProjectId) -> Result<ThreadId, String> {
        let applied = self.ok(self.member(), Command::ThreadCreate(new_thread(Some(project), "Hive")))?;
        made(&applied)
    }

    /// One of the two roles a project starts with.
    pub fn project_role(&self, project: &ProjectId, kind: ProjectRole) -> Result<RoleId, String> {
        self.store
            .all::<Role>()
            .map_err(|e| format!("roles: {e}"))?
            .into_iter()
            .find(|role| role.project_role == Some(kind) && role.scope == Scope::Project { project: project.clone() })
            .map(|role| role.id)
            .ok_or_else(|| "a project starts with its Hive and its workhorse".to_owned())
    }

    /// A thread in a role, started by its project's Hive.
    pub fn thread_in(&mut self, project: &ProjectId, hive: &ThreadId, role: &RoleId, title: &str) -> Result<ThreadId, String> {
        let mut create = new_thread(Some(project), title);
        create.role = Some(role.clone());
        let applied = self.ok(Rec::agent(hive), Command::ThreadCreate(create))?;
        made(&applied)
    }

    /// A workspace role, as an older record brought over has and only the
    /// hub writes.
    pub fn role(&mut self, name: &str, model: Option<&str>) -> Result<RoleId, String> {
        let role = RoleCreate {
            stuck_if_silent: None,
            id: None,
            scope: Scope::Workspace,
            name: name.into(),
            model: model.map(Into::into),
            harness: None,
            source: None,
            effort: None,
            speed: None,
            fallbacks: Vec::new(),
            picks_up: PicksUp::default(),
            may_decide: Vec::new(),
            may_use: MayUse::default(),
            drafts_outward: false,
            asks_first: None,
            at_once: None,
            compact: Compact::default(),
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            text: String::new(),
            auto_dispatch: None,
            reads_only: false,
            target: None,
        };
        let applied = self.hub(Command::RoleCreate(role)).map_err(|r| format!("`role.create` was refused: {r}"))?;
        made(&applied)
    }

    pub fn only_place(&mut self, project: &ProjectId, place: &PlaceId) -> Result<(), String> {
        self.ok(
            self.member(),
            Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads: Some(vec![PlaceSwitch { place: place.clone(), on: true }]), jobs: None, job_box: None }),
        )?;
        Ok(())
    }

    /// A model that is up, served by a key account a harness runs on.
    pub fn model(&mut self, name: &str) -> Result<(), String> {
        let account = "the main account";
        self.ok(
            self.member(),
            Command::AccountAdd(AccountAdd {
                name: account.into(),
                provider: "a provider".into(),
                kind: AccountKind::Key,
                plan: String::new(),
                format: "messages".into(),
                address: "https://models.example".into(),
                credential: format!("the key of {account}"),
                key_in: None,
                models: Default::default(),
                billed_by_use: false,
                serves: Serves::Any,
                key: None,
            }),
        )?;
        self.ok(
            self.member(),
            Command::HarnessAdd(HarnessAdd { name: "a harness".into(), icon: None, version: "1".into(), from: String::new(), settings: Default::default(), available: false }),
        )?;
        self.ok(
            self.member(),
            Command::HarnessSetAuth(HarnessSetAuth { harness: "a harness".into(), mode: AuthMode::Api, provider: Some(account.into()) }),
        )?;
        self.ok(
            self.member(),
            Command::ModelAdd(ModelAdd { name: name.into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec![account.into()] }),
        )?;
        Ok(())
    }

    /// An item under an outcome that any agent may claim and that closes
    /// when its holder says so.
    pub fn task(&mut self, outcome: &OutcomeId, title: &str) -> Result<ItemId, String> {
        let file = ItemFile {
            target: None,
            id: None,
            project: None,
            outcome: Some(outcome.clone()),
            thread: None,
            title: title.into(),
            body: String::new(),
            rank: None,
            holder: Some(Holder::Agent { role: None }),
            closes_on: ClosesOn::Manual,
            waits_on: Vec::new(),
            gate: Vec::new(),
            things: Vec::new(),
            source: None,
            claim: None,
            max_runs: None,
            place: None,
            paths: Vec::new(),
            repo: None,
            auto_dispatch: None,
            lanes: Vec::new(),
            touches: Vec::new(),
            retention_sources: Vec::new(),
        };
        let applied = self.ok(self.member(), Command::ItemFile(file))?;
        match applied.output {
            Output::Filed { item, .. } => Ok(item),
            other => Err(format!("filing gave {other:?}")),
        }
    }
}

/// The id of the row a command made.
pub fn made<T: std::str::FromStr>(applied: &Applied) -> Result<T, String> {
    let id = match &applied.output {
        Output::Created { row } => &row.id,
        Output::Audited { row: Some(row), .. } => &row.id,
        other => return Err(format!("the command made no row: {other:?}")),
    };
    id.parse().map_err(|_| format!("{id} is not of the kind asked for"))
}

pub fn new_thread(project: Option<&ProjectId>, title: &str) -> ThreadCreate {
    ThreadCreate {
        target: None,
        id: None,
        project: project.cloned(),
        title: title.into(),
        ask: None,
        role: None,
        model: None,
        harness: None,
        source: None,
        place: None,
        anywhere: false,
        paths: Vec::new(),
        origin: None,
        parent: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        folder: None,
        effort: None,
        speed: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        handoff: None,
        handoff_post: None,
    }
}

/// A short name for a value the record made (a turn): the order a trial
/// first saw it, so a snapshot or a reply never carries a random id.
#[derive(Default)]
pub struct Names<K> {
    seen: Vec<K>,
    prefix: &'static str,
}

impl<K: PartialEq + Clone> Names<K> {
    pub fn new(prefix: &'static str) -> Self {
        Names { seen: Vec::new(), prefix }
    }

    pub fn name(&mut self, key: &K) -> String {
        let at = match self.seen.iter().position(|k| k == key) {
            Some(at) => at,
            None => {
                self.seen.push(key.clone());
                self.seen.len() - 1
            }
        };
        format!("{}{}", self.prefix, at + 1)
    }

    /// The name already given, if any (read-only, for `observe`).
    pub fn known(&self, key: &K) -> Option<String> {
        self.seen.iter().position(|k| k == key).map(|at| format!("{}{}", self.prefix, at + 1))
    }
}

impl Rec {
    /// The workspace's sandbox providers, in the order it keeps them.
    pub fn providers(&self) -> Vec<SandboxProvider> {
        self.store.find::<Workspace>(WORKSPACE_KEY).ok().flatten().map(|w| w.sandbox_providers).unwrap_or_default()
    }

    /// An integrated sandbox provider (`boat.dev`, `modal.com`, …), sent
    /// heavy jobs or not.
    pub fn sandbox_provider(&mut self, plugin: &str, heavy: bool) -> Result<SandboxProviderId, String> {
        let add: SandboxProviderAdd = serde_json::from_value(serde_json::json!({ "kind": "integrated", "plugin": plugin, "use_for_heavy_jobs": heavy }))
            .map_err(|e| format!("a provider's add: {e}"))?;
        self.ok(self.member(), Command::SandboxProviderAdd(add))?;
        self.providers().into_iter().find(|p| p.plugin == plugin).map(|p| p.id).ok_or_else(|| format!("{plugin} was added but is not there"))
    }

    /// Changes a provider in place, as Settings → Places does (`fields`:
    /// what `sandbox_provider.update` takes beside `provider`).
    pub fn update_provider(&mut self, provider: &SandboxProviderId, fields: serde_json::Value) -> Result<Applied, Rejected> {
        let mut args = fields;
        args["provider"] = serde_json::json!(provider);
        let update: SandboxProviderUpdate = serde_json::from_value(args).map_err(|e| Rejected::Invalid { reason: format!("an update: {e}") })?;
        let actor = self.member();
        self.send(actor, Command::SandboxProviderUpdate(update))
    }

    pub fn job(&self, id: &JobId) -> Option<Job> {
        self.store.find::<Job>(id.as_str()).ok().flatten()
    }
}
