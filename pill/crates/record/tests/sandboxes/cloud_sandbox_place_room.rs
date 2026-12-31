//! A run in a cloud sandbox takes none of a machine's `at_once`, and waits
//! for none of it (`itm_01M9W1KBCK6YJX48WYN1HDQ664`).
//!
//! - In a provider's pool sandbox (a paired node of a provider that runs no
//!   thread of its own, with no place): let in at no place on its first turn
//!   and every one after, its helpers too, however full the machines are.
//!   Every other gate holds: the hub, its project, its role's `at_once`.
//!   What it may not run (sealed work, or any once its provider is gone) is
//!   refused loudly where the hub places it, never left waiting.
//! - A helper of a turn on a machine is that machine's, wherever its
//!   parent's own target, set mid-turn, sends it next.
//! - Sealed work with no pool to be kept out of (its provider gone, or
//!   running no thread any more with none paired) is told no place reaches
//!   it, never that a shared sandbox does not.
//! - In a sandbox of its own: a place kept from before it ran there is let
//!   go of as its turn starts, however its target came to name the sandbox,
//!   so what waits for that machine runs.
//!
//! Run with `cargo test -p pill-record --test sandboxes cloud_sandbox_place_room::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

const SENDBLUE: &str = "dev.pill.sendblue";

/// The Mac runs one thread at once and is the only place the project
/// offers; `pool` runs jobs alone, its one sandbox (`pool_node`) paired;
/// `cloud` runs threads in sandboxes of their own.
struct Lab {
    w: World,
    project: ProjectId,
    mac: NodeId,
    at_mac: PlaceId,
    pool: SandboxProviderId,
    pool_node: NodeId,
    cloud: SandboxProviderId,
}

fn provider(w: &mut World, name: &str, capabilities: Option<SandboxCapabilities>) -> SandboxProviderId {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    ws.sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

fn pair(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })))
}

