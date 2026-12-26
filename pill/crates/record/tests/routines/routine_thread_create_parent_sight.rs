//! A routine's run starts a thread (`thread.create`) only under a parent its
//! scope sees, in its own project (`routine::may_act`, kept closed again in
//! `run::create_thread`):
//!
//! - A parent the routine may not see (a sealed compartment's thread, a
//!   helper of one, a straddler, the owner's assistant or a helper of his, a
//!   contact's conversation) reads, word for word, as a parent that is not
//!   there, in a run and in a test run alike (never a test run's skip): no
//!   answer tells one from the other, and no thread is made. The wall holds
//!   both ways: a sealed project's routine is told open work, Home's and
//!   another compartment's work is not there.
//! - A parent it sees in another project (another open project's thread,
//!   Home's, a sibling project's behind the same wall) is elsewhere: a
//!   project's routine acts inside its own project.
//! - A contact's routine starts only its own top-level conversation: any
//!   parent at all, a ghost's included, is refused alike in the contact's own
//!   name, before the parent is read.
//! - Still allowed: a workspace routine under the open work and Home threads
//!   it sees, a project's routine under its own project's, the owner's
//!   assistant routine under his conversation and open work, a contact's
//!   routine with no parent.
//!
//! `itm_01M9T291BED456CE16V1MECD16` (`#12204` Lead 3, `#12555`).
//!
//! Run with `cargo test -p pill-record --test routines routine_thread_create_parent_sight::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";
const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const OWNER_PHONE: &str = "+15550100";
const SENDBLUE: &str = "dev.pill.sendblue";
const ELSEWHERE: &str = "a routine acts inside its own project";
const MAYAS_OWN: &str = "Maya's routine acts only in Maya's own conversations";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn id<T: std::str::FromStr>(s: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    s.parse().expect("a well-formed id")
}

fn ghost() -> ThreadId {
    id(GHOST_THREAD)
}

fn ghost_ask() -> AskId {
    id(GHOST_ASK)
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

fn thread_count(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

const BOTH: [ParentAs; 2] = [ParentAs::Helper, ParentAs::Handoff];

/// A thread in `project`, under `parent` as `parent_as`.
fn under(parent: &ThreadId, parent_as: ParentAs, project: Option<&ProjectId>) -> Command {
    Command::ThreadCreate(under_with(parent, parent_as, project, None))
}

fn under_with(parent: &ThreadId, parent_as: ParentAs, project: Option<&ProjectId>, ask: Option<&AskId>) -> ThreadCreate {
    let mut create = new_thread(project, "Follow up");
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    create.ask = ask.cloned();
    create
}

/// Two refusals read the same, word for word, once each names the id it
/// was given.
fn alike(kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(missing_id, "<id>"),
        "{what}: what the routine may not see and what is not there read apart"
    );
}

/// Refused as a row of `kind` that is not there, word for word as `missing`.
fn hidden_as(kind: RowKind, kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (kept, missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as nothing");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (kind, kept_id), "{what}: {kept:?}");
    assert_eq!((missing_row.kind, missing_row.id.as_str()), (kind, missing_id), "{what}: {missing:?}");
    alike(kept, kept_id, missing, missing_id, what);
}

/// Refused as not allowed, for exactly `reason`.
fn not_allowed_for(refused: &Rejected, reason: &str, what: &str) {
    assert!(matches!(refused, Rejected::NotAllowed { reason: said } if said == reason), "{what}: {refused:?}");
}

/// `by` starting a thread under `kept` is told, word for word, what it is
/// told under a ghost; no thread is made either way.
fn parent_is_ghost(w: &mut World, by: &Actor, kept: &ThreadId, project: Option<&ProjectId>, what: &str) {
    for parent_as in BOTH {
        let what = format!("{what} ({parent_as:?})");
        let before = thread_count(w);
        let refused = w.refused(by.clone(), under(kept, parent_as, project));
        let gone = w.refused(by.clone(), under(&ghost(), parent_as, project));
        hidden_as(RowKind::Thread, &refused, kept.as_str(), &gone, GHOST_THREAD, &what);
        for name in ["Maya", "Noor"] {
            assert!(!format!("{refused} {refused:?}").contains(name), "{what}: the refusal names {name}: {refused:?}");
        }
        assert_eq!(thread_count(w), before, "{what}: a thread was made");
    }
}

/// `by` starting a thread under `seen` is refused as elsewhere; nothing made.
fn parent_is_elsewhere(w: &mut World, by: &Actor, seen: &ThreadId, project: Option<&ProjectId>, what: &str) {
    for parent_as in BOTH {
        let what = format!("{what} ({parent_as:?})");
        let before = thread_count(w);
        not_allowed_for(&w.refused(by.clone(), under(seen, parent_as, project)), ELSEWHERE, &what);
        assert_eq!(thread_count(w), before, "{what}: a thread was made");
    }
}

/// `by` starts a thread under `parent`: made in a run, with its parent kept;
/// skipped in a test run, with nothing made.
fn starts_under(w: &mut World, by: &Actor, test: bool, parent: &ThreadId, project: Option<&ProjectId>, what: &str) {
    for parent_as in BOTH {
        let what = format!("{what} ({parent_as:?})");
        let before = thread_count(w);
        let applied = w.ok(by.clone(), under(parent, parent_as, project));
        if test {
            assert!(matches!(applied.output, Output::Skipped { .. }), "{what}: {:?}", applied.output);
            assert_eq!(thread_count(w), before, "{what}: a test run made a thread");
        } else {
            let made_id: ThreadId = made(&applied);
            let made_row = row(w, &made_id);
            assert_eq!(made_row.parent, Some(ThreadParent { thread: parent.clone(), parent_as }), "{what}: its parent");
            assert_eq!(made_row.project.as_ref(), project, "{what}: its project");
            assert_eq!(thread_count(w), before + 1, "{what}: no thread was made");
        }
    }
}

struct Walls {
    client_a: ProjectId,
    client_b: ProjectId,
    client_c: ProjectId,
    launch: ProjectId,
    office: ProjectId,
}

/// Two sealed compartments (A: Client A and Client B; C: Client C) and two
/// open projects.
fn walls(w: &mut World) -> Walls {
    let a: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "A", "sealed": true }))));
    let c: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "C", "sealed": true }))));
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    let client_c = w.project("Client C");
    for (project, compartment) in [(&client_a, &a), (&client_b, &a), (&client_c, &c)] {
        w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    }
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    Walls { client_a, client_b, client_c, launch, office }
}

