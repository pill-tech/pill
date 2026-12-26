//! A thread that runs in a cloud sandbox of its own (the owner's whose
//! target names providers that run threads, or a contact's pinned to an
//! isolated provider) starts at no place, so none of the host places'
//! reach checks applies to it: `start_in_sandbox`'s only reach gate was
//! its model's accounts, and a model with none (or no model row at all)
//! let anything start. A thread straddling a sealed compartment's wall, or
//! whose lineage is cyclic or runs past `ROOT_DEPTH` parents (so its root,
//! and any wall above, is never seen), started in a cloud sandbox all the
//! same.
//!
//! Now it fails closed: it waits as if no place reached it
//! (`Capacity::Reach { needs: Place, .. }`), never runs, and is refused
//! again whenever room frees up. Work outside every sealed compartment, or
//! wholly inside one, still starts; an account that does not reach it
//! still makes it wait for an account first.
//!
//! `itm_01M9T290WE5HSE1412FXPJPZZ8` (`#12204` Lead 1, spec `#12581`).
//!
//! Run with `cargo test -p pill-record --test sandboxes sandbox_start_fail_closed::`.

use crate::common;

use std::path::PathBuf;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

/// The model every owner's thread here runs on: up, and served by no
/// account unless a test adds one.
const CAREFUL: &str = "careful";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

/// A workspace on a file (so a test can damage its rows), with boat.dev
/// (which runs threads, isolated too) as where new runs start, and a model
/// with no account.
struct Lab {
    w: World,
    path: PathBuf,
    boat: SandboxProviderId,
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn lab(label: &str) -> Lab {
    lab_at(label, |boat| ExecTarget::Sandbox { provider: boat.clone() })
}

fn lab_at(label: &str, target: impl FnOnce(&SandboxProviderId) -> ExecTarget) -> Lab {
    let dir = std::env::temp_dir().join(format!("pill-sandbox-fail-closed-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Integrated,
            plugin: "boat.dev".into(),
            name: None,
            credential: Some("boat-api-key".into()),
            fields: None,
            capabilities: None,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let boat = workspace(&w).sandbox_providers[0].clone();
    assert!(boat.supports_threads() && boat.supports_isolated_threads(), "the premise: boat.dev runs threads, isolated too");
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target(&boat.id)) }));
    w.harness("a harness");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "a harness".into(), name: CAREFUL.into() }], providers: Vec::new() };
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: CAREFUL.into(), names, efforts: Vec::new(), accounts: Vec::new() }));
    w.hub(Command::HubModelState(ModelStateSet { model: CAREFUL.into(), state: ModelState::Up })).unwrap();
    Lab { w, path, boat: boat.id }
}

impl Lab {
    /// A thread the member starts, on the careful model, with no parent.
    fn thread(&mut self, project: Option<&ProjectId>, title: &str) -> ThreadId {
        let mut create = new_thread(project, title);
        create.model = Some(CAREFUL.into());
        made(&self.w.ok(self.w.member(), Command::ThreadCreate(create)))
    }

    /// A project sealed in a compartment of its own, named `<name> vault`.
    fn sealed(&mut self, name: &str) -> (ProjectId, CompartmentId) {
        let project = self.w.project(name);
        let vault: CompartmentId = made(&self.w.ok(
            self.w.member(),
            Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} vault"), sealed: true }),
        ));
        self.w.ok(
            self.w.member(),
            Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }),
        );
        (project, vault)
    }

    /// Makes `parent` the parent of `thread` in the rows themselves, as a
    /// damaged or older record may hold it, past any check a command makes.
    fn link(&self, thread: &ThreadId, parent: &ThreadId) {
        let raw = rusqlite::Connection::open(&self.path).unwrap();
        let parent_json = serde_json::to_string(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper }).unwrap();
        let changed = raw
            .execute("UPDATE r_thread SET body = json_set(body, '$.parent', json(?1)) WHERE id = ?2", [parent_json.as_str(), thread.as_str()])
            .unwrap();
        assert_eq!(changed, 1, "{thread} reparented");
        drop(raw);
        assert_eq!(self.row(thread).parent.map(|p| p.thread), Some(parent.clone()), "the premise: {thread}'s parent is {parent}");
    }

    /// Project-less threads, each the parent of the next, under `root`: the
    /// last, `hops` parents below it (the last of them `root`).
    fn chain(&mut self, root: &ThreadId, hops: usize, label: &str) -> ThreadId {
        let mut parent = root.clone();
        for depth in 1..=hops {
            let thread = self.thread(None, &format!("{label} {depth}"));
            self.link(&thread, &parent);
            parent = thread;
        }
        parent
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap_or_else(|| panic!("{thread} is there"))
    }

    fn entry(&self, thread: &ThreadId) -> Option<QueueEntry> {
        let key = Runner::Thread { thread: thread.clone() }.key();
        self.w.store.queue_order().unwrap().into_iter().find(|e| e.who.key() == key)
    }

    fn want(&mut self, thread: &ThreadId) -> Applied {
        self.w
            .hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }))
            .unwrap_or_else(|why| panic!("{thread}'s turn may be wanted: {why}"))
    }

    fn threads(&self) -> usize {
        self.w.store.all::<Thread>().unwrap().len()
    }

    /// Room frees up: an open thread in a cloud sandbox runs a turn and ends
    /// it, so the hub weighs every queued thread again (`admit`), and the
    /// hub ticks.
    fn churn(&mut self) -> Vec<Event> {
        let other = self.thread(None, "Makes room");
        let mut events = Vec::new();
        let started = self.want(&other);
        assert_eq!(started.output, Output::Started, "the premise: open work starts in a cloud sandbox");
        events.extend(started.events);
        events.extend(self.w.hub(Command::HubTurnEnded(OnThread { thread: other })).unwrap().events);
        events.extend(self.w.tick());
        events
    }
}