fn lab() -> Lab {
    let mut w = World::new();
    let pool = provider(&mut w, "Pool", None);
    let cloud = provider(&mut w, "Cloud", Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }));
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert!(!ws.sandbox_providers.iter().find(|p| p.id == pool).unwrap().supports_threads(), "the premise: Pool runs no thread of its own");
    let mac = pair(&mut w, "MacBook Pro", "1a");
    let at_mac = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).expect("its place").id;
    w.ok(
        w.member(),
        Command::PlaceUpdate(PlaceUpdate { region: None, place: at_mac.clone(), name: None, kind: None, at_once: Some(1), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false }),
    );
    let pool_node = pair(&mut w, "pool-1", "2b");
    w.hub(Command::HubNodeReported(NodeReported { node: pool_node.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(pool.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    assert!(w.store.all::<Place>().unwrap().iter().all(|p| p.node.as_ref() != Some(&pool_node)), "the premise: no place of its own");
    let project = w.project("Launch");
    let mut lab = Lab { w, project, mac, at_mac, pool, pool_node, cloud };
    let project = lab.project.clone();
    lab.offers_the_mac(&project);
    lab
}

impl Lab {
    fn offers_the_mac(&mut self, project: &ProjectId) {
        let threads = Some(vec![PlaceSwitch { place: self.at_mac.clone(), on: true }]);
        self.w.ok(self.w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads, jobs: None, job_box: None }));
    }

    fn in_pool(&self) -> ExecTarget {
        ExecTarget::Sandbox { provider: self.pool.clone() }
    }

    fn in_cloud(&self) -> ExecTarget {
        ExecTarget::Sandbox { provider: self.cloud.clone() }
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn thread(&mut self, title: &str) -> ThreadId {
        let project = self.project.clone();
        self.w.thread(Some(&project), title)
    }

    /// A thread whose own target is `target`.
    fn sent_to(&mut self, title: &str, target: ExecTarget) -> ThreadId {
        let thread = self.thread(title);
        self.target(&thread, Some(target));
        thread
    }

    fn target(&mut self, thread: &ThreadId, target: Option<ExecTarget>) {
        self.w.ok(self.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None }));
    }

    fn project_target(&mut self, target: Option<ExecTarget>) {
        self.w.ok(self.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: self.project.clone(), target }));
    }

    fn want(&mut self, thread: &ThreadId) -> Output {
        self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
    }

    /// Its turn starts, at `place`.
    fn runs(&mut self, thread: &ThreadId, place: Option<&PlaceId>, what: &str) {
        assert_eq!(self.want(thread), Output::Started, "{what}");
        let row = self.row(thread);
        assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, place), "{what}");
    }

    /// The hub says its running turn is on `node`.
    fn placed(&mut self, thread: &ThreadId, node: Option<&NodeId>) -> Result<Applied, Rejected> {
        let turn = self.row(thread).turn.expect("a turn, running");
        let sandbox_provider = node.is_none().then(|| self.cloud.clone());
        self.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: node.cloned(), harness: None, model: None, after: None, place: None, message: None, sandbox_provider, sandbox_workspace: None, in_vm: false, node_begun: false }))
    }

    fn ends(&mut self, thread: &ThreadId) {
        self.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }

    /// A thread that has run on the pool sandbox, and lives there, at rest.
    fn lives_in_pool(&mut self, title: &str, target: Option<ExecTarget>) -> ThreadId {
        let pool_node = self.pool_node.clone();
        let thread = match target {
            Some(target) => self.sent_to(title, target),
            None => self.thread(title),
        };
        self.runs(&thread, None, "let in at no place");
        self.placed(&thread, Some(&pool_node)).expect("the pool sandbox takes it");
        self.ends(&thread);
        assert_eq!(self.row(&thread).node.as_ref(), Some(&pool_node), "the premise: it lives on pool-1");
        thread
    }

    /// A thread that ran at the Mac's place and is at rest: its row still
    /// names that place, and no machine unless the hub said one (`lived`).
    fn was_at_the_mac(&mut self, title: &str, lived: bool) -> ThreadId {
        let (at_mac, mac) = (self.at_mac.clone(), self.mac.clone());
        let thread = self.thread(title);
        self.runs(&thread, Some(&at_mac), "at the Mac");
        if lived {
            self.placed(&thread, Some(&mac)).expect("on the Mac");
        }
        self.ends(&thread);
        let row = self.row(&thread);
        assert_eq!((row.place.as_ref(), row.node.as_ref()), (Some(&at_mac), lived.then_some(&mac)), "the premise: kept at the Mac's place");
        thread
    }

    /// The Mac is full: a thread runs there.
    fn fill_the_mac(&mut self) -> ThreadId {
        let at_mac = self.at_mac.clone();
        let busy = self.thread("On the Mac");
        self.runs(&busy, Some(&at_mac), "the Mac's one thread");
        busy
    }

    /// The Mac has room: another thread starts there, then ends.
    fn mac_has_room(&mut self, what: &str) {
        let at_mac = self.at_mac.clone();
        let next = self.thread("Next on the Mac");
        self.runs(&next, Some(&at_mac), what);
        self.ends(&next);
    }

    /// The Mac runs `at_once` threads at once.
    fn mac_runs(&mut self, at_once: u32) {
        let place = self.at_mac.clone();
        self.w.ok(self.w.member(), Command::PlaceUpdate(PlaceUpdate { region: None, place, name: None, kind: None, at_once: Some(at_once), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false }));
    }

    /// `provider`'s plugin says its sandboxes run no thread any more.
    fn runs_no_thread_now(&mut self, provider: &SandboxProviderId) {
        self.w
            .hub(Command::HubSandboxDescribed(SandboxDescribed { provider: provider.clone(), fields: SandboxFields::default(), capabilities: SandboxCapabilities::default(), resources: SandboxResources::default() }))
            .unwrap();
        let ws = self.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
        assert!(!ws.sandbox_providers.iter().find(|p| &p.id == provider).unwrap().supports_threads(), "the premise: it runs no thread now");
    }

    /// A server an agent of the project made, joined: a node with no place.
    fn agents_server(&mut self) -> NodeId {
        let integration = "hetzner-cloud";
        let digest = |n: &str| format!("sha256:{}", n.repeat(32));
        self.w.ok(
            self.w.member(),
            Command::IntegrationConnect(IntegrationConnect { integration_id: integration.into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() }),
        );
        self.w.ok(
            self.w.member(),
            Command::IntegrationProfileAdd(IntegrationProfileAdd {
                start_unchecked: false,
                integration_id: integration.into(),
                name: "Work".into(),
                slug: None,
                account_label: "ops".into(),
                host: None,
                node: None,
                capability_tier: CapabilityTier::Admin,
                git: None,
                provider: None,
                fields: Default::default(),
            }),
        );
        let ops = self.thread("Ops");
        self.w.ok(
            self.w.member(),
            Command::AgentNodeAttach(AgentNodeAttach {
                integration_id: integration.into(),
                profile: "work".into(),
                label: "Staging web".into(),
                purpose: "Serve the staging site".into(),
                external_id: None,
                transport: AgentManagedTransport::OutboundJoin,
                persistent: false,
                ssh: None,
                host_display: None,
                thread: Some(ops),
                integration_name: "Hetzner Cloud".into(),
                digest: digest("3c"),
            }),
        );
        made(&self.w.hub(Command::HubNodeJoined(NodeJoined { digest: digest("3c"), id: None, name: "ubuntu".into(), os: "Ubuntu 24.04".into(), public_key: digest("4d") })).unwrap())
    }

    fn waits_for(&mut self, thread: &ThreadId) -> Capacity {
        let Output::Queued { waits_for, .. } = self.want(thread) else { panic!("{thread} is let in: {:?}", self.row(thread)) };
        assert_eq!(self.row(thread).state, ThreadState::Queued);
        waits_for
    }

    fn role(&mut self, name: &str, set: impl FnOnce(&mut RoleCreate)) -> RoleId {
        let scope = Scope::Project { project: self.project.clone() };
        self.w.role(name, |r| {
            r.scope = scope;
            set(r);
        })
    }

    /// `project` moves into a sealed compartment the Mac's place reaches.
    fn seal(&mut self, project: &ProjectId) {
        let vault: CompartmentId = made(&self.w.ok(self.w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
        let both = Reach { projects: ProjectReach::Only { projects: vec![self.project.clone(), project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
        self.w.ok(self.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: self.at_mac.clone() }, reach: Some(both), force: true }));
        self.w.ok(self.w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
    }

    /// Its turn is let in at no place, and refused on the pool sandbox,
    /// nothing written, as sealed work there is.
    fn refused_as_sealed(&mut self, thread: &ThreadId, what: &str) {
        let pool_node = self.pool_node.clone();
        self.refused_on(thread, &pool_node, pill_record::POOL_SEALED, what);
    }

    /// Its turn is let in at no place, and refused on `node`, nothing
    /// written, saying `says`.
    fn refused_on(&mut self, thread: &ThreadId, node: &NodeId, says: &str, what: &str) {
        self.runs(thread, None, what);
        let before = self.row(thread);
        let now = self.w.now;
        let gate = self.w.store.placement_gate(&before, now).unwrap();
        assert_eq!(gate.refused(false), Some(says), "{what}: the runner is told before it sends it anywhere");
        let why = self.placed(thread, Some(node)).expect_err(what).to_string();
        assert!(why.contains(says), "{what}: {why}");
        assert_eq!(self.row(thread), before, "{what}: nothing written");
    }

    fn helper(&mut self, parent: &ThreadId, role: Option<&RoleId>, title: &str) -> Result<Thread, Rejected> {
        let asked = self.w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: title.into(), role: role.cloned(), role_name: None, harness: None, model: None, item: None, no_queue: true, wait_mode: None, caller_in_vm: None, caller_node: None }))?;
        Ok(self.row(&made(&asked)))
    }
}

