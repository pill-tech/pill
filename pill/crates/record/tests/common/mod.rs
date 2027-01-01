//! A small world for tests: a store, an owner, a clock that only moves when
//! told to, and short ways to say common commands.

#![allow(dead_code)]

use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};

pub const MINUTE: Millis = 60_000;
pub const HOUR: Millis = 60 * MINUTE;
pub const DAY: Millis = 24 * HOUR;

/// Tuesday 17 Nov 2026, 09:00 UTC.
pub const START: Millis = 1_794_873_600_000 + 9 * HOUR;

pub struct World {
    pub store: SqliteStore,
    pub owner: MemberId,
    pub now: Millis,
    sent: u64,
}

impl World {
    pub fn new() -> World {
        World::with(SqliteStore::in_memory().expect("an in-memory store opens"))
    }

    pub fn with(mut store: SqliteStore) -> World {
        let owner = store
            .init("A workspace", "The owner", START)
            .expect("an empty store takes a workspace");
        World {
            store,
            owner,
            now: START,
            sent: 0,
        }
    }

    pub fn member(&self) -> Actor {
        Actor::Member {
            member: self.owner.clone(),
        }
    }

    pub fn agent(thread: &ThreadId) -> Actor {
        Actor::Thread {
            thread: thread.clone(),
        }
    }

    /// Lets time pass.
    pub fn pass(&mut self, by: Millis) {
        self.now += by;
    }

    pub fn envelope(&mut self, actor: Actor, command: Command) -> Envelope {
        self.sent += 1;
        Envelope::new(format!("c{}", self.sent), actor, command)
    }

    pub fn send(&mut self, actor: Actor, command: Command) -> Result<Applied, Rejected> {
        let envelope = self.envelope(actor, command);
        self.store.apply(&envelope, self.now)
    }

    /// Applies a command that must be accepted.
    pub fn ok(&mut self, actor: Actor, command: Command) -> Applied {
        let name = command.name();
        match self.send(actor, command) {
            Ok(applied) => applied,
            Err(rejected) => panic!("`{name}` was refused: {rejected} ({rejected:?})"),
        }
    }

    /// Applies a command that must be refused.
    pub fn refused(&mut self, actor: Actor, command: Command) -> Rejected {
        let name = command.name();
        match self.send(actor, command) {
            Ok(applied) => panic!("`{name}` was accepted: {:?}", applied.output),
            Err(rejected) => rejected,
        }
    }