/// `thread`'s turn starts in a cloud sandbox: running, at no place, on no
/// node.
fn starts(lab: &mut Lab, thread: &ThreadId, what: &str) {
    let applied = lab.want(thread);
    assert_eq!(applied.output, Output::Started, "{what}: starts");
    let row = lab.row(thread);
    assert_eq!((row.state, row.place, row.node), (ThreadState::Running, None, None), "{what}: runs in a cloud sandbox, at no place");
}

/// `thread`'s turn fails closed: queued as if no place reached it, never
/// running, no turn started, its queue entry saying no place reaches it;
/// room freeing up later does not start it either. What it waits for.
fn fails_closed(lab: &mut Lab, thread: &ThreadId, what: &str) -> Capacity {
    let applied = lab.want(thread);
    assert!(
        events_of(&applied.events, EventKind::TurnStarted).is_empty(),
        "{what}: no turn starts: {:?}",
        applied.events
    );
    let Output::Queued { waits_for, .. } = applied.output else {
        panic!("{what}: never started, but gave {:?}", applied.output)
    };
    assert!(matches!(&waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{what}: waits as if no place reached it: {waits_for:?}");
    let row = lab.row(thread);
    assert_eq!((row.state, row.place.clone(), row.node.clone()), (ThreadState::Queued, None, None), "{what}: queued, nowhere");
    let entry = lab.entry(thread).unwrap_or_else(|| panic!("{what}: in the queue"));
    assert_eq!(entry.waits_for, waits_for, "{what}: the queue entry waits for the same");
    let why = entry.why.clone().unwrap_or_default();
    assert!(why.contains("no place reaches"), "{what}: says why: {why:?}");
    // Room freeing up weighs it again and still refuses it.
    let churned = lab.churn();
    assert!(
        events_of(&churned, EventKind::TurnStarted).iter().all(|e| e.row.id != thread.as_str()),
        "{what}: admitted once room freed up"
    );
    let row = lab.row(thread);
    assert_eq!(row.state, ThreadState::Queued, "{what}: still queued after room freed up");
    assert!(lab.entry(thread).is_some(), "{what}: still in the queue after room freed up");
    waits_for
}

/// An account serving the careful model, with this reach.
fn account_for(lab: &mut Lab, name: &str, reach: Reach) {
    lab.w.ok(
        lab.w.member(),
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: "a provider".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: format!("the key of {name}"),
            key_in: None,
            models: [(CAREFUL.to_owned(), String::new())].into_iter().collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    lab.w.ok(lab.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Account { account: name.into() }, reach: Some(reach), force: false }));
}

/// These sealed compartments, and every thread outside projects (so open
/// work that makes room runs on it too).
fn names_compartments(compartments: &[&CompartmentId]) -> Reach {
    Reach {
        projects: ProjectReach::Compartments { compartments: compartments.iter().map(|c| (*c).clone()).collect() },
        threads: ThreadReach::AllOutside,
        lines: Vec::new(),
        except: Vec::new(),
    }
}

// ------------------------------------------------------- straddlers

/// Where new runs start, given boat.dev's id.
type TargetOf = fn(&SandboxProviderId) -> ExecTarget;

/// Each way a thread straddles a sealed wall, on a model with no account,
/// whether its target names the provider or every provider in order: none
/// starts in a cloud sandbox. Open work and work wholly inside one sealed
/// compartment still start there.
#[test]
fn a_straddler_never_starts_in_a_cloud_sandbox_on_a_model_with_no_account() {
    let targets: [(&str, TargetOf); 2] = [
        ("named", |boat| ExecTarget::Sandbox { provider: boat.clone() }),
        ("auto", |_| ExecTarget::SandboxAuto),
    ];
    for (label, target) in targets {
        let mut lab = lab_at(&format!("straddlers-{label}"), target);
        let (client_a, _) = lab.sealed("Client A");
        let (client_b, _) = lab.sealed("Client B");
        let launch = lab.w.project("Spring launch");
        let other = lab.w.project("Autumn launch");

        // Positive controls: open work and work wholly inside Client A.
        let open = lab.thread(Some(&launch), "Open work");
        starts(&mut lab, &open, &format!("{label}: open work"));
        let open_helper = lab.thread(None, "Open helper");
        lab.link(&open_helper, &open);
        starts(&mut lab, &open_helper, &format!("{label}: an open helper outside projects"));
        let wholly = lab.thread(Some(&client_a), "Sealed work");
        starts(&mut lab, &wholly, &format!("{label}: work wholly in Client A"));
        let sealed_helper = lab.thread(None, "Sealed helper");
        lab.link(&sealed_helper, &wholly);
        starts(&mut lab, &sealed_helper, &format!("{label}: a helper outside projects, wholly in Client A"));

        // An open project's thread under a sealed root.
        let sealed_root = lab.thread(Some(&client_a), "Sealed root");
        let open_child = lab.thread(Some(&launch), "Open child");
        lab.link(&open_child, &sealed_root);
        fails_closed(&mut lab, &open_child, &format!("{label}: open child of a sealed root"));

        // A sealed project's thread under an open root.
        let open_root = lab.thread(Some(&launch), "Open root");
        let sealed_child = lab.thread(Some(&client_a), "Sealed child");
        lab.link(&sealed_child, &open_root);
        fails_closed(&mut lab, &sealed_child, &format!("{label}: sealed child of an open root"));

        // Client A's thread under Client B's.
        let b_root = lab.thread(Some(&client_b), "Client B root");
        let a_child = lab.thread(Some(&client_a), "Client A child");
        lab.link(&a_child, &b_root);
        fails_closed(&mut lab, &a_child, &format!("{label}: Client A's child of Client B's root"));

        // A sealed parent between an open child and an open root.
        let top = lab.thread(Some(&other), "Open top");
        let middle = lab.thread(Some(&client_a), "Sealed middle");
        let bottom = lab.thread(Some(&launch), "Open bottom");
        lab.link(&middle, &top);
        lab.link(&bottom, &middle);
        fails_closed(&mut lab, &bottom, &format!("{label}: open child under a sealed parent under an open root"));
    }
}

/// A straddler whose model's account reaches both of its compartments
/// passes the account check, and still never starts in a cloud sandbox.
/// Work wholly inside either compartment starts on that account.
#[test]
fn a_straddler_whose_account_reaches_both_walls_still_fails_closed() {
    let mut lab = lab("account-both");
    let (client_a, vault_a) = lab.sealed("Client A");
    let (client_b, vault_b) = lab.sealed("Client B");
    account_for(&mut lab, "both vaults", names_compartments(&[&vault_a, &vault_b]));

    let in_a = lab.thread(Some(&client_a), "Client A work");
    starts(&mut lab, &in_a, "wholly in Client A, on an account that reaches it");
    let in_b = lab.thread(Some(&client_b), "Client B work");
    starts(&mut lab, &in_b, "wholly in Client B, on an account that reaches it");

    let b_root = lab.thread(Some(&client_b), "Client B root");
    let a_child = lab.thread(Some(&client_a), "Client A child");
    lab.link(&a_child, &b_root);
    let waits = fails_closed(&mut lab, &a_child, "Client A's child of Client B's root, on an account reaching both");
    assert!(matches!(waits, Capacity::Reach { needs: ReachNeeds::Place, .. }), "never waits for an account: {waits:?}");
}

/// An account that does not reach the work still comes first: work wholly
/// inside a sealed compartment, on a model whose only account does not
/// reach it, waits for an account, not a place. So does a straddler.
#[test]
fn an_account_that_does_not_reach_still_comes_first() {
    let mut lab = lab("account-first");
    let (client_a, vault_a) = lab.sealed("Client A");
    let launch = lab.w.project("Spring launch");
    account_for(&mut lab, "personal", Reach::everywhere());

    let open = lab.thread(Some(&launch), "Open work");
    starts(&mut lab, &open, "open work, on an account that reaches it");

    let sealed = lab.thread(Some(&client_a), "Sealed work");
    let account_wait = Capacity::Reach { needs: ReachNeeds::Account, project: Some(client_a.clone()), compartment: Some(vault_a.clone()) };
    assert_eq!(
        turn_aside(lab.want(&sealed).output),
        Output::Queued { who: Runner::Thread { thread: sealed.clone() }, waits_for: account_wait.clone(), turn: None },
        "wholly sealed, on an account that does not reach it: waits for an account"
    );
    assert_eq!(lab.row(&sealed).state, ThreadState::Queued);

    let sealed_root = lab.thread(Some(&client_a), "Sealed root");
    let open_child = lab.thread(Some(&launch), "Open child");
    lab.link(&open_child, &sealed_root);
    let Output::Queued { waits_for, .. } = lab.want(&open_child).output else { panic!("a straddler never starts") };
    assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Account, .. }), "a straddler on an account that does not reach it waits for an account first: {waits_for:?}");
    assert_eq!(lab.row(&open_child).state, ThreadState::Queued);
}