// ------------------------------------------------------- a pool sandbox

/// Its first turn and every one after start with the Mac full, at no
/// place, whether its own target, its project's or none now sends it there.
#[test]
fn a_pool_sandbox_run_never_waits_for_a_full_machine() {
    for own in [true, false] {
        let mut lab = lab();
        let busy = lab.fill_the_mac();
        let (in_pool, pool_node) = (lab.in_pool(), lab.pool_node.clone());
        let thread = lab.thread("In the pool");
        match own {
            true => lab.target(&thread, Some(in_pool)),
            false => lab.project_target(Some(in_pool)),
        }
        for turn in 1..=3 {
            lab.runs(&thread, None, &format!("own target {own}: turn {turn}"));
            lab.placed(&thread, Some(&pool_node)).expect("the pool sandbox takes it");
            let row = lab.row(&thread);
            assert_eq!((row.node.as_ref(), row.place.as_ref(), row.turn_in_sandbox), (Some(&pool_node), None, false), "turn {turn}: {row:?}");
            lab.ends(&thread);
        }
        // No target sends it there any more: it lives there still.
        match own {
            true => lab.target(&thread, None),
            false => lab.project_target(None),
        }
        lab.runs(&thread, None, "living on pool-1 with no target");
        lab.placed(&thread, Some(&pool_node)).expect("the pool sandbox it lives on takes it");
        assert_eq!(lab.row(&thread).place, None);
        assert_eq!(lab.row(&busy).state, ThreadState::Running);
    }
}

/// Any number of them running, first turns and later ones, leave the Mac
/// its room.
#[test]
fn pool_sandbox_runs_fill_no_machine() {
    let mut lab = lab();
    let (in_pool, pool_node) = (lab.in_pool(), lab.pool_node.clone());
    let first = lab.sent_to("First turn", in_pool.clone());
    lab.runs(&first, None, "a first turn");
    lab.mac_has_room("beside a first turn the hub has not placed");
    lab.placed(&first, Some(&pool_node)).unwrap();
    let later = lab.lives_in_pool("Later turn", Some(in_pool));
    lab.runs(&later, None, "a later turn");
    lab.mac_has_room("beside a later turn the hub has not placed");
    lab.placed(&later, Some(&pool_node)).unwrap();
    lab.mac_has_room("beside both");
}

/// A turn its pool sandbox began by itself is let in there, at no place,
/// however full the Mac: for the thread living there, and for one whose
/// target names that provider. One sent elsewhere is not let in there.
#[test]
fn a_turn_a_pool_sandbox_began_is_let_in_at_no_place() {
    let mut lab = lab();
    let (in_pool, pool_node, in_cloud) = (lab.in_pool(), lab.pool_node.clone(), lab.in_cloud());
    let lives = lab.lives_in_pool("Lives there", Some(in_pool.clone()));
    lab.target(&lives, None);
    let sent = lab.sent_to("Sent there", in_pool);
    let elsewhere = lab.sent_to("Sent to Cloud", in_cloud);
    lab.fill_the_mac();
    let begun = |thread: &ThreadId| Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(pool_node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false });
    for thread in [&lives, &sent] {
        assert_eq!(lab.w.hub(begun(thread)).unwrap().output, Output::Started);
        let row = lab.row(thread);
        assert_eq!((row.state, row.node.as_ref(), row.place.as_ref()), (ThreadState::Running, Some(&pool_node), None), "{row:?}");
    }
    let kept_out = lab.w.hub(begun(&elsewhere)).unwrap().output;
    assert!(matches!(kept_out, Output::Queued { .. }), "{kept_out:?}");
}