    /// A thread's role change that is a member's alone (its model,
    /// harness, limits or permissions): never applied by the thread, but
    /// asked of the member as a change his yes applies. The role is left
    /// as it was, and the ask is answered No here, so nothing waits on him
    /// after and the role is still as it was. The ask, answered.
    pub fn role_change_asked(&mut self, thread: &ThreadId, update: RoleUpdate) -> Ask {
        let role = update.role.clone();
        let before = self.store.find::<Role>(role.as_str()).expect("the store reads");
        let applied = self.ok(World::agent(thread), Command::RoleUpdate(update));
        let Output::Raised { ask } = applied.output else {
            panic!("a role's change that is the member's alone is asked of him: {:?}", applied.output)
        };
        assert!(
            matches!(&ask.parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. }),
            "an executable change: {:?}",
            ask.parts[0].spec
        );
        assert_eq!(self.store.find::<Role>(role.as_str()).expect("the store reads"), before, "changed before the member's yes");
        let member = self.member();
        self.ok(
            member,
            Command::AskAnswer(AskAnswer {
                retention_sources: Default::default(),
                note_files: Vec::new(),
                note_stored: Vec::new(),
                note_refs: Vec::new(),
                kept_files: Vec::new(),
                ask: ask.id.clone(),
                part: ask.parts[0].id.clone(),
                value: AnswerValue::No,
                through: "the app".into(),
                note: String::new(),
                expect_rev: None,
            }),
        );
        assert_eq!(self.store.find::<Role>(role.as_str()).expect("the store reads"), before, "a no changes nothing");
        self.ask(&ask.id)
    }

    pub fn tick(&mut self) -> Vec<Event> {
        self.store.tick(self.now).expect("the hub's tick runs")
    }

    pub fn project(&mut self, name: &str) -> ProjectId {
        let applied = self.ok(
            self.member(),
            Command::ProjectCreate(ProjectCreate {
                id: None,
                name: name.into(),
                icon: None,
                description: None,
                metadata: None,
                setup_thread: None,
                rank: None,
                hive: None,
                workhorse: None,
            }),
        );
        let project: ProjectId = made(&applied);
        // Every project opens on its Project setup discussion, its Hive
        // woken on the hub's opening (`project_setup.rs` holds that). A
        // test's world starts with none, as projects did before, so its
        // own discussions and turns are the only ones there.
        self.without_setup(&project);
        project
    }

    /// Removes `project`'s Project setup discussion, and what waits in it.
    pub fn without_setup(&mut self, project: &ProjectId) {
        let setup = self
            .store
            .find::<Project>(project.as_str())
            .expect("the store reads")
            .and_then(|p| p.setup_thread);
        if let Some(setup) = setup {
            self.ok(self.member(), Command::ThreadRemove(ThreadRemove { thread: setup, only_if_empty: false }));
        }
    }

    pub fn outcome(&mut self, project: &ProjectId, title: &str) -> OutcomeId {
        self.part(project, None, title)
    }

    pub fn part(
        &mut self,
        project: &ProjectId,
        parent: Option<&OutcomeId>,
        title: &str,
    ) -> OutcomeId {
        let applied = self.ok(
            self.member(),
            Command::OutcomeCreate(OutcomeCreate {
                id: None,
                project: project.clone(),
                parent: parent.cloned(),
                title: title.into(),
                rank: None,
            }),
        );
        made(&applied)
    }

    /// A thread that works. Outside a project the member starts it, and it
    /// has no role; in a project its Hive starts it, as a workhorse.
    pub fn thread(&mut self, project: Option<&ProjectId>, title: &str) -> ThreadId {
        match project {
            None => made(&self.ok(
                self.member(),
                Command::ThreadCreate(new_thread(None, title)),
            )),
            Some(project) => {
                let workhorse = self.project_role(project, ProjectRole::Workhorse);
                self.thread_in(project, &workhorse, title)
            }
        }
    }

    /// A discussion the member starts in a project: it is with Hive.
    pub fn discussion(&mut self, project: &ProjectId, title: &str) -> ThreadId {
        made(&self.ok(
            self.member(),
            Command::ThreadCreate(new_thread(Some(project), title)),
        ))
    }

    /// A role of the workspace, as a member makes it.
    pub fn role(&mut self, name: &str, set: impl FnOnce(&mut RoleCreate)) -> RoleId {
        let mut role = RoleCreate {
            stuck_if_silent: None,
            id: None,
            scope: Scope::Workspace,
            name: name.into(),
            model: None,
            harness: None,
            effort: None,
            fallbacks: Vec::new(),
            picks_up: PicksUp::default(),
            may_decide: Vec::new(),
            may_use: MayUse::default(),
            drafts_outward: false,
            asks_first: None,
            at_once: None,
            compact: Compact::default(),
            text: String::new(),
            auto_dispatch: None,
            reads_only: false,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        };
        set(&mut role);
        // Roles are a project's; a workspace role is what an older record
        // brought over has, and only the hub writes one.
        if matches!(role.scope, Scope::Workspace) {
            return made(&self.hub(Command::RoleCreate(role)).expect("the hub writes a workspace role"));
        }
        made(&self.ok(self.member(), Command::RoleCreate(role)))
    }

    /// A discussion with the project's Hive: the first the member started
    /// in it, started now if there is none. Hive is not one thread; any
    /// discussion in the project's Hive role is Hive.
    pub fn hive(&mut self, project: &ProjectId) -> ThreadId {
        let role = self.project_role(project, ProjectRole::Hive);
        let mut discussions: Vec<Thread> = self
            .store
            .all::<Thread>()
            .expect("the store reads")
            .into_iter()
            .filter(|t| t.project.as_ref() == Some(project) && t.role.as_ref() == Some(&role) && !t.origin.is_hidden_hub() && t.parent.is_none())
            .collect();
        discussions.sort_by_key(|t| t.created_rev);
        match discussions.into_iter().next() {
            Some(thread) => thread.id,
            None => self.discussion(project, "Hive"),
        }
    }

    /// One of the two roles the project started with.
    pub fn project_role(&self, project: &ProjectId, kind: ProjectRole) -> RoleId {
        self.store
            .all::<Role>()
            .expect("the store reads")
            .into_iter()
            .find(|role| {
                role.project_role == Some(kind)
                    && role.scope
                        == Scope::Project {
                            project: project.clone(),
                        }
            })
            .map(|role| role.id)
            .expect("every project starts with its hive and its workhorse")
    }

    /// A thread in a role, started by its project's Hive. The member picks
    /// no role.
    pub fn thread_in(&mut self, project: &ProjectId, role: &RoleId, title: &str) -> ThreadId {
        let hive = self.hive(project);
        let mut thread = new_thread(Some(project), title);
        thread.role = Some(role.clone());
        made(&self.ok(World::agent(&hive), Command::ThreadCreate(thread)))
    }

    pub fn place(&mut self, name: &str, at_once: u32) -> PlaceId {
        let applied = self.ok(
            self.member(),
            Command::PlaceAdd(PlaceAdd { region: None, reach: None, 
                kind: PlaceKind::Node,
                id: None,
                keeps_idle: None,
                updates: None,
                provider: String::new(),
                name: name.into(),
                location: Where::Here,
                at_once,
                when_full: WhenFull::Queue,
            }),
        );
        made(&applied)
    }

    /// Pairs a machine; the record makes its place.
    pub fn machine(&mut self, name: &str) -> NodeId {
        let key = name.bytes().fold(0u64, |sum, b| sum.wrapping_mul(131).wrapping_add(b as u64));
        made(&self.ok(
            self.member(),
            Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{key:064x}") }),
        ))
    }

    /// Where a contact that runs only isolated may run
    /// (`Contact::requires_isolated_runtime`): the Isolated VM of a machine
    /// of its own, paired the first time it is asked for.
    pub fn isolated_vm(&mut self) -> RunsAt {
        const NAME: &str = "VM host";
        if let Some(node) = self.store.all::<Node>().expect("the store reads").into_iter().find(|n| n.name == NAME) {
            return RunsAt::Vm(node.id);
        }
        let node = self.machine(NAME);
        let report = pill_proto::vm::VmReport {
            available: true,
            reason: None,
            driver: pill_proto::vm::VmDriverKind::VirtualizationFramework,
            settings: pill_proto::vm::VmSettings::default(),
            active: Vec::new(),
        };
        self.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).expect("the hub says its VM");
        RunsAt::Vm(node)
    }

    /// Where a contact of `tier` runs in a test: at `place`, or for a tier
    /// that runs only isolated, in [`World::isolated_vm`].
    pub fn runs_at_for(&mut self, tier: Tier, place: &PlaceId) -> RunsAt {
        let caps = Capabilities::preset(tier).unwrap_or_default();
        match requires_isolated_runtime(tier, &caps) {
            true => self.isolated_vm(),
            false => RunsAt::Place(place.clone()),
        }
    }

    /// A resource the member adds, reaching everywhere (every open project
    /// and every thread outside projects, never a sealed compartment).
    pub fn resource(&mut self, name: &str, at_once: u32) -> ResourceId {
        self.resource_reaching(name, at_once, None)
    }

    /// A resource the member adds that reaches every wall there is now:
    /// every project by name (sealed ones too) and every thread outside
    /// projects, so any thread or job of them, a straddler's too, may take
    /// it or wait for it.
    pub fn resource_for_every_wall(&mut self, name: &str, at_once: u32) -> ResourceId {
        let projects: Vec<ProjectId> = self.store.all::<Project>().unwrap().into_iter().map(|p| p.id).collect();
        let reach = Reach { projects: ProjectReach::Only { projects }, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
        self.resource_reaching(name, at_once, Some(reach))
    }

    /// A resource the member adds with the reach given (none: everywhere).
    pub fn resource_reaching(&mut self, name: &str, at_once: u32, reach: Option<Reach>) -> ResourceId {
        let applied = self.ok(
            self.member(),
            Command::ResourceAdd(ResourceAdd {
                id: None,
                name: name.into(),
                at_once,
                stock: None,
                reach,
            }),
        );
        made(&applied)
    }

    /// Files an item and says where the report ended up.
    pub fn file(&mut self, actor: Actor, file: ItemFile) -> (ItemId, FiledAs) {
        let applied = self.ok(actor, Command::ItemFile(file));
        match applied.output {
            Output::Filed { item, how, .. } => (item, how),
            other => panic!("filing gave {other:?}"),
        }
    }

    pub fn item(&self, id: &ItemId) -> Item {
        self.store
            .find::<Item>(id.as_str())
            .expect("the store reads")
            .unwrap_or_else(|| panic!("{id} is not in the record"))
    }

    pub fn ask(&self, id: &AskId) -> Ask {
        self.store
            .find::<Ask>(id.as_str())
            .expect("the store reads")
            .unwrap_or_else(|| panic!("{id} is not in the record"))
    }

    pub fn status(&self, id: &ItemId) -> Option<Status> {
        self.store
            .item_status(id, self.now)
            .expect("the store reads")
            .map(|s| s.status)
    }

    pub fn claim(
        &mut self,
        thread: &ThreadId,
        item: &ItemId,
        lease: Millis,
    ) -> Result<Applied, Rejected> {
        self.send(
            World::agent(thread),
            Command::ItemClaim(ItemClaim {
                item: item.clone(),
                thread: Some(thread.clone()),
                lease,
            }),
        )
    }

    pub fn renew(
        &mut self,
        thread: &ThreadId,
        item: &ItemId,
        lease: Millis,
    ) -> Result<Applied, Rejected> {
        self.send(
            World::agent(thread),
            Command::ItemRenew(ItemClaim {
                item: item.clone(),
                thread: Some(thread.clone()),
                lease,
            }),
        )
    }

    /// A member says an item that closes by hand is done.
    pub fn close(&mut self, item: &ItemId, note: &str) -> Applied {
        self.ok(
            self.member(),
            Command::ItemClose(ItemClose {
                retention_sources: Default::default(),
                item: item.clone(),
                proof: ProofOf::Manual { note: note.into() },
                version: None,
                epoch: None,
                result: None,
                tags: Vec::new(),
            }),
        )
    }

    /// A key account, added once however often it is asked for. Its key is
    /// in the hub's store; the record has the name it is kept under.
    pub fn account(&mut self, name: &str) {
        if self.store.find::<Account>(name).unwrap().is_some() {
            return;
        }
        self.ok(
            self.member(),
            Command::AccountAdd(AccountAdd {
                name: name.into(),
                provider: "a provider".into(),
                kind: AccountKind::Key,
                plan: String::new(),
                format: "messages".into(),
                address: "https://models.example".into(),
                credential: format!("the key of {name}"),
                key_in: None,
                models: Default::default(),
                billed_by_use: false,
                serves: Serves::Any,
                key: None,
            }),
        );
    }

    /// The key account `account` serves turns of a harness: `a harness`,
    /// added and routed to it, as the gateway routes a harness to the one
    /// API provider it runs on. A model served by an account no harness
    /// runs on has no harness to run in.
    pub fn runs_on(&mut self, account: &str) {
        self.harness("a harness");
        self.ok(
            self.member(),
            Command::HarnessSetAuth(HarnessSetAuth { harness: "a harness".into(), mode: pill_proto::AuthMode::Api, provider: Some(account.into()) }),
        );
    }

    /// A harness, added once however often it is asked for.
    pub fn harness(&mut self, name: &str) {
        if self.store.find::<Harness>(name).unwrap().is_some() {
            return;
        }
        self.ok(
            self.member(),
            Command::HarnessAdd(HarnessAdd {
                name: name.into(),
                icon: None,
                version: "1".into(),
                from: String::new(),
                settings: Default::default(),
                available: false,
            }),
        );
    }

    pub fn hub(&mut self, command: Command) -> Result<Applied, Rejected> {
        self.send(Actor::Hub, command)
    }
}