// ------------------------------------------------- truncated lineages

/// A helper chain outside projects more than `ROOT_DEPTH` parents deep
/// never starts in a cloud sandbox, under a sealed root or an open one,
/// and what it waits for names neither the sealed project nor its
/// compartment above the walk. Exactly `ROOT_DEPTH` deep, it starts.
#[test]
fn a_lineage_past_root_depth_never_starts_in_a_cloud_sandbox() {
    let mut lab = lab("truncated");
    let (client_a, _) = lab.sealed("Client A");
    let launch = lab.w.project("Spring launch");

    for (label, project) in [("sealed", Some(&client_a)), ("open", Some(&launch)), ("outside projects", None)] {
        let root = lab.thread(project, &format!("The {label} root"));
        let at_depth = lab.chain(&root, ROOT_DEPTH, &format!("{label} helper"));
        starts(&mut lab, &at_depth, &format!("{} parents under the {label} root", ROOT_DEPTH));
        let past = lab.thread(None, &format!("{label} helper {}", ROOT_DEPTH + 1));
        lab.link(&past, &at_depth);
        let waits = fails_closed(&mut lab, &past, &format!("{} parents under the {label} root", ROOT_DEPTH + 1));
        assert_eq!(
            waits,
            Capacity::Reach { needs: ReachNeeds::Place, project: None, compartment: None },
            "{label}: names nothing above the walk"
        );
        let why = lab.entry(&past).and_then(|e| e.why).unwrap_or_default();
        for word in ["Client A", "vault"] {
            assert!(!why.contains(word), "{label}: says {word:?} from above the walk: {why:?}");
        }
    }
}

// --------------------------------------------------- cyclic lineages

/// A thread its own parent, and three in a ring, never start in a cloud
/// sandbox, whichever of the ring is wanted.
#[test]
fn a_cyclic_lineage_never_starts_in_a_cloud_sandbox() {
    let mut lab = lab("cycles");
    let launch = lab.w.project("Spring launch");
    let own = lab.thread(Some(&launch), "Its own parent");
    lab.link(&own, &own);
    fails_closed(&mut lab, &own, "its own parent");

    let t0 = lab.thread(Some(&launch), "Ring 0");
    let t1 = lab.thread(None, "Ring 1");
    let t2 = lab.thread(None, "Ring 2");
    lab.link(&t1, &t0);
    lab.link(&t2, &t1);
    lab.link(&t0, &t2);
    for (i, thread) in [&t2, &t1, &t0].into_iter().enumerate() {
        fails_closed(&mut lab, thread, &format!("ring member {}", 2 - i));
    }
}

// ----------------------------------------------------------- helpers