/// The owner's conversation with the assistant and two contacts'
/// conversations (Maya's and Noor's), on an iMessage line.
struct Lines {
    owner: ThreadId,
    maya: ThreadId,
    noor: ThreadId,
}

fn lines(w: &mut World) -> Lines {
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::Groups,
            addresses: vec!["phone".into(), "email".into(), "group_id".into()],
            voices: false,
            ..PluginOffers::default()
        },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(owner.clone()),
            ..ChannelAdd::default()
        }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "what's on today?", 1)));
    let owner = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_tier == Tier::Owner))
        .expect("the owner's conversation")
        .id;
    let place = w.place("Guests", 4);
    let contact = |w: &mut World, name: &str, phone: &str, at: Millis| -> ThreadId {
        let from = ChannelAddress { kind: "phone".into(), address: phone.into() };
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from.clone(), format!("hi it's {name}"), at)));
        let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == from.address).unwrap().id;
        w.ok(
            w.member(),
            Command::AssistantContactApprove(ContactApprove {
                request,
                access: AccessChoice::preset(Tier::Trusted),
                runs_at: Some(RunsAt::Place(place.clone())),
                name: Some(name.into()),
                contact: None,
                confirm_preapproval: false,
                messages: Vec::new(),
                change_access: false,
            }),
        );
        let theirs = |w: &World| {
            w.store
                .all::<Thread>()
                .unwrap()
                .into_iter()
                .find(|t| t.contact_conversation() && t.assistant.as_ref().is_some_and(|tag| tag.contact_name == name))
        };
        if theirs(w).is_none() {
            w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "are you there?", at + 1)));
        }
        theirs(w).unwrap_or_else(|| panic!("{name}'s conversation")).id
    };
    let maya = contact(w, "Maya", "+15550111", 10);
    let noor = contact(w, "Noor", "+15550122", 20);
    Lines { owner, maya, noor }
}

