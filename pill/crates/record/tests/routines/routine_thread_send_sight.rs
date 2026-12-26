//! A project's routine writes to a thread (`thread.send`) only in a thread
//! its run sees, in its own project (`routine::may_act`, `#12815 L2`):
//!
//! - A thread the routine may not see (a sealed compartment's thread, a
//!   helper of one, a straddler, the owner's assistant or a helper of his
//!   outside projects, a contact's conversation) reads, word for word,
//!   as an id that names no thread, in a run and in a test run alike (never
//!   a test run's skip, never elsewhere): nothing is queued. The wall holds
//!   both ways: a sealed project's routine is told open work, Home's,
//!   another compartment's and the assistant's are not there.
//! - Two of those are in the routine's own project, and were written to
//!   before (tightenings, not new words alone): a straddler of a sealed
//!   thread made there, and a conversation the assistant holds (the
//!   owner's, Maya's) the member moved there (`thread.move`), which
//!   `assistant::Owners` reads as held still. A routine is refused such a
//!   moved conversation when it is saved too (`routine::check_target`, a
//!   legacy `Turn.thread`, a script's `on_error.thread`): the member is
//!   told why, and the project's Hive proposing it is told it is not there,
//!   word for word as a ghost.
//! - A thread it sees in another project (another open project's, Home's, a
//!   sibling project's behind the same wall) is elsewhere: a project's
//!   routine acts inside its own project.
//! - Its own project's thread it writes to in a run, and a test run skips:
//!   a helper of the owner's assistant made in its project is that project's
//!   work, as `assistant::Owners` reads it, and is written to too.
//! - A workspace routine is not this check's: the owner's assistant routine
//!   still writes to sealed and open threads (`sealed_thread_send_visibility`).
//!
//! `itm_01M9TW9P6BCJPMVQ9QC9WD4FZK`.
//!
//! Run with `cargo test -p pill-record --test routines routine_thread_send_sight::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST: &str = "thr_01JD0000000000000000000000";
const OWNER_PHONE: &str = "+15550100";
const SENDBLUE: &str = "dev.pill.sendblue";
const ELSEWHERE: &str = "a routine acts inside its own project";
const HELD: &str = "the thread is a conversation the assistant holds: a project's routine never turns there";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn ghost() -> ThreadId {
    GHOST.parse().expect("a well-formed thread id")
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

fn queued(w: &World, thread: &ThreadId) -> usize {
    row(w, thread).queued.len()
}

fn says(thread: &ThreadId) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Peek inside".into(), mentions: Vec::new(), execution_target: None, draft: None })
}

/// A refusal of a thread kept from the routine reads as one of a thread
/// that is not there, word for word once each names the id it was given.
fn read_alike(kept: &Rejected, kept_id: &ThreadId, missing: &Rejected, what: &str) {
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (kept, missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as nothing");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Thread, kept_id.as_str()), "{what}: {kept:?}");
    assert_eq!((missing_row.kind, missing_row.id.as_str()), (RowKind::Thread, GHOST), "{what}: {missing:?}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id.as_str(), "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST, "<id>"),
        "{what}: what the routine may not see and what is not there read apart"
    );
}

/// `by` writing to `kept` is told, word for word, what it is told writing
/// to a ghost; nothing is queued in it.
fn is_ghost(w: &mut World, by: &Actor, kept: &ThreadId, what: &str) {
    let before = queued(w, kept);
    let refused = w.refused(by.clone(), says(kept));
    let gone = w.refused(by.clone(), says(&ghost()));
    read_alike(&refused, kept, &gone, what);
    for name in ["Maya", "Client"] {
        assert!(!format!("{refused} {refused:?}").contains(name), "{what}: the refusal names {name}: {refused:?}");
    }
    assert_eq!(queued(w, kept), before, "{what}: a message was queued");
}

/// `by` writing to `seen` is refused as elsewhere; nothing is queued.
fn is_elsewhere(w: &mut World, by: &Actor, seen: &ThreadId, what: &str) {
    let before = queued(w, seen);
    let refused = w.refused(by.clone(), says(seen));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason == ELSEWHERE), "{what}: {refused:?}");
    assert_eq!(queued(w, seen), before, "{what}: a message was queued");
}