/// A helper of a straddler (outside projects, under an open project's
/// thread under a sealed root) is refused when its starter will not wait,
/// leaving no row, and queued, never running, when it will.
#[test]
fn a_straddlers_helper_never_starts_in_a_cloud_sandbox() {
    let mut lab = lab("helpers");
    let (client_a, _) = lab.sealed("Client A");
    let launch = lab.w.project("Spring launch");
    let sealed_root = lab.thread(Some(&client_a), "Sealed root");
    let open_middle = lab.thread(Some(&launch), "Open middle");
    let parent = lab.thread(None, "Starts helpers");
    // It runs first, while it straddles nothing; then the record has it
    // straddling, as a damaged or older one may.
    starts(&mut lab, &parent, "the parent, before it straddles");
    lab.link(&open_middle, &sealed_root);
    lab.link(&parent, &open_middle);

    let wanted = |no_queue: bool| {
        Command::HubHelperWanted(HelperWanted {
            id: None,
            parent: parent.clone(),
            title: "Look it up".into(),
            role: None,
            role_name: None,
            harness: None,
            model: Some(CAREFUL.into()),
            item: None,
            no_queue,
            wait_mode: None,
        })
    };
    let before = lab.threads();
    match lab.w.hub(wanted(true)) {
        Err(Rejected::Full { capacity, reason }) => {
            assert!(matches!(capacity, Capacity::Reach { needs: ReachNeeds::Place, .. }), "waits as if no place reached it: {capacity:?}");
            assert!(reason.contains("no place reaches"), "{reason}");
        }
        other => panic!("a straddler's helper that will not wait is refused as full: {other:?}"),
    }
    assert_eq!(lab.threads(), before, "a refused helper leaves no row");

    let queued = lab.w.hub(wanted(false)).expect("a helper that waits is taken");
    assert!(events_of(&queued.events, EventKind::TurnStarted).is_empty(), "no turn starts: {:?}", queued.events);
    let Output::Queued { waits_for, who, .. } = queued.output else { panic!("queued, never started: {:?}", queued.output) };
    assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}");
    let Runner::Thread { thread: helper } = who else { panic!("a thread waits: {who:?}") };
    let row = lab.row(&helper);
    assert_eq!(row.parent.map(|p| p.thread), Some(parent.clone()));
    assert_eq!((row.state, row.place, row.node), (ThreadState::Queued, None, None), "queued, nowhere");
    lab.churn();
    assert_eq!(lab.row(&helper).state, ThreadState::Queued, "still queued after room freed up");
}

// ---------------------------------------------------------- contacts

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's iMessage line, for contacts to write on.
fn imessage(lab: &mut Lab) {
    lab.w
        .hub(Command::HubPluginBuiltIn(PluginInstall {
            id: SENDBLUE.into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: format!("sha256:{}", SENDBLUE.len()),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{SENDBLUE}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
        }))
        .unwrap();
    lab.w.ok(
        lab.w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            ..ChannelAdd::default()
        }),
    );
}

/// A Read-only contact who wrote in, approved to run in boat.dev's
/// isolated sandboxes: their conversation.
fn contact_in_sandbox(lab: &mut Lab, name: &str, phone: &str) -> ThreadId {
    lab.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), format!("hi it's {name}"), 1)));
    let request = lab.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == phone).expect("their request").id;
    let contact: ContactId = made(&lab.w.ok(
        lab.w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::ReadOnly),
            runs_at: Some(RunsAt::Sandbox(lab.boat.clone())),
            name: Some(name.into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let thread = lab
        .w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact))
        .expect("their conversation");
    assert_eq!(thread.runs_at, Some(RunsAt::Sandbox(lab.boat.clone())), "the premise: pinned to boat.dev");
    thread.id
}

/// A contact's conversation in an isolated sandbox starts there; one whose
/// lineage loops or runs past `ROOT_DEPTH` parents never does.
#[test]
fn a_contacts_isolated_conversation_fails_closed_on_a_cyclic_or_truncated_lineage() {
    let mut lab = lab("contacts");
    imessage(&mut lab);

    let maya = contact_in_sandbox(&mut lab, "Maya", "+15550111");
    starts(&mut lab, &maya, "a contact's conversation in an isolated sandbox");

    let ali = contact_in_sandbox(&mut lab, "Ali", "+15550112");
    lab.link(&ali, &ali);
    fails_closed(&mut lab, &ali, "a contact's conversation that is its own parent");

    let sam = contact_in_sandbox(&mut lab, "Sam", "+15550113");
    let root = lab.thread(None, "Far root");
    // Its parent `ROOT_DEPTH` below the root: it is `ROOT_DEPTH + 1` below.
    let deep = lab.chain(&root, ROOT_DEPTH, "Far helper");
    lab.link(&sam, &deep);
    let waits = fails_closed(&mut lab, &sam, "a contact's conversation past ROOT_DEPTH parents");
    assert_eq!(waits, Capacity::Reach { needs: ReachNeeds::Place, project: None, compartment: None });
}

// ------------------------------------------- reach while one runs (#12793 L1)
//
// A running thread at no place whose work is sealed is held to the hub's own
// machine (which names no compartment) unless the hub said it placed the
// turn in a cloud sandbox of its own (`hub.turn_started` naming no node:
// `Thread::turn_in_sandbox`). Such a sandbox turn strands only once a seal or
// a move takes its work across a wall, as `start_in_sandbox` would never
// start it so. A reach set on a resource alone moves no work across a wall:
// no thread at no place makes it refused. `itm_01M9TV68AWG3BDC8KAFNMHGTG0`.

/// The hub says where `thread`'s running turn is: on `node`, or (none) in
/// its cloud sandbox.
fn turn_started_on(lab: &mut Lab, thread: &ThreadId, node: Option<NodeId>) {
    let turn = lab.row(thread).turn.expect("a turn, running");
    lab.w
        .hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false }))
        .unwrap();
}

/// `thread` starts in a cloud sandbox, and the hub says it placed the turn
/// there.
fn runs_in_its_sandbox(lab: &mut Lab, thread: &ThreadId, what: &str) {
    starts(lab, thread, what);
    assert!(!lab.row(thread).turn_in_sandbox, "{what}: not in a sandbox until the hub says so");
    turn_started_on(lab, thread, None);
    let row = lab.row(thread);
    assert!(row.turn_in_sandbox && row.node.is_none() && row.place.is_none(), "{what}: placed in its sandbox: {row:?}");
}