/// The id of the row a command made.
pub fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().expect("the id is of the kind asked for"),
        Output::Audited { row: Some(row), .. } => row.id.parse().expect("the id is of the kind asked for"),
        Output::Raised { ask } => ask
            .id
            .as_str()
            .parse()
            .expect("the id is of the kind asked for"),
        other => panic!("the command made no row: {other:?}"),
    }
}

/// The newest audit entry `pick` keeps: by the revision it was written at,
/// then its id. Never by `at`, which a `World` keeps the same across
/// commands (leaving the pick to the store's scan order), nor by `rev`,
/// which undoing an entry moves on.
pub fn latest_audit(w: &World, pick: impl Fn(&AuditEntry) -> bool) -> Option<AuditEntry> {
    w.store.all::<AuditEntry>().unwrap().into_iter().filter(|e| pick(e)).max_by_key(|e| (e.created_rev, e.id.as_str().to_owned()))
}

/// The latest change made by `command` not undone yet.
pub fn latest_change(w: &World, command: &str) -> AuditId {
    latest_audit(w, |e| e.command == command && e.undone_at.is_none()).unwrap_or_else(|| panic!("no {command} audited")).id
}

/// The member undoes audited change `entry`.
pub fn undo_change(w: &mut World, entry: AuditId) -> Applied {
    w.ok(w.member(), Command::AssistantAuditUndo(AuditUndo { entry }))
}