/// `by` writes to `target`: queued in a run; skipped in a test run, with
/// nothing queued.
fn writes(w: &mut World, by: &Actor, test: bool, target: &ThreadId, what: &str) {
    let before = queued(w, target);
    let applied = w.ok(by.clone(), says(target));
    if test {
        assert!(matches!(applied.output, Output::Skipped { .. }), "{what}: {:?}", applied.output);
        assert_eq!(queued(w, target), before, "{what}: a test run queued a message");
    } else {
        assert!(matches!(applied.output, Output::Done), "{what}: {:?}", applied.output);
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

/// The owner's conversation with the assistant and a contact's (Maya's), on
/// an iMessage line.
struct Lines {
    owner: ThreadId,
    maya: ThreadId,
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
    let from = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from.clone(), "hi it's Maya", 10)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == from.address).unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let mayas = |w: &World| {
        w.store
            .all::<Thread>()
            .unwrap()
            .into_iter()
            .find(|t| t.contact_conversation() && t.assistant.as_ref().is_some_and(|tag| tag.contact_name == "Maya"))
    };
    if mayas(w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "are you there?", 11)));
    }
    let maya = mayas(w).expect("Maya's conversation").id;
    Lines { owner, maya }
}

/// A thread the member starts with a parent: a helper of it.
fn helper_of(w: &mut World, parent: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A routine of `scope`, running now: in a test run when `test`.
fn routine(w: &mut World, scope: Scope, name: &str, test: bool) -> Actor {
    let create = RoutineCreate {
        id: None,
        scope,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::turn("Post the night's summary."),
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

/// A project's routine in a run and in a test run.
fn both_runs(w: &mut World, project: &ProjectId, name: &str) -> [(String, Actor, bool); 2] {
    [
        (format!("{name} routine's run"), routine(w, Scope::Project { project: project.clone() }, name, false), false),
        (format!("{name} routine's test run"), routine(w, Scope::Project { project: project.clone() }, &format!("{name}, in test"), true), true),
    ]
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
    /// Helpers of the owner's assistant: outside projects, and in the open
    /// project.
    owners_helper: ThreadId,
    owners_launch_helper: ThreadId,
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
    let owners_launch_helper = helper_of(&mut w, &lines.owner, Some(&walls.launch), "Launch party guests");
    assert_eq!(row(&w, &sealed_helper).project, None, "the premise: the sealed thread's helper is outside projects");
    assert_eq!(row(&w, &straddler).project.as_ref(), Some(&walls.launch), "the premise: the straddler is in the open project");
    assert_eq!(row(&w, &owners_launch_helper).project.as_ref(), Some(&walls.launch), "the premise: his helper is in the open project");
    Story { w, walls, lines, sealed, sealed_helper, straddler, sibling, other_sealed, launch, office, home, owners_helper, owners_launch_helper }
}

/// An open project's routine, in a run and in a test run, is told every
/// thread it may not see is not there, word for word as a ghost: never a
/// test run's skip, never elsewhere, its own project's included.
#[test]
fn an_open_projects_routine_reads_an_unseen_thread_as_a_ghost() {
    let Story { mut w, walls, lines, sealed, sealed_helper, straddler, owners_helper, .. } = story();
    for (who, by, _) in both_runs(&mut w, &walls.launch, "Launch") {
        for (target, kept) in [
            ("sealed thread", &sealed),
            ("sealed thread's helper outside projects", &sealed_helper),
            ("straddler in its own project", &straddler),
            ("owner's assistant", &lines.owner),
            ("owner's assistant's helper", &owners_helper),
            ("Maya's conversation", &lines.maya),
        ] {
            is_ghost(&mut w, &by, kept, &format!("{who} -> {target}"));
        }
    }
}

/// The wall holds both ways: a sealed project's routine is told open work,
/// Home's, another compartment's and the assistant's are not there, word
/// for word as a ghost; a sibling project's behind its own wall is
/// elsewhere; its own project's it writes to.
#[test]
fn a_sealed_projects_routine_writes_only_inside_its_own_project() {
    let Story { mut w, walls, lines, sealed, sibling, other_sealed, launch, home, .. } = story();
    let routines = both_runs(&mut w, &walls.client_a, "Client A");
    for (who, by, _) in &routines {
        for (target, kept) in [
            ("open project's thread", &launch),
            ("Home thread", &home),
            ("another compartment's thread", &other_sealed),
            ("owner's assistant", &lines.owner),
            ("Maya's conversation", &lines.maya),
        ] {
            is_ghost(&mut w, by, kept, &format!("{who} -> {target}"));
        }
        is_elsewhere(&mut w, by, &sibling, &format!("{who} -> sibling project's thread"));
    }
    for (who, by, test) in &routines {
        writes(&mut w, by, *test, &sealed, &format!("{who} -> its own project's thread"));
    }
}

/// An open project's routine, to a thread it sees in another open project or
/// outside projects, is elsewhere, in a run and a test run; to its own
/// project's threads, a helper of the owner's assistant made there
/// included, it writes.
#[test]
fn an_open_projects_routine_writes_only_inside_its_own_project() {
    let Story { mut w, walls, launch, office, home, owners_launch_helper, .. } = story();
    let routines = both_runs(&mut w, &walls.launch, "Launch");
    for (who, by, _) in &routines {
        is_elsewhere(&mut w, by, &office, &format!("{who} -> another project's thread"));
        is_elsewhere(&mut w, by, &home, &format!("{who} -> a Home thread"));
    }
    for (who, by, test) in &routines {
        writes(&mut w, by, *test, &launch, &format!("{who} -> its own project's thread"));
        writes(&mut w, by, *test, &owners_launch_helper, &format!("{who} -> owner's assistant's helper in its project"));
    }
}

/// A workspace routine is not held by the project check: it still writes to
/// open work and Home threads, in a run and a test run.
#[test]
fn a_workspace_routine_still_writes_to_open_work() {
    let Story { mut w, launch, office, home, .. } = story();
    for (who, test) in [("workspace routine's run", false), ("workspace routine's test run", true)] {
        let by = routine(&mut w, Scope::Workspace, who, test);
        for (target, thread) in [("Launch thread", &launch), ("office thread", &office), ("Home thread", &home)] {
            writes(&mut w, &by, test, thread, &format!("{who} -> {target}"));
        }
    }
}

/// The member moves the owner's conversation and Maya's into the open
/// project: `assistant::Owners` reads both as held still.
fn moved_into_launch(w: &mut World, walls: &Walls, lines: &Lines) {
    for thread in [&lines.owner, &lines.maya] {
        w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(walls.launch.clone()) }));
        assert_eq!(row(w, thread).project.as_ref(), Some(&walls.launch), "the premise: {thread} is in the open project");
        assert!(row(w, thread).assistant.is_some(), "the premise: {thread} is still the assistant's");
    }
}