fn reach_set(target: ReachTarget, reach: Reach) -> Command {
    Command::ReachSet(ReachSet { inherit: false, target, reach: Some(reach), force: false })
}

fn seal(compartment: &CompartmentId) -> Command {
    Command::CompartmentUpdate(CompartmentUpdate { compartment: compartment.clone(), name: None, sealed: Some(true) })
}

fn put_in(project: &ProjectId, compartment: &CompartmentId) -> Command {
    Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment.clone()) })
}

/// `command` is refused while a thread runs, naming what it runs through.
fn refused_running(lab: &mut Lab, command: Command, through: &str, what: &str) {
    let said = lab.w.refused(lab.w.member(), command).to_string();
    assert!(said.contains("running there now") && said.contains(through), "{what}: names {through:?}: {said}");
}

fn open_compartment(lab: &mut Lab, name: &str) -> CompartmentId {
    made(&lab.w.ok(lab.w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: false })))
}

/// A wholly-sealed thread running in its cloud sandbox: a reach set on an
/// unrelated account or place is done before the hub says where its turn
/// is and after; so is one on the account it is bound to while that still
/// covers it. Its bound account narrowed away from it, or its project moved
/// where that account does not reach, is refused; unbound and placed in its
/// sandbox, its project moves to another sealed compartment.
#[test]
fn a_wholly_sealed_thread_in_a_cloud_sandbox_blocks_no_reach_set() {
    let mut lab = lab("reach-while-running");
    let (client_a, vault_a) = lab.sealed("Client A");
    let (client_d, _) = lab.sealed("Client D");
    let (_, vault_b) = lab.sealed("Client B");
    let (_, vault_c) = lab.sealed("Client C");
    // Placed in its sandbox while no account serves the model (so none
    // that leaves Client D out holds it back), and never bound.
    let other = lab.thread(Some(&client_d), "Other sealed work");
    runs_in_its_sandbox(&mut lab, &other, "wholly in Client D");
    account_for(&mut lab, "vault A", names_compartments(&[&vault_a]));
    account_for(&mut lab, "spare", Reach::everywhere());
    let desk = lab.w.place("Desk", 2);

    // Before the hub says where its turn is, and after.
    let sealed = lab.thread(Some(&client_a), "Sealed work");
    starts(&mut lab, &sealed, "wholly in Client A");
    let spare = reach_set(ReachTarget::Account { account: "spare".into() }, names_compartments(&[&vault_b]));
    assert_eq!(lab.w.ok(lab.w.member(), spare).output, Output::Done, "an unrelated account, before the hub says where it runs");
    turn_started_on(&mut lab, &sealed, None);
    assert!(lab.row(&sealed).turn_in_sandbox);
    let place = reach_set(ReachTarget::Place { place: desk }, names_compartments(&[&vault_b]));
    assert_eq!(lab.w.ok(lab.w.member(), place).output, Output::Done, "an unrelated place, after");

    // Bound to an account: it stands on that account.
    lab.w
        .hub(Command::HubThreadBound(ThreadBound { thread: sealed.clone(), account: "vault A".into(), from: None, why: "the gateway".into() }))
        .unwrap();
    assert_eq!(lab.row(&sealed).account.map(|b| b.name).as_deref(), Some("vault A"), "the premise: bound");
    let wider = reach_set(ReachTarget::Account { account: "vault A".into() }, names_compartments(&[&vault_a, &vault_b]));
    assert_eq!(lab.w.ok(lab.w.member(), wider).output, Output::Done, "its own account, still reaching it");
    let away = reach_set(ReachTarget::Account { account: "vault A".into() }, names_compartments(&[&vault_b]));
    refused_running(&mut lab, away, "its account", "its own account narrowed away from it");
    refused_running(&mut lab, put_in(&client_a, &vault_c), "its account", "its project moved where its account does not reach");
    let row = lab.row(&sealed);
    assert_eq!((row.state, row.project.as_ref()), (ThreadState::Running, Some(&client_a)), "nothing changed");

    // Unbound, placed in its sandbox: its project moves while it runs.
    assert_eq!(lab.w.ok(lab.w.member(), put_in(&client_d, &vault_c)).output, Output::Done, "its project moves");
    let row = lab.row(&other);
    assert!(row.state == ThreadState::Running && row.turn_in_sandbox, "it still runs in its sandbox: {row:?}");
}

/// A running sandbox thread whose work a seal or a move takes across a
/// wall is refused, naming its cloud sandbox: what `start_in_sandbox`
/// would never start, it is never left running.
#[test]
fn a_seal_or_move_that_takes_a_sandbox_thread_across_a_wall_is_refused() {
    let mut lab = lab("straddle-while-running");
    let launch = lab.w.project("Spring launch");
    let sandbox_wall = "its cloud sandbox, across a sealed wall";

    // (a) Its root's compartment sealed under an open project's helper.
    let site = lab.w.project("Daybreak site");
    let daybreak = open_compartment(&mut lab, "Daybreak");
    lab.w.ok(lab.w.member(), put_in(&site, &daybreak));
    let root = lab.thread(Some(&site), "Daybreak root");
    let helper = lab.thread(Some(&launch), "Open helper");
    lab.link(&helper, &root);
    runs_in_its_sandbox(&mut lab, &helper, "an open helper under an open root");
    refused_running(&mut lab, seal(&daybreak), sandbox_wall, "sealing its root's compartment");
    assert!(!lab.w.store.find::<Compartment>(daybreak.as_str()).unwrap().unwrap().sealed, "not sealed");

    // (b) Moved into a sealed project while its root stays open.
    let (client_a, _) = lab.sealed("Client A");
    let open_root = lab.thread(Some(&launch), "Open root");
    let moving = lab.thread(None, "Moving helper");
    lab.link(&moving, &open_root);
    runs_in_its_sandbox(&mut lab, &moving, "a helper outside projects under an open root");
    refused_running(
        &mut lab,
        Command::ThreadMove(ThreadMove { thread: moving.clone(), project: Some(client_a.clone()) }),
        sandbox_wall,
        "moving it into a sealed project",
    );
    assert_eq!(lab.row(&moving).project, None, "not moved");

    // (c) Its project moved from one sealed compartment to another while
    // its root's stays.
    let (first, c1) = lab.sealed("First");
    let second = lab.w.project("Second");
    lab.w.ok(lab.w.member(), put_in(&second, &c1));
    let (_, c2) = lab.sealed("Elsewhere");
    let sealed_root = lab.thread(Some(&first), "Sealed root");
    let split = lab.thread(Some(&second), "Sealed helper");
    lab.link(&split, &sealed_root);
    runs_in_its_sandbox(&mut lab, &split, "a helper wholly in the first compartment");
    refused_running(&mut lab, put_in(&second, &c2), sandbox_wall, "moving its project to another sealed compartment");
    let kept = lab.w.store.find::<Project>(second.as_str()).unwrap().unwrap();
    assert_eq!(kept.compartment.as_ref(), Some(&c1), "not moved");
}