/// Defence in depth: a row left naming the Mac's place while its thread
/// lives on the pool sandbox (its target set to the Mac as its turn was let
/// in, then back before the hub placed it) is put right as the hub says
/// where the turn runs, though it moved nowhere, and what waits for the Mac
/// runs at once.
#[test]
fn a_turn_placed_where_its_thread_lives_lets_go_of_another_machines_place() {
    let mut lab = lab();
    let (in_pool, pool_node, at_mac) = (lab.in_pool(), lab.pool_node.clone(), lab.at_mac.clone());
    let thread = lab.lives_in_pool("Back and forth", Some(in_pool.clone()));
    let mac = lab.mac.clone();
    lab.target(&thread, Some(ExecTarget::Node { node: mac }));
    lab.runs(&thread, Some(&at_mac), "let in at the Mac it moves to");
    lab.target(&thread, Some(in_pool));
    assert_eq!(lab.row(&thread).place.as_ref(), Some(&at_mac), "never let go of mid-turn by a target alone");
    let waiting = lab.thread("Waits for the Mac");
    assert_eq!(lab.waits_for(&waiting), Capacity::Place { place: at_mac.clone() });

    lab.placed(&thread, Some(&pool_node)).expect("where it lives");
    let row = lab.row(&thread);
    assert_eq!((row.node.as_ref(), row.place.as_ref()), (Some(&pool_node), None), "{row:?}");
    let row = lab.row(&waiting);
    assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, Some(&at_mac)), "the Mac's room is weighed again: {row:?}");
}

/// A helper of a thread in the pool runs where its parent's harness starts
/// it, on that same node at no place, whatever its role says of where its
/// threads run (nowhere, that same pool, the Mac, a sandbox of its own) or
/// of its places: never kept out by a full Mac, nor taking its room.
#[test]
fn a_helper_of_a_pool_sandbox_thread_runs_beside_it_and_takes_no_machines_room() {
    for own in [true, false] {
        let mut lab = lab();
        let (in_pool, pool_node, at_mac, mac) = (lab.in_pool(), lab.pool_node.clone(), lab.at_mac.clone(), lab.mac.clone());
        let parent = lab.lives_in_pool("Parent", Some(in_pool.clone()));
        if !own {
            lab.target(&parent, None);
        }
        let confined = lab.role("Kept to the Mac", |r| r.may_use.places = vec![at_mac.clone()]);
        let in_cloud = lab.in_cloud();
        let pool_role = lab.role("Runs in the pool", |r| r.target = Some(in_pool.clone()));
        let on_mac = lab.role("Runs on the Mac", |r| r.target = Some(ExecTarget::Node { node: mac.clone() }));
        let on_cloud = lab.role("Runs in Cloud", |r| r.target = Some(in_cloud));
        lab.runs(&parent, None, "the parent's turn");
        lab.placed(&parent, Some(&pool_node)).unwrap();

        for full in [false, true] {
            let busy = full.then(|| lab.fill_the_mac());
            for (role, title) in [(None, "Of no role's"), (Some(&confined), "Of a role with places"), (Some(&pool_role), "Of the pool's role"), (Some(&on_mac), "Of the Mac's role"), (Some(&on_cloud), "Of Cloud's role")] {
                let what = format!("{title}, own target {own}, the Mac full {full}");
                let helper = lab.helper(&parent, role, title).unwrap_or_else(|no| panic!("{what}: {no}"));
                assert_eq!((helper.state, helper.place.as_ref(), helper.node.as_ref()), (ThreadState::Running, None, Some(&pool_node)), "{what}: {helper:?}");
                // Its next turn is the hub's to send: there still.
                lab.ends(&helper.id);
                lab.runs(&helper.id, None, &what);
                lab.placed(&helper.id, Some(&pool_node)).unwrap_or_else(|no| panic!("{what}: {no}"));
            }
            match busy {
                Some(busy) => assert_eq!(lab.row(&busy).state, ThreadState::Running),
                None => lab.mac_has_room("beside the parent and all its helpers"),
            }
        }
    }
}

/// The hub never places such a helper, so what it would refuse a turn there
/// is refused as the helper is asked for: once the pool's provider no longer
/// covers its work, or is gone, it starts nowhere, leaving no row.
#[test]
fn a_helper_is_refused_on_a_pool_sandbox_its_provider_no_longer_lets_it_run_on() {
    let mut lab = lab();
    let (in_pool, pool_node, pool) = (lab.in_pool(), lab.pool_node.clone(), lab.pool.clone());
    let parent = lab.lives_in_pool("Parent", Some(in_pool));
    lab.runs(&parent, None, "the parent's turn");
    lab.placed(&parent, Some(&pool_node)).unwrap();
    let threads = lab.w.store.all::<Thread>().unwrap().len();
    let nowhere = ReachSet { inherit: false, target: ReachTarget::SandboxProvider { provider: pool.clone() }, reach: Some(Reach::nowhere()), force: true };
    lab.w.ok(lab.w.member(), Command::ReachSet(nowhere));
    let why = lab.helper(&parent, None, "Narrowed").expect_err("out of its provider's reach").to_string();
    assert!(why.contains("Pool does not reach this work"), "{why}");
    lab.w.ok(lab.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: pool }));
    let why = lab.helper(&parent, None, "Gone").expect_err("its provider is gone").to_string();
    assert!(why.contains("whose provider was removed"), "{why}");
    assert_eq!(lab.w.store.all::<Thread>().unwrap().len(), threads, "no row left");
}