/// A conversation the assistant holds, moved by the member into the
/// routine's own project, is still not there for its routine, in a run and a
/// test run: word for word a ghost, nothing queued.
#[test]
fn a_held_conversation_moved_into_its_project_reads_as_a_ghost() {
    let Story { mut w, walls, lines, launch, .. } = story();
    moved_into_launch(&mut w, &walls, &lines);
    let routines = both_runs(&mut w, &walls.launch, "Launch");
    for (who, by, _) in &routines {
        is_ghost(&mut w, by, &lines.owner, &format!("{who} -> owner's conversation moved into its project"));
        is_ghost(&mut w, by, &lines.maya, &format!("{who} -> Maya's conversation moved into its project"));
    }
    for (who, by, test) in &routines {
        writes(&mut w, by, *test, &launch, &format!("{who} -> its own project's thread"));
    }
}

/// The open project's Hive, taken before the owner's conversation and
/// Maya's are moved there ([`moved_into_launch`]). A thread with no role
/// that comes into a project is a discussion with its Hive, so the owner's
/// conversation, the older, would otherwise be the first one found.
fn launch_hive(w: &mut World, walls: &Walls, lines: &Lines) -> ThreadId {
    let hive = w.hive(&walls.launch);
    assert!(![&lines.owner, &lines.maya].contains(&&hive), "the premise: the Hive is neither conversation");
    moved_into_launch(w, walls, lines);
    hive
}