/// Where the turn was placed, not where the thread would run now, decides:
/// a turn on the hub's own machine stays held to it when a target names a
/// sandbox before the hub says where it runs, or after it said the hub's
/// node. A turn the hub placed in its sandbox lets the seal through, and a
/// reach set after it.
#[test]
fn a_seal_is_judged_by_where_the_turn_was_placed() {
    let hub_machine = "the hub's own machine";
    for case in ["admitted", "on the hub's node", "in its sandbox"] {
        let mut lab = lab(&format!("placed-{}", case.replace(' ', "-").replace('\'', "")));
        let in_sandbox = case == "in its sandbox";
        if !in_sandbox {
            lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));
        }
        assert!(lab.w.store.all::<Place>().unwrap().iter().all(|p| !p.kind.takes_threads()), "the premise: no place takes threads");
        let site = lab.w.project("Daybreak site");
        let daybreak = open_compartment(&mut lab, "Daybreak");
        lab.w.ok(lab.w.member(), put_in(&site, &daybreak));
        account_for(&mut lab, "spare", Reach::everywhere());
        let running = if in_sandbox {
            lab.thread(Some(&site), "Running work")
        } else {
            made(&lab.w.ok(lab.w.member(), Command::ThreadCreate(new_thread(Some(&site), "Running work"))))
        };
        assert_eq!(lab.want(&running).output, Output::Started, "{case}: starts");
        let row = lab.row(&running);
        assert_eq!((row.state, row.place, row.node), (ThreadState::Running, None, None), "{case}: running at no place");

        match case {
            "admitted" => {
                // Placed on the hub's machine; the project's target names a
                // sandbox before the hub says where the turn runs.
                let boat = lab.boat.clone();
                lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: site.clone(), target: Some(ExecTarget::Sandbox { provider: boat }) }));
                refused_running(&mut lab, seal(&daybreak), hub_machine, case);
            }
            "on the hub's node" => {
                turn_started_on(&mut lab, &running, Some(NodeId::from_ulid(ulid::Ulid::new())));
                let boat = lab.boat.clone();
                lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::Sandbox { provider: boat }) }));
                assert!(!lab.row(&running).turn_in_sandbox);
                refused_running(&mut lab, seal(&daybreak), hub_machine, case);
            }
            _ => {
                // Until the hub says where it runs, it is held as on the hub's
                // machine; once it says the sandbox, the seal is done.
                refused_running(&mut lab, seal(&daybreak), hub_machine, &format!("{case}, before the hub says so"));
                turn_started_on(&mut lab, &running, None);
                assert!(lab.row(&running).turn_in_sandbox);
                assert_eq!(lab.w.ok(lab.w.member(), seal(&daybreak)).output, Output::Done, "{case}: sealed");
                assert_eq!(lab.row(&running).state, ThreadState::Running, "{case}: still runs, now wholly sealed");
                let spare = reach_set(ReachTarget::Account { account: "spare".into() }, Reach::nowhere());
                assert_eq!(lab.w.ok(lab.w.member(), spare).output, Output::Done, "{case}: an unrelated reach is set while it runs");
            }
        }
        if case != "in its sandbox" {
            assert!(!lab.w.store.find::<Compartment>(daybreak.as_str()).unwrap().unwrap().sealed, "{case}: not sealed");
        }
    }
}

// ------------------------------- where the hub placed it (#13843, #13788)
//
// `hub.turn_started` judges where the hub placed a turn at no place against
// the record as it is then, not as it was when the turn was let in: a
// target cleared in between leaves the runner placing a sealed turn on any
// connected node, where nothing reaches it. Such a placing is refused,
// nothing written, and the hub ends the turn instead of sending it; so is a
// turn in its cloud sandbox whose work straddles a sealed wall.
// `itm_01M9VMF4PEZ00313PVP0WKJMDA`.

fn a_node() -> NodeId {
    NodeId::from_ulid(ulid::Ulid::new())
}

/// The hub says `thread`'s running turn is on `node` (or, none, in its
/// cloud sandbox), and is refused: why, and the row left as it was.
fn placing_refused(lab: &mut Lab, thread: &ThreadId, node: Option<NodeId>, what: &str) -> String {
    let before = lab.row(thread);
    let turn = before.turn.clone().expect("a turn, running");
    let refused = lab.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false }));
    let Err(Rejected::Invalid { reason }) = refused else { panic!("{what}: refused as invalid, but gave {refused:?}") };
    assert!(reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED), "{what}: says it may not run there: {reason}");
    let after = lab.row(thread);
    assert_eq!(
        (after.state, after.node.clone(), after.place.clone(), after.turn_in_sandbox, after.rev),
        (before.state, before.node.clone(), before.place.clone(), before.turn_in_sandbox, before.rev),
        "{what}: nothing written"
    );
    reason
}