/// The member undoes the latest change made by `command` not undone yet.
pub fn undo_last(w: &mut World, command: &str) -> Applied {
    let entry = latest_change(w, command);
    undo_change(w, entry)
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
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    }
}

/// An item under an outcome that closes when its holder says so.
pub fn item_under(outcome: &OutcomeId, title: &str) -> ItemFile {
    ItemFile {
        retention_sources: Default::default(),
        target: None,
        id: None,
        project: None,
        outcome: Some(outcome.clone()),
        thread: None,
        title: title.into(),
        body: String::new(),
        rank: None,
        holder: None,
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
    }
}

pub fn about(key: &str) -> ThingName {
    ThingName {
        key: key.into(),
        kind: String::new(),
        source: String::new(),
        title: None,
        url: None,
        relation: String::new(),
    }
}

pub fn waits_on_item(item: &ItemId) -> NewWait {
    NewWait {
        on: WaitOn::Item { item: item.clone() },
        stuck_after: None,
        when: None,
        on_skip: Default::default(),
    }
}

pub fn events_of(events: &[Event], kind: EventKind) -> Vec<&Event> {
    events.iter().filter(|e| e.kind == kind).collect()
}

/// An answer with the turn's id left out, for comparing with one written
/// out by hand: the id is made by the record.
pub fn turn_aside(output: Output) -> Output {
    match output {
        Output::Queued { who, waits_for, .. } => Output::Queued {
            who,
            waits_for,
            turn: None,
        },
        other => other,
    }
}