/// Its role's `at_once`, its project and the hub hold it as they hold any.
#[test]
fn a_pool_sandbox_run_waits_for_its_role_its_project_and_the_hub() {
    let mut lab = lab();
    let in_pool = lab.in_pool();
    let one = lab.role("One at once", |r| {
        r.at_once = Some(1);
        r.target = Some(in_pool.clone());
    });
    let project = lab.project.clone();
    let first = lab.w.thread_in(&project, &one, "First");
    let second = lab.w.thread_in(&project, &one, "Second");
    lab.runs(&first, None, "the role's one");
    assert_eq!(lab.waits_for(&second), Capacity::Role { role: one.clone() });
    lab.ends(&first);
    let row = lab.row(&second);
    assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, None), "let in as the role has room: {row:?}");
    lab.ends(&second);

    let held = |lab: &Lab, thread: &ThreadId| {
        let key = Runner::Thread { thread: thread.clone() }.key();
        lab.w.store.queue_order().unwrap().into_iter().find(|e| e.who.key() == key).and_then(|e| e.held)
    };
    lab.w.ok(lab.w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    lab.waits_for(&first);
    assert!(matches!(held(&lab, &first), Some(QueueHold::Project { .. })), "its project is paused");
    lab.w.ok(lab.w.member(), Command::WorkspacePauseHub(NoArgs {}));
    lab.waits_for(&second);
    assert!(matches!(held(&lab, &second), Some(QueueHold::Hub { .. })), "the hub is paused");
}

/// A member talking with Hive in a sandbox, the pool's or one of its own,
/// never waits for Hive's room, as at a place.
#[test]
fn a_member_talking_with_hive_in_a_sandbox_never_waits_for_hives_room() {
    for pool in [true, false] {
        let mut lab = lab();
        let target = if pool { lab.in_pool() } else { lab.in_cloud() };
        lab.project_target(Some(target));
        let project = lab.project.clone();
        let hive = lab.w.project_role(&project, ProjectRole::Hive);
        let set: RoleUpdate = serde_json::from_value(serde_json::json!({ "role": hive, "at_once": 1 })).unwrap();
        lab.w.ok(lab.w.member(), Command::RoleUpdate(set));
        let busy = lab.w.discussion(&project, "Weekly tidy");
        lab.runs(&busy, None, "takes Hive's one room");
        let other = lab.w.discussion(&project, "Another");
        assert_eq!(lab.waits_for(&other), Capacity::Role { role: hive }, "pool {pool}: no one's turn waits");
        let talk = lab.w.discussion(&project, "Ideas");
        lab.w.ok(lab.w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "What is left?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        if lab.row(&talk).state != ThreadState::Running {
            lab.want(&talk);
        }
        let row = lab.row(&talk);
        assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, None), "pool {pool}: {row:?}");
    }
}

/// Its provider removed: never held back behind a full Mac nor run there,
/// but let in for the hub to refuse, saying why, wherever it lived.
#[test]
fn a_pool_sandbox_run_whose_provider_is_gone_is_refused_not_left_waiting() {
    let mut lab = lab();
    let (in_pool, pool_node, pool, mac) = (lab.in_pool(), lab.pool_node.clone(), lab.pool.clone(), lab.mac.clone());
    let lives = lab.lives_in_pool("Lives there", Some(in_pool.clone()));
    let new = lab.sent_to("Never ran", in_pool);
    lab.fill_the_mac();
    lab.w.ok(lab.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: pool }));
    lab.runs(&lives, None, "let in, for the hub to refuse");
    let why = lab.placed(&lives, Some(&pool_node)).expect_err("its provider is gone").to_string();
    assert!(why.contains("pool-1 runs in a sandbox whose provider was removed"), "{why}");
    lab.runs(&new, None, "let in, for the hub to refuse");
    let why = lab.placed(&new, Some(&pool_node)).expect_err("its provider is gone").to_string();
    assert!(why.contains("whose provider was removed"), "{why}");
    assert_eq!(lab.row(&new).node, None, "nothing written, so never on {mac}");
}

/// A pool sandbox has no place, so it reaches no sealed work: such a run is
/// let in at none, for the hub to refuse saying what would let it run. It
/// never waits for a place (the Mac's reaches its compartment, and would
/// not run it there), never runs, and takes none of the Mac's room, though
/// the Mac is full or not. In a sandbox of its own it still starts.
#[test]
fn sealed_work_never_starts_on_a_pool_sandbox_nor_fills_a_machine() {
    for full in [false, true] {
        let mut lab = lab();
        let sealed = lab.w.project("Sealed");
        lab.seal(&sealed);
        lab.offers_the_mac(&sealed);
        let (in_pool, in_cloud) = (lab.in_pool(), lab.in_cloud());
        lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: sealed.clone(), target: Some(in_pool) }));
        if full {
            lab.fill_the_mac();
        }
        let thread = lab.w.thread(Some(&sealed), "Sealed, sent to the pool");
        lab.refused_as_sealed(&thread, &format!("sent there, the Mac full {full}"));
        if !full {
            lab.mac_has_room("beside sealed work let in to be refused");
        }
        let own = lab.w.thread(Some(&sealed), "Sealed, in its own");
        lab.target(&own, Some(in_cloud));
        lab.runs(&own, None, "a sandbox of its own holds one compartment's work");
        lab.placed(&own, None).expect("and runs it");
    }
}