/// A sealed thread let into its cloud sandbox whose target is cleared
/// before the hub places its turn is refused any machine; in its sandbox it
/// is taken. Placed in its sandbox first and then on a machine (its link
/// lost, its target cleared), the machine is refused all the same. Open
/// work at no place still runs on the hub's own machine.
#[test]
fn a_sealed_turn_at_no_place_is_refused_a_machine_once_its_target_is_cleared() {
    let mut lab = lab("placing-target-cleared");
    let (client_a, _) = lab.sealed("Client A");

    // Let in, its target cleared, then placed.
    let sealed = lab.thread(Some(&client_a), "Sealed work");
    starts(&mut lab, &sealed, "wholly in Client A");
    lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));
    let why = placing_refused(&mut lab, &sealed, Some(a_node()), "a sealed turn on a machine at no place");
    assert!(why.contains(pill_record::NO_PLACE_SEALED), "{why}");
    turn_started_on(&mut lab, &sealed, None);
    let row = lab.row(&sealed);
    assert!(row.state == ThreadState::Running && row.node.is_none() && row.place.is_none(), "in its sandbox it is taken: {row:?}");
    // Its target gone, the record never takes it as placed in a sandbox: a
    // seal or a move still fails closed on it.
    assert!(!row.turn_in_sandbox, "not held as in a sandbox once its target is cleared: {row:?}");

    // Placed in its sandbox, then on a machine once its target is cleared.
    let boat = lab.boat.clone();
    lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::Sandbox { provider: boat }) }));
    let (client_b, _) = lab.sealed("Client B");
    let moved = lab.thread(Some(&client_b), "Sealed work, placed again");
    runs_in_its_sandbox(&mut lab, &moved, "wholly in Client B");
    lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));
    placing_refused(&mut lab, &moved, Some(a_node()), "a sealed sandbox turn placed again on a machine");
    assert!(lab.row(&moved).turn_in_sandbox, "still where it was placed");

    // Open work at no place, on the hub's own machine: taken.
    let open = made(&lab.w.ok(lab.w.member(), Command::ThreadCreate(new_thread(None, "Open work"))));
    assert_eq!(lab.want(&open).output, Output::Started, "open work starts");
    assert_eq!(lab.row(&open).place, None, "the premise: at no place");
    let node = a_node();
    turn_started_on(&mut lab, &open, Some(node.clone()));
    assert_eq!(lab.row(&open).node, Some(node), "open work runs on the hub's own machine");
}

/// A turn whose work came to straddle a sealed wall after it was let in
/// (as a damaged or older record may hold it) is refused its cloud
/// sandbox, as `start_in_sandbox` would never have started it.
#[test]
fn a_straddling_turn_is_refused_its_cloud_sandbox() {
    let mut lab = lab("placing-straddle");
    let (client_a, _) = lab.sealed("Client A");
    let launch = lab.w.project("Spring launch");
    let sealed_root = lab.thread(Some(&client_a), "Sealed root");
    let open_middle = lab.thread(Some(&launch), "Open middle");
    let straddler = lab.thread(None, "Straddles");
    starts(&mut lab, &straddler, "before it straddles");
    lab.link(&open_middle, &sealed_root);
    lab.link(&straddler, &open_middle);
    let why = placing_refused(&mut lab, &straddler, None, "a straddler in its cloud sandbox");
    assert!(why.contains(pill_record::SANDBOX_STRADDLES), "{why}");
    let why = placing_refused(&mut lab, &straddler, Some(a_node()), "a sealed straddler on a machine at no place");
    assert!(why.contains(pill_record::NO_PLACE_SEALED), "{why}");
}

/// `hub.turn_begun` and `hub.thread_holds_work` name a sandbox too, and are
/// held to the same wall. A straddler's turn its sandbox began is never let
/// in; one weighed as in a provider's shared sandboxes, which only the
/// hub's placing holds to the wall, is refused with nothing written; and
/// work it holds is noted, placed nowhere.
#[test]
fn a_straddler_is_placed_in_no_sandbox_by_a_begun_turn_or_by_work_it_holds() {
    let mut lab = lab("begun-straddle");
    let boat = lab.boat.clone();
    lab.w.ok(
        lab.w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-jobs".into(), name: Some("Jobs only".into()), credential: None, fields: Some(SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }),
    );
    let jobs = workspace(&lab.w).sandbox_providers.into_iter().find(|p| p.name == "Jobs only").unwrap();
    assert!(!jobs.supports_threads(), "the premise: it runs no thread");
    let (client_a, _) = lab.sealed("Client A");
    let launch = lab.w.project("Spring launch");
    let sealed_root = lab.thread(Some(&client_a), "Sealed root");
    let open_middle = lab.thread(Some(&launch), "Open middle");
    lab.link(&open_middle, &sealed_root);
    let begun = |thread: &ThreadId, provider: &SandboxProviderId| {
        Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(a_node()), sandbox_provider: Some(provider.clone()), sandbox_workspace: None, in_vm: false })
    };

    let own = lab.thread(None, "Straddles, in a sandbox of its own");
    lab.link(&own, &open_middle);
    let out = lab.w.hub(begun(&own, &boat)).unwrap().output;
    assert!(matches!(out, Output::Queued { .. }), "never let in: {out:?}");
    let row = lab.row(&own);
    assert!(row.state == ThreadState::Queued && !row.turn_in_sandbox && row.turn_sandbox_provider.is_none(), "{row:?}");

    let shared = lab.thread(None, "Straddles, in shared sandboxes");
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: shared.clone(), target: Some(ExecTarget::Sandbox { provider: jobs.id.clone() }), continue_with: None }));
    lab.link(&shared, &open_middle);
    let before = lab.row(&shared);
    let refused = lab.w.hub(begun(&shared, &jobs.id));
    let Err(Rejected::Invalid { reason }) = refused else { panic!("refused as a placing: {refused:?}") };
    assert!(reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED) && reason.contains(pill_record::SANDBOX_STRADDLES), "{reason}");
    assert_eq!(lab.row(&shared), before, "nothing written");

    let held = lab.thread(None, "Straddles, holding work");
    lab.link(&held, &open_middle);
    lab.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: held.clone(), holds_work: true, drains: false, sandbox_provider: Some(boat), sandbox_workspace: None })).unwrap();
    let row = lab.row(&held);
    assert!(row.holds_work && !row.turn_in_sandbox && row.turn_sandbox_provider.is_none(), "{row:?}");
}