/// Each section of the state read alone (`section`) says, row for row, what
/// the whole `digest` read for the same caller, asked for the same page, does.
pub fn sections_agree(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>, asked: &pill_proto::reads::CheckInStateArgs, digest: &pill_record::CheckInDigest) {
    assert_eq!(w.store.check_in_ledger_filtered(project, w.now, caller).unwrap(), digest.ledger, "ledger");
    let (recovery, count) = w.store.check_in_needs_recovery_filtered(project, w.now, caller).unwrap();
    assert_eq!((&recovery, count), (&digest.needs_recovery, digest.needs_recovery_count), "needs_recovery");
    let alone = w.store.check_in_stalled_filtered(project, w.now, caller, None).unwrap();
    assert_eq!((&alone.stalled, alone.stalled_count, alone.failed_count), (&digest.stalled, digest.stalled_count, digest.failed_count), "stalled");
    assert_eq!((&alone.job_held, alone.job_held_count), (&digest.job_held, digest.job_held_count), "stalled: job_held");
    assert_eq!((&alone.stuck, alone.stuck_count, alone.nudge_after_ms), (&digest.stuck, digest.stuck_count, digest.nudge_after_ms), "stalled: stuck");
    let alone = w.store.check_in_roles_filtered(project, w.now, caller).unwrap();
    assert_eq!((&alone.roles, alone.free_slots, &alone.lanes), (&digest.roles, digest.free_slots, &digest.lanes), "roles");
    let alone = w.store.check_in_ready_filtered(project, w.now, caller, asked).unwrap();
    assert_eq!(alone.ready, digest.ready, "ready");
    let counts = alone.counts;
    assert_eq!(
        [counts.ready_count, counts.ready_actionable_count, counts.ready_noted_count, counts.ready_held_count, counts.ready_conflicted_count],
        [digest.ready_count, digest.ready_actionable_count, digest.ready_noted_count, digest.ready_held_count, digest.ready_conflicted_count],
        "ready: counts"
    );
    match &digest.ready_page {
        Some(page) => assert_eq!(&alone.page, page, "ready: page"),
        // Alone it is always paged: its first 24, as the plain digest names.
        None => assert_eq!((alone.page.ready_total_matching, alone.page.ready_offset, alone.page.ready_limit, alone.page.ready_has_more), (digest.ready_count, 0, 24, digest.ready_count > 24), "ready: page"),
    }
}