/// A thread living on the pool sandbox whose project is moved into a sealed
/// compartment the Mac's place reaches: its next turn is refused there, with
/// a target of its own or none, never left waiting for a place on the false
/// word that none reaches it. Moved to the Mac by its own target, it runs.
#[test]
fn a_pool_sandbox_thread_sealed_since_is_refused_not_left_waiting() {
    for own in [true, false] {
        let mut lab = lab();
        let (in_pool, project, mac, at_mac) = (lab.in_pool(), lab.project.clone(), lab.mac.clone(), lab.at_mac.clone());
        let thread = lab.lives_in_pool("Sealed since", Some(in_pool));
        if !own {
            lab.target(&thread, None);
        }
        lab.seal(&project);
        lab.refused_as_sealed(&thread, &format!("living there, own target {own}"));
        lab.mac_has_room("beside sealed work let in to be refused");
        lab.ends(&thread);
        lab.target(&thread, Some(ExecTarget::Node { node: mac.clone() }));
        lab.runs(&thread, Some(&at_mac), "moved to the Mac, as the refusal says");
        lab.placed(&thread, Some(&mac)).expect("whose place reaches its compartment");
    }
}

/// Sealed work let in at no place for want of any provider to run it, with
/// no pool sandbox to be kept out of, is refused as work no place reaches,
/// never as a shared sandbox's: its provider removed, or running no thread
/// any more, named alone, among several or by `sandbox:auto`; whether it
/// lived on no machine or its own target takes it off the Mac.
#[test]
fn sealed_work_with_no_pool_to_be_kept_out_of_is_told_no_place_reaches_it() {
    for lived in [false, true] {
        for (removed, named) in [(true, "alone"), (true, "auto"), (false, "alone"), (false, "auto"), (false, "in a list")] {
            let what = format!("provider removed {removed}, named {named}, lived on the Mac {lived}");
            let mut lab = lab();
            let (project, mac, cloud) = (lab.project.clone(), lab.mac.clone(), lab.cloud.clone());
            let other = provider(&mut lab.w, "Other", Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }));
            let target = match named {
                "alone" => lab.in_cloud(),
                "auto" => ExecTarget::SandboxAuto,
                _ => ExecTarget::SandboxChain { providers: vec![cloud.clone(), other.clone()] },
            };
            let thread = match lived {
                true => lab.was_at_the_mac("Sealed", true),
                false => lab.thread("Sealed"),
            };
            lab.target(&thread, Some(target.clone()));
            lab.seal(&project);
            for provider in [cloud, other] {
                match removed {
                    true => {
                        lab.w.ok(lab.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider }));
                    }
                    false => lab.runs_no_thread_now(&provider),
                }
            }
            assert_eq!(lab.row(&thread).target, Some(target), "{what}: the premise, its target is kept");
            lab.refused_on(&thread, &mac, pill_record::NO_PLACE_SEALED, &what);
        }
    }
}

/// A provider that runs no thread any more is a pool's once it has a
/// sandbox paired, until that one is revoked.
#[test]
fn sealed_work_is_told_of_a_pool_only_while_one_is_paired() {
    let mut lab = lab();
    let (project, mac, cloud, in_cloud) = (lab.project.clone(), lab.mac.clone(), lab.cloud.clone(), lab.in_cloud());
    let thread = lab.sent_to("Sealed", in_cloud);
    lab.seal(&project);
    lab.runs_no_thread_now(&cloud);
    lab.refused_on(&thread, &mac, pill_record::NO_PLACE_SEALED, "none paired");
    lab.ends(&thread);
    let paired = pair(&mut lab.w, "cloud-1", "5e");
    lab.w.hub(Command::HubNodeReported(NodeReported { node: paired.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(cloud), capacity: None, threads_dir: None, home: None })).unwrap();
    lab.refused_on(&thread, &paired, pill_record::POOL_SEALED, "one paired");
    lab.ends(&thread);
    lab.w.ok(lab.w.member(), Command::NodeRevoke(OnNode { node: paired }));
    lab.refused_on(&thread, &mac, pill_record::NO_PLACE_SEALED, "the one paired revoked");
}

// ------------------------------------------------ a helper on a machine