/// Every way a project's routine names a thread it turns in: `to`, the
/// legacy `Turn.thread`, a failed script's `on_error.thread`.
fn naming(thread: &ThreadId) -> [(&'static str, RoutineDoes); 3] {
    [
        (
            "to",
            RoutineDoes::Turn {
                text: "Post the night's summary.".into(),
                thread: None,
                role: None,
                to: RoutineTarget::Thread { thread: thread.clone() },
                model: None,
                harness: None,
                effort: None,
                speed: None,
            },
        ),
        (
            "Turn.thread",
            RoutineDoes::Turn {
                text: "Post the night's summary.".into(),
                thread: Some(thread.clone()),
                role: None,
                to: RoutineTarget::NewThread,
                model: None,
                harness: None,
                effort: None,
                speed: None,
            },
        ),
        (
            "on_error.thread",
            RoutineDoes::Script {
                script: RoutineScript::Argv { program: "sweep".into(), args: Vec::new(), cwd: None },
                runs_on: RoutineRunsOn::ProjectDefault,
                timeout_ms: None,
                env_keys: Vec::new(),
                env_secrets: Default::default(),
                on_error: Some(ScriptErrorWake { prompt: "Look.".into(), thread: Some(thread.clone()), role: None }),
            },
        ),
    ]
}

fn launch_routine(walls: &Walls, name: &str, does: RoutineDoes) -> RoutineCreate {
    RoutineCreate {
        id: None,
        scope: Scope::Project { project: walls.launch.clone() },
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does,
        settings: RoutineSettings::default(),
        gate: None,
    }
}

fn is_held(refused: &Rejected, what: &str) {
    assert!(matches!(refused, Rejected::Invalid { reason } if reason == HELD), "{what}: {refused:?}");
}

/// The member is told, when a project's routine is saved (`routine.create`,
/// `routine.update`), that a conversation the assistant holds, moved into
/// the project by the member, is no thread it turns in, whichever way it is
/// named; its own project's thread (its Hive, for `to`) it may.
#[test]
fn the_member_saving_a_routine_into_a_moved_held_conversation_is_told_why() {
    let Story { mut w, walls, lines, launch, .. } = story();
    let hive = launch_hive(&mut w, &walls, &lines);
    // Each way, saved first naming its own project's thread: what it does is
    // then changed (`routine.update`) to name a held one, of the same kind.
    let mut fine = Vec::new();
    for (way, does) in naming(&hive) {
        let does = match (way, does) {
            ("Turn.thread", RoutineDoes::Turn { text, role, to, model, harness, effort, .. }) => {
                RoutineDoes::Turn { text, thread: Some(launch.clone()), role, to, model, harness, effort, speed: None }
            }
            (_, does) => does,
        };
        let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(launch_routine(&walls, &format!("Fine, by {way}"), does.clone()))));
        fine.push((id, does));
    }
    for (whose, held) in [("owner's", &lines.owner), ("Maya's", &lines.maya)] {
        for ((way, does), (kept, was)) in naming(held).into_iter().zip(&fine) {
            let what = format!("{whose} conversation, by {way}");
            let refused = w.refused(w.member(), Command::RoutineCreate(launch_routine(&walls, &what, does.clone())));
            is_held(&refused, &format!("routine.create: {what}"));
            let update = RoutineUpdate { routine: kept.clone(), name: None, note: None, reads: None, when: None, does: Some(does), settings: None, gate: None };
            let refused = w.refused(w.member(), Command::RoutineUpdate(update));
            is_held(&refused, &format!("routine.update: {what}"));
            let row = w.store.find::<Routine>(kept.as_str()).unwrap().unwrap();
            assert_eq!(&row.does, was, "routine.update: {what}: the routine changed");
        }
    }
}

/// The project's Hive proposing a routine that names a held conversation
/// moved into its project is told it is not there, word for word as a ghost,
/// whichever way it names it: no proposal is asked.
#[test]
fn the_hive_proposing_into_a_moved_held_conversation_is_told_it_is_not_there() {
    let Story { mut w, walls, lines, .. } = story();
    let hive = World::agent(&launch_hive(&mut w, &walls, &lines));
    let asks = w.store.all::<Ask>().unwrap().len();
    for (whose, held) in [("owner's", &lines.owner), ("Maya's", &lines.maya)] {
        for ((way, does), (_, ghostly)) in naming(held).into_iter().zip(naming(&ghost())) {
            let what = format!("routine.propose: {whose} conversation, by {way}");
            let refused = w.refused(hive.clone(), Command::RoutinePropose(launch_routine(&walls, &what, does)));
            let gone = w.refused(hive.clone(), Command::RoutinePropose(launch_routine(&walls, &what, ghostly)));
            read_alike(&refused, held, &gone, &what);
            for name in ["Maya", "Client"] {
                assert!(!format!("{refused} {refused:?}").contains(name), "{what}: the refusal names {name}: {refused:?}");
            }
        }
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "a proposal was asked");
}