/// A turn let in and not placed yet is held as on the hub's own machine,
/// though its thread's last turn left work in its sandbox, which the row
/// still names: a seal waits until the hub says where the turn runs.
#[test]
fn a_seal_waits_for_a_turn_not_placed_though_its_thread_works_in_a_sandbox() {
    let mut lab = lab("seal-held-work");
    let boat = lab.boat.clone();
    let site = lab.w.project("Daybreak site");
    let daybreak = open_compartment(&mut lab, "Daybreak");
    lab.w.ok(lab.w.member(), put_in(&site, &daybreak));
    let running = lab.thread(Some(&site), "Running work");
    lab.w.hub(Command::HubTurnBegun(TurnBegun { thread: running.clone(), person_waiting: false, node: Some(a_node()), sandbox_provider: Some(boat), sandbox_workspace: None, in_vm: false })).unwrap();
    lab.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: running.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    lab.w.hub(Command::HubTurnEnded(OnThread { thread: running.clone() })).unwrap();
    assert_eq!(lab.want(&running).output, Output::Started);
    let row = lab.row(&running);
    assert!(row.turn_in_sandbox && row.turn_unsaid, "the premise: its work's sandbox, its turn not placed: {row:?}");
    refused_running(&mut lab, seal(&daybreak), "the hub's own machine", "before the hub says where the turn runs");
    turn_started_on(&mut lab, &running, None);
    assert_eq!(lab.w.ok(lab.w.member(), seal(&daybreak)).output, Output::Done, "placed in its sandbox: sealed");
}

/// `hub.turn_started` for `thread`'s running turn under the command id
/// `id`, on `node` (none: its sandbox) at `place`.
fn started_as(lab: &mut Lab, id: &str, thread: &ThreadId, node: Option<NodeId>, place: Option<PlaceId>) -> Result<Applied, Rejected> {
    let turn = lab.row(thread).turn.expect("a turn, running");
    let start = Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false });
    lab.w.store.apply(&Envelope::new(id, Actor::Hub, start), lab.w.now)
}

/// A place the hub moves a turn to that does not reach its work is refused,
/// nothing written, whether it would move there or not; one that does
/// reach it takes the turn.
#[test]
fn a_place_that_does_not_reach_the_work_is_refused_at_turn_started() {
    let mut lab = lab("placing-place-reach");
    let (client_a, _) = lab.sealed("Client A");
    let desk = lab.w.place("Desk", 4);
    let node = a_node();

    let sealed = lab.thread(Some(&client_a), "Sealed work");
    starts(&mut lab, &sealed, "wholly in Client A");
    let turn = lab.row(&sealed).turn.expect("running");
    let start = Command::HubTurnStarted(TurnStart { thread: sealed.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: Some(desk.clone()), message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false });
    let refused = lab.w.hub(start);
    let Err(Rejected::Invalid { reason }) = refused else { panic!("a place out of reach is refused: {refused:?}") };
    assert!(reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED) && reason.contains("Desk does not reach its work"), "{reason}");
    let row = lab.row(&sealed);
    assert_eq!((row.place, row.node), (None, None), "nothing written");

    // Open work moved to the desk, which reaches it: taken there.
    let open = lab.thread(None, "Open work");
    starts(&mut lab, &open, "open work");
    started_as(&mut lab, "start-open-at-desk", &open, Some(node.clone()), Some(desk.clone())).expect("a place that reaches it takes it");
    let row = lab.row(&open);
    assert_eq!((row.place, row.node), (Some(desk), Some(node)), "runs at the desk");
}

/// The hub names where a turn runs in its command's id
/// (`turn-started:<thread>:<turn>:<where>`): the same placing told again
/// changes nothing, the same id for another placing is refused as reused,
/// and a placing elsewhere under its own id is judged again: a sealed turn
/// placed in its sandbox, then on a machine once its target is cleared, is
/// refused the machine rather than answered with the first.
#[test]
fn each_placing_of_a_turn_is_judged_under_its_own_id() {
    let mut lab = lab("placing-ids");
    let (client_a, _) = lab.sealed("Client A");
    let sealed = lab.thread(Some(&client_a), "Sealed work");
    starts(&mut lab, &sealed, "wholly in Client A");
    let turn = lab.row(&sealed).turn.expect("running");
    let in_sandbox = format!("turn-started:{sealed}:{turn}:sandbox");
    started_as(&mut lab, &in_sandbox, &sealed, None, None).expect("placed in its sandbox");
    assert!(lab.row(&sealed).turn_in_sandbox, "the premise: placed in its sandbox");
    started_as(&mut lab, &in_sandbox, &sealed, None, None).expect("the same placing told again");

    lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));
    let node = a_node();
    let reused = started_as(&mut lab, &in_sandbox, &sealed, Some(node.clone()), None);
    assert!(matches!(reused, Err(Rejected::IdReused { .. })), "one id is one placing: {reused:?}");
    let on_machine = format!("turn-started:{sealed}:{turn}:{node}");
    let judged = started_as(&mut lab, &on_machine, &sealed, Some(node), None);
    let Err(Rejected::Invalid { reason }) = judged else { panic!("placed again on a machine, judged again: {judged:?}") };
    assert!(reason.contains(pill_record::NO_PLACE_SEALED), "{reason}");
    let row = lab.row(&sealed);
    assert!(row.turn_in_sandbox && row.node.is_none(), "still where it was first placed: {row:?}");
}