/// A thread running on the Mac whose own target is set to a sandbox, the
/// pool's or one of its own, mid-turn: its harness still runs on the Mac,
/// and so does the helper it starts then, at the Mac's place, taking its
/// room. The helper's next turn goes where the target says.
#[test]
fn a_helper_of_a_turn_on_the_mac_takes_its_room_though_its_parent_moves_next() {
    for to_pool in [true, false] {
        let what = format!("to the pool {to_pool}");
        let mut lab = lab();
        lab.mac_runs(2);
        let (mac, at_mac) = (lab.mac.clone(), lab.at_mac.clone());
        let target = if to_pool { lab.in_pool() } else { lab.in_cloud() };
        let parent = lab.fill_the_mac();
        lab.placed(&parent, Some(&mac)).unwrap();
        lab.target(&parent, Some(target.clone()));

        let helper = lab.helper(&parent, None, "Beside it").unwrap_or_else(|no| panic!("{what}: {no}"));
        assert_eq!((helper.state, helper.node.as_ref(), helper.place.as_ref()), (ThreadState::Running, Some(&mac), Some(&at_mac)), "{what}: {helper:?}");
        assert_eq!(helper.target, Some(target), "{what}: isolated as its parent is, from its next turn");
        let third = lab.thread("A third");
        assert_eq!(lab.waits_for(&third), Capacity::Place { place: at_mac.clone() }, "{what}: the two fill the Mac");

        lab.ends(&helper.id);
        let row = lab.row(&third);
        assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, Some(&at_mac)), "{what}: its room is given back: {row:?}");
        lab.runs(&helper.id, None, &format!("{what}: its next turn, the Mac full"));
    }
}

/// With the Mac's one room its parent's, that helper is refused, as any
/// other of a turn there is, leaving no row.
#[test]
fn a_helper_of_a_turn_on_a_full_mac_is_refused_though_its_parent_moves_next() {
    for target in ["none", "the pool", "its own sandbox"] {
        let mut lab = lab();
        let (mac, at_mac) = (lab.mac.clone(), lab.at_mac.clone());
        let parent = lab.fill_the_mac();
        lab.placed(&parent, Some(&mac)).unwrap();
        match target {
            "the pool" => lab.target(&parent, Some(lab.in_pool())),
            "its own sandbox" => lab.target(&parent, Some(lab.in_cloud())),
            _ => {}
        }
        let threads = lab.w.store.all::<Thread>().unwrap().len();
        match lab.helper(&parent, None, "No room") {
            Err(Rejected::Full { capacity, .. }) => assert_eq!(capacity, Capacity::Place { place: at_mac }, "sent to {target}"),
            other => panic!("sent to {target}: past the Mac's room: {other:?}"),
        }
        assert_eq!(lab.w.store.all::<Thread>().unwrap().len(), threads, "sent to {target}: no row left");
    }
}

/// A thread on a server with no place of its own takes no machine's room,
/// nor does its helper: where its project's threads run in a sandbox, that
/// helper still starts, at no place.
#[test]
fn a_helper_of_a_turn_on_a_server_with_no_place_waits_for_no_machine() {
    let mut lab = lab();
    let server = lab.agents_server();
    let in_cloud = lab.in_cloud();
    let parent = lab.sent_to("On the server", ExecTarget::Node { node: server.clone() });
    assert_eq!(lab.want(&parent), Output::Started);
    lab.placed(&parent, Some(&server)).expect("its project's server takes it");
    let row = lab.row(&parent);
    assert_eq!((row.node.as_ref(), row.place.as_ref()), (Some(&server), None), "the premise: at no place");
    lab.fill_the_mac();
    lab.project_target(Some(in_cloud));
    let helper = lab.helper(&parent, None, "Beside it").expect("it waits for no machine");
    assert_eq!((helper.state, helper.place.as_ref()), (ThreadState::Running, None), "{helper:?}");
}

// ------------------------------------------------ a sandbox of its own

/// However its target came to name the sandbox, the place it was kept at is
/// let go of as its turn starts, never before, and the Mac has its room.
#[test]
fn a_run_in_its_own_sandbox_lets_go_of_the_machine_it_was_at() {
    // Its own target or its project's; the machine it lived on said or not
    // (one that lives on a machine is moved off it only by its own target).
    for (own, lived) in [(true, false), (false, false), (true, true)] {
        let what = format!("own target {own}, lived on the Mac {lived}");
        let mut lab = lab();
        let (in_cloud, at_mac) = (lab.in_cloud(), lab.at_mac.clone());
        let thread = lab.was_at_the_mac("Moves", lived);
        match own {
            true => lab.target(&thread, Some(in_cloud)),
            false => lab.project_target(Some(in_cloud)),
        }
        assert_eq!(lab.row(&thread).place.as_ref(), Some(&at_mac), "{what}: at rest it keeps its place, so a target set back leaves it there");
        lab.runs(&thread, None, &what);
        if !own {
            lab.project_target(None);
        }
        lab.mac_has_room(&what);
        lab.placed(&thread, None).expect("in its sandbox");
        let row = lab.row(&thread);
        assert_eq!((row.node.as_ref(), row.place.as_ref()), (None, None), "{what}: {row:?}");
    }
}

/// Set back before its next turn, it runs where it was.
#[test]
fn a_sandbox_target_cleared_before_its_turn_leaves_a_thread_at_its_place() {
    for lived in [false, true] {
        let mut lab = lab();
        let (in_cloud, at_mac) = (lab.in_cloud(), lab.at_mac.clone());
        let thread = lab.was_at_the_mac("Stays", lived);
        lab.target(&thread, Some(in_cloud));
        lab.target(&thread, None);
        lab.runs(&thread, Some(&at_mac), "where it was");
    }
}