/// A contact kept as a record from before names were made safe on approval
/// holds them: `name` as it is, in their row, in their conversation's title,
/// its tag and every revision it is registered as, and in what was stored of
/// it. Written on disk, since no command keeps a title so any more.
pub fn kept_under(path: &std::path::Path, contact: &ContactId, thread: &ThreadId, name: &str) {
    let conn = rusqlite::Connection::open(path).unwrap();
    let doing = format!("Talks with {name} about dinner");
    let set = |sql: &str, with: &[&str]| conn.execute(sql, rusqlite::params_from_iter(with)).unwrap_or_else(|err| panic!("{sql}: {err}"));
    assert_eq!(set("UPDATE r_contact SET body = json_set(body, '$.name', ?2) WHERE id = ?1", &[contact.as_str(), name]), 1, "{contact} rewritten");
    assert_eq!(set("UPDATE r_thread SET body = json_set(body, '$.title', ?2) WHERE id = ?1", &[thread.as_str(), name]), 1, "{thread} rewritten");
    set("UPDATE r_thread SET body = json_set(body, '$.assistant.contact_name', ?2) WHERE id = ?1 AND json_type(body, '$.assistant') = 'object'", &[thread.as_str(), name]);
    assert_eq!(set("UPDATE thread_registry SET current_title = ?2, current_desc = ?3 WHERE thread_id = ?1", &[thread.as_str(), name, &doing]), 1, "{thread} is registered");
    for table in ["thread_registry_history", "thread_registry_fts"] {
        assert!(set(&format!("UPDATE {table} SET title = ?2, short_desc = ?3 WHERE thread_id = ?1"), &[thread.as_str(), name, &doing]) > 0, "{table} rewritten");
    }
    set("UPDATE assistant_memory SET contact_name = ?2 WHERE contact_id = ?1", &[contact.as_str(), name]);
}

/// Every text in an answer, keys aside: what its reader is told.
pub fn told<T: serde::Serialize>(answer: &T) -> Vec<String> {
    fn texts(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => out.push(text.clone()),
            serde_json::Value::Array(all) => all.iter().for_each(|v| texts(v, out)),
            serde_json::Value::Object(all) => all.values().for_each(|v| texts(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    texts(&serde_json::to_value(answer).unwrap(), &mut out);
    out
}