/// A thread the member starts with a parent: a helper of it.
fn helper_of(w: &mut World, parent: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A routine of `scope` that starts a new thread each run, running now: in
/// a test run when `test`.
fn routine(w: &mut World, scope: Scope, name: &str, test: bool) -> Actor {
    let create = RoutineCreate {
        id: None,
        scope,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::turn("Follow up on the night."),
        settings: RoutineSettings::default(),
        gate: None,
    };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    if test {
        w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: routine.clone() }));
    }
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let open = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().running.expect("a run goes");
    assert_eq!(open.test, test, "{name}: the run's kind");
    Actor::Routine { routine }
}

fn project_routine(w: &mut World, project: &ProjectId, name: &str, test: bool) -> Actor {
    routine(w, Scope::Project { project: project.clone() }, name, test)
}

/// An assistant routine of `owner` (a contact; `None` for the owner's own)
/// on the iMessage line, that runs now.
fn assistant_routine(w: &mut World, owner: Option<ContactId>, name: &str) -> Actor {
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner,
            line: "imessage".into(),
            when: RoutineWhen::Manual,
            text: "Send the plan".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    Actor::Routine { routine }
}

/// An open ask `by` raises.
fn raise(w: &mut World, by: &ThreadId, title: &str) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    made(&w.ok(
        World::agent(by),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(by.clone()),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

/// Everything the stories start from.
struct Story {
    w: World,
    walls: Walls,
    lines: Lines,
    /// Client A's thread.
    sealed: ThreadId,
    /// A helper of it, outside projects.
    sealed_helper: ThreadId,
    /// A helper of it in the open project: straddling the wall.
    straddler: ThreadId,
    /// Client B's thread, behind the same wall as Client A.
    sibling: ThreadId,
    /// Client C's thread, behind another wall.
    other_sealed: ThreadId,
    /// The open projects' threads, and one outside projects.
    launch: ThreadId,
    office: ThreadId,
    home: ThreadId,
    /// A helper of the owner's assistant, outside projects.
    owners_helper: ThreadId,
}

fn story() -> Story {
    let mut w = World::new();
    let walls = walls(&mut w);
    let lines = lines(&mut w);
    let sealed = w.thread(Some(&walls.client_a), "Client A plans");
    let sealed_helper = helper_of(&mut w, &sealed, None, "Client A research");
    let straddler = helper_of(&mut w, &sealed, Some(&walls.launch), "Spring launch, from Client A");
    let sibling = w.thread(Some(&walls.client_b), "Client B plans");
    let other_sealed = w.thread(Some(&walls.client_c), "Client C notes");
    let launch = w.thread(Some(&walls.launch), "Print quotes");
    let office = w.thread(Some(&walls.office), "Boxes");
    let home = w.thread(None, "Setting up");
    let owners_helper = helper_of(&mut w, &lines.owner, None, "Dinner research");
    assert_eq!(row(&w, &sealed_helper).project, None, "the premise: the sealed thread's helper is outside projects");
    assert_eq!(row(&w, &straddler).project.as_ref(), Some(&walls.launch), "the premise: the straddler is in the open project");
    assert_eq!(row(&w, &owners_helper).project, None, "the premise: his helper is outside projects");
    Story { w, walls, lines, sealed, sealed_helper, straddler, sibling, other_sealed, launch, office, home, owners_helper }
}

/// Scenario 1: An open workspace routine and an open project's routine, in a run and
/// in a test run, are told every parent they may not see is not there, word
/// for word as a ghost: never a test run's skip, never elsewhere.
#[test]
fn open_routines_read_an_unseen_parent_as_a_ghost() {
    let Story { mut w, walls, lines, sealed, sealed_helper, straddler, owners_helper, .. } = story();
    let launch = walls.launch.clone();
    let routines = [
        ("workspace routine's run", routine(&mut w, Scope::Workspace, "Nightly", false), None),
        ("workspace routine's test run", routine(&mut w, Scope::Workspace, "Nightly, in test", true), None),
        ("Launch routine's run", project_routine(&mut w, &launch, "Launch nightly", false), Some(&launch)),
        ("Launch routine's test run", project_routine(&mut w, &launch, "Launch nightly, in test", true), Some(&launch)),
    ];
    for (who, by, project) in &routines {
        for (target, kept) in [
            ("sealed thread", &sealed),
            ("sealed thread's helper outside projects", &sealed_helper),
            ("straddler", &straddler),
            ("owner's assistant", &lines.owner),
            ("owner's assistant's helper", &owners_helper),
            ("Maya's conversation", &lines.maya),
        ] {
            parent_is_ghost(&mut w, by, kept, *project, &format!("{who} -> {target}"));
        }
    }
}

/// Scenario 1: With an ask too: an unseen parent behind a seen ask is no thread, as a
/// ghost parent is; a seen parent with an unseen ask is no ask, as a ghost
/// ask is. Nothing is made.
#[test]
fn open_routines_check_parent_and_ask_together() {
    let Story { mut w, walls, lines, sealed, launch: launch_thread, .. } = story();
    let launch = walls.launch.clone();
    let seen_ask = raise(&mut w, &launch_thread, "Which printer?");
    let held_ask = raise(&mut w, &lines.owner, "Book the private dinner?");
    let routines = [
        ("Launch routine's run", project_routine(&mut w, &launch, "Launch nightly", false)),
        ("Launch routine's test run", project_routine(&mut w, &launch, "Launch nightly, in test", true)),
    ];
    for (who, by) in &routines {
        for parent_as in BOTH {
            let before = thread_count(&w);
            let what = format!("{who} -> sealed parent, seen ask ({parent_as:?})");
            let send = |parent: &ThreadId, ask: &AskId| Command::ThreadCreate(under_with(parent, parent_as, Some(&launch), Some(ask)));
            let refused = w.refused(by.clone(), send(&sealed, &seen_ask));
            let gone = w.refused(by.clone(), send(&ghost(), &seen_ask));
            hidden_as(RowKind::Thread, &refused, sealed.as_str(), &gone, GHOST_THREAD, &what);
            let what = format!("{who} -> seen parent, held ask ({parent_as:?})");
            let refused = w.refused(by.clone(), send(&launch_thread, &held_ask));
            let gone = w.refused(by.clone(), send(&launch_thread, &ghost_ask()));
            hidden_as(RowKind::Ask, &refused, held_ask.as_str(), &gone, GHOST_ASK, &what);
            assert_eq!(thread_count(&w), before, "{who}: a thread was made");
        }
    }
}

/// Scenario 2: The wall holds both ways: a sealed project's routine is told open
/// work, Home's, another compartment's and the assistant's are not there,
/// word for word as a ghost; a sibling project's behind its own wall is
/// elsewhere; under its own project's thread, it starts one.
#[test]
fn a_sealed_projects_routine_starts_threads_only_under_its_own_project() {
    let Story { mut w, walls, lines, sealed, sibling, other_sealed, launch, home, .. } = story();
    let client_a = walls.client_a.clone();
    let routines = [
        ("Client A routine's run", project_routine(&mut w, &client_a, "Client A nightly", false), false),
        ("Client A routine's test run", project_routine(&mut w, &client_a, "Client A nightly, in test", true), true),
    ];
    for (who, by, _) in &routines {
        for (target, kept) in [
            ("open project's thread", &launch),
            ("Home thread", &home),
            ("another compartment's thread", &other_sealed),
            ("owner's assistant", &lines.owner),
            ("Maya's conversation", &lines.maya),
        ] {
            parent_is_ghost(&mut w, by, kept, Some(&client_a), &format!("{who} -> {target}"));
        }
        parent_is_elsewhere(&mut w, by, &sibling, Some(&client_a), &format!("{who} -> sibling project's thread"));
    }
    for (who, by, test) in &routines {
        starts_under(&mut w, by, *test, &sealed, Some(&client_a), &format!("{who} -> its own project's thread"));
    }
}

/// Scenario 3: An open project's routine, under a thread it sees in another open
/// project or outside projects, is elsewhere, in a run and a test run; under
/// its own project's thread, it starts one.
#[test]
fn an_open_projects_routine_starts_threads_only_under_its_own_project() {
    let Story { mut w, walls, launch, office, home, .. } = story();
    let project = walls.launch.clone();
    let routines = [
        ("Launch routine's run", project_routine(&mut w, &project, "Launch nightly", false), false),
        ("Launch routine's test run", project_routine(&mut w, &project, "Launch nightly, in test", true), true),
    ];
    for (who, by, _) in &routines {
        parent_is_elsewhere(&mut w, by, &office, Some(&project), &format!("{who} -> another project's thread"));
        parent_is_elsewhere(&mut w, by, &home, Some(&project), &format!("{who} -> a Home thread"));
    }
    for (who, by, test) in &routines {
        starts_under(&mut w, by, *test, &launch, Some(&project), &format!("{who} -> its own project's thread"));
    }
}

/// Scenario 4: A workspace routine still starts threads under the open work and Home
/// threads it sees.
#[test]
fn a_workspace_routine_starts_threads_under_open_work_it_sees() {
    let Story { mut w, walls, launch, office, home, .. } = story();
    let routines = [
        ("workspace routine's run", routine(&mut w, Scope::Workspace, "Nightly", false), false),
        ("workspace routine's test run", routine(&mut w, Scope::Workspace, "Nightly, in test", true), true),
    ];
    for (who, by, test) in &routines {
        starts_under(&mut w, by, *test, &home, None, &format!("{who} -> Home thread"));
        starts_under(&mut w, by, *test, &launch, Some(&walls.launch), &format!("{who} -> Launch thread"));
        starts_under(&mut w, by, *test, &office, Some(&walls.office), &format!("{who} -> office thread"));
    }
}

/// Scenario 5: The owner's assistant routine starts threads under his conversation
/// and open work, and is told a sealed thread, a straddler and a contact's
/// conversation are not there, word for word as a ghost.
#[test]
fn the_owners_routine_starts_threads_under_what_he_sees() {
    let Story { mut w, walls, lines, sealed, straddler, launch, .. } = story();
    let by = assistant_routine(&mut w, None, "My plan");
    for (target, kept) in [("sealed thread", &sealed), ("straddler", &straddler), ("Maya's conversation", &lines.maya), ("Noor's conversation", &lines.noor)] {
        parent_is_ghost(&mut w, &by, kept, None, &format!("owner's routine -> {target}"));
    }
    starts_under(&mut w, &by, false, &lines.owner, None, "owner's routine -> his conversation");
    starts_under(&mut w, &by, false, &launch, Some(&walls.launch), "owner's routine -> open work");
}

/// Scenario 6: A contact's routine starts only its own top-level conversation: any
/// parent (open work, the owner's, a sealed thread, another contact's, her
/// own conversation, a ghost) is refused alike in her own name, before the
/// parent is read; nothing is made. With no parent, it starts one.
#[test]
fn a_contacts_routine_starts_no_thread_under_another() {
    let Story { mut w, walls, lines, sealed, launch, home, .. } = story();
    let mayas_contact = row(&w, &lines.maya).assistant.expect("tagged").contact_id;
    let by = assistant_routine(&mut w, Some(mayas_contact), "Maya's plan");
    for parent_as in BOTH {
        let gone = w.refused(by.clone(), under(&ghost(), parent_as, None));
        not_allowed_for(&gone, MAYAS_OWN, &format!("Maya's routine -> ghost ({parent_as:?})"));
        for (target, parent, project) in [
            ("open work", &launch, Some(&walls.launch)),
            ("open work, outside projects", &launch, None),
            ("Home thread", &home, None),
            ("owner's assistant", &lines.owner, None),
            ("sealed thread", &sealed, None),
            ("Noor's conversation", &lines.noor, None),
            ("her own conversation", &lines.maya, None),
        ] {
            let what = format!("Maya's routine -> {target} ({parent_as:?})");
            let before = thread_count(&w);
            let refused = w.refused(by.clone(), under(parent, parent_as, project));
            not_allowed_for(&refused, MAYAS_OWN, &what);
            alike(&refused, parent.as_str(), &gone, GHOST_THREAD, &what);
            assert!(!format!("{refused} {refused:?}").contains("Noor"), "{what}: names Noor: {refused:?}");
            assert_eq!(thread_count(&w), before, "{what}: a thread was made");
        }
    }
    let before = thread_count(&w);
    let opened: ThreadId = made(&w.ok(by, Command::ThreadCreate(new_thread(None, "Maya's plan"))));
    assert_eq!(thread_count(&w), before + 1);
    let opened = row(&w, &opened);
    assert_eq!(opened.parent, None, "her own top-level conversation");
}