/// A target set while its turn runs on the Mac frees nothing: that turn is
/// still there until it ends.
#[test]
fn a_target_set_mid_turn_keeps_the_machines_room_until_the_turn_ends() {
    let mut lab = lab();
    let (in_cloud, at_mac, mac) = (lab.in_cloud(), lab.at_mac.clone(), lab.mac.clone());
    let thread = lab.fill_the_mac();
    lab.placed(&thread, Some(&mac)).unwrap();
    lab.target(&thread, Some(in_cloud));
    assert_eq!(lab.row(&thread).place.as_ref(), Some(&at_mac));
    let waiting = lab.thread("Waits for the Mac");
    assert_eq!(lab.waits_for(&waiting), Capacity::Place { place: at_mac });
    lab.ends(&thread);
    assert_eq!(lab.row(&waiting).state, ThreadState::Running);
}

/// Let in from the queue, it lets go of its place too: one end of a turn
/// lets both it (waiting for its role) and what waits for the Mac run.
#[test]
fn a_run_let_in_from_the_queue_lets_go_of_the_machine_it_was_at() {
    for (target_pool, lived) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("to the pool {target_pool}, lived on the Mac {lived}");
        let mut lab = lab();
        let (at_mac, mac, project) = (lab.at_mac.clone(), lab.mac.clone(), lab.project.clone());
        let target = if target_pool { lab.in_pool() } else { lab.in_cloud() };
        let one = lab.role("One at once", |r| r.at_once = Some(1));
        let moves = lab.w.thread_in(&project, &one, "Moves");
        lab.runs(&moves, Some(&at_mac), "at the Mac");
        if lived {
            lab.placed(&moves, Some(&mac)).unwrap();
        }
        lab.ends(&moves);
        lab.target(&moves, Some(target));
        let busy = lab.w.thread_in(&project, &one, "The role's one, on the Mac");
        lab.runs(&busy, Some(&at_mac), "fills both");
        assert_eq!(lab.waits_for(&moves), Capacity::Role { role: one.clone() }, "{what}");
        let waiting = lab.thread("Waits for the Mac");
        assert_eq!(lab.waits_for(&waiting), Capacity::Place { place: at_mac.clone() }, "{what}");
        lab.ends(&busy);
        let row = lab.row(&moves);
        assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, None), "{what}: {row:?}");
        let row = lab.row(&waiting);
        assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, Some(&at_mac)), "{what}: {row:?}");
    }
}

/// A turn its cloud sandbox's runner began by itself (no node the record
/// knows) lets go of it as one the hub wanted does.
#[test]
fn a_turn_begun_in_its_own_sandbox_lets_go_of_the_machine_it_was_at() {
    let mut lab = lab();
    let in_cloud = lab.in_cloud();
    let thread = lab.was_at_the_mac("Begins by itself", false);
    lab.target(&thread, Some(in_cloud));
    let begun = lab.w.hub(Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    assert_eq!(begun.output, Output::Started);
    let row = lab.row(&thread);
    assert_eq!((row.state, row.node.as_ref(), row.place.as_ref()), (ThreadState::Running, None, None), "{row:?}");
    lab.mac_has_room("beside a turn begun in a sandbox");
}

/// A contact pinned to an isolated provider that also has a place of its
/// name from before: their conversation runs in its sandbox, at no place,
/// and fills none.
#[test]
fn a_contacts_run_in_its_own_sandbox_lets_go_of_the_place_it_was_pinned_at() {
    let mut lab = lab();
    let at = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };
    let legacy: PlaceId = made(&lab.w.ok(
        lab.w.member(),
        Command::PlaceAdd(PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: lab.cloud.to_string(), name: "Cloud's own".into(), location: Where::Away, at_once: 1, when_full: WhenFull::Queue }),
    ));
    lab.w
        .hub(Command::HubPluginBuiltIn(PluginInstall {
            id: SENDBLUE.into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:1".into(),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{SENDBLUE}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
        }))
        .unwrap();
    lab.w.ok(
        lab.w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("+15550100")), ..ChannelAdd::default() }),
    );
    lab.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("+15550111"), "hi it's Maya", 1)));
    let request = lab.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == "+15550111").expect("their request").id;
    let runs_at = Some(RunsAt::Sandbox(lab.cloud.clone()));
    let contact: ContactId = made(&lab.w.ok(
        lab.w.member(),
        Command::AssistantContactApprove(ContactApprove { request, access: AccessChoice::preset(Tier::ReadOnly), runs_at, name: Some("Maya".into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false }),
    ));
    let maya = lab.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).expect("their conversation");
    assert_eq!((maya.place.as_ref(), maya.pinned_place.as_ref()), (Some(&legacy), Some(&legacy)), "the premise: its row names the provider's place");
    if maya.state == ThreadState::Running {
        lab.ends(&maya.id);
    }
    lab.runs(&maya.id, None, "in its isolated sandbox");
    lab.placed(&maya.id, None).expect("in its sandbox");
    let row = lab.row(&maya.id);
    assert!(row.turn_in_sandbox && row.place.is_none(), "{row:?}");
}
