//! An archived project has no Hive to run a turn, so nothing that would tell
//! it is told: no check-in is opened, nothing is queued, steered or marked
//! for it, and its threads are as they were. The guard is where every teller
//! of a Hive comes through (`hub::tell_hive_lines_in`), not at each caller.
//! An ask that would have gone to that Hive is the member's instead, but one
//! to turn a routine of the archived project on again, which nobody is asked.
//!
//! Run with `cargo test -p pill-record --test hive archived_project_told::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn project(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn archive(w: &mut World, id: &ProjectId) {
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: id.clone() }));
    assert_eq!(project(w, id).state, ProjectState::Archived);
}

/// Each thread of `id`, with its state and how much waits for it.
fn threads(w: &World, id: &ProjectId) -> Vec<(ThreadId, ThreadState, usize)> {
    let mut rows: Vec<_> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(id)).map(|t| (t.id, t.state, t.queued.len())).collect();
    rows.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    rows
}

fn stuck(item: &ItemId) -> Command {
    Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The printer is shut".into(), epoch: None })
}

/// An item said to be stuck tells a live project's Hive, and an archived
/// one's nothing: the item is stuck all the same.
#[test]
fn an_item_stuck_in_an_archived_project_opens_no_check_in() {
    for archived in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let outcome = w.outcome(&launch, "The kit ships");
        let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
        if archived {
            archive(&mut w, &launch);
        }
        let before = (project(&w, &launch).check_in, threads(&w, &launch));

        let applied = w.ok(w.member(), stuck(&item));
        assert!(w.item(&item).stuck.is_some(), "archived {archived}");
        let told = events_of(&applied.events, EventKind::HiveTold).len();
        if archived {
            assert_eq!(told, 0, "no Hive told: {:?}", applied.events);
            assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "nothing opened: {:?}", applied.events);
            assert_eq!((project(&w, &launch).check_in, threads(&w, &launch)), before, "its threads as they were");
        } else {
            assert_eq!(told, 1, "the premise: a live project's Hive is told: {:?}", applied.events);
        }
    }
}

/// A live project's thread asking about an archived project's item: no
/// check-in is opened there for the question, and the member is asked.
#[test]
fn an_ask_about_an_archived_projects_item_is_the_members() {
    for archived in [false, true] {
        let mut w = World::new();
        let marketing = w.project("Marketing");
        let engineering = w.project("Engineering");
        let outcome = w.outcome(&marketing, "The launch");
        let (post, _) = w.file(w.member(), item_under(&outcome, "Launch post approved"));
        let page = w.thread(Some(&engineering), "Build the launch page");
        if archived {
            archive(&mut w, &marketing);
        }
        let before = threads(&w, &marketing);

        let ask = serde_json::from_value(serde_json::json!({
            "thread": page,
            "item": post,
            "title": "May the launch post name the partner?",
            "context": "The launch page names the partner, and the post should say the same.",
            "parts": [{ "kind": "text", "question": "What should the post say?" }],
        }))
        .expect("an ask");
        let applied = w.ok(World::agent(&page), Command::AskRaise(ask));
        let id: AskId = made(&applied);
        let asked = w.ask(&id);
        assert_eq!(asked.state, AskState::Open);
        let needed = w.store.needs(&w.owner).unwrap().iter().any(|need| need.ask.id == id);
        if archived {
            assert_eq!(asked.for_hive, None, "no Hive to answer it");
            assert!(events_of(&applied.events, EventKind::HiveTold).iter().all(|e| e.detail["thread"].as_str().is_none_or(|t| !before.iter().any(|(id, ..)| id.as_str() == t))));
            assert_eq!(threads(&w, &marketing), before, "nothing opened or queued there: {:?}", applied.events);
            assert!(needed, "the member is asked");
        } else {
            assert!(asked.for_hive.is_some() && !needed, "the premise: a live project's Hive is asked: {asked:?}");
        }
    }
}

/// Archiving turns a project's routines off, and a member may still turn one
/// on again there. Its watcher crashing turns it off as anywhere, and that is
/// all: no Hive is told, and nobody is asked, or told in a notice, to turn it
/// on again. A live project's is asked about from its Hive's check-in.
#[test]
fn a_watcher_crashing_in_an_archived_project_asks_nobody() {
    for archived in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) })));
        let when = RoutineWhen::Watch(RoutineWatch {
            script: RoutineScript::Inline { interpreter: "bash".into(), content: "tail -F /var/log/app.log".into() },
            runs_on: RoutineRunsOn::Node { node: studio.clone() },
            debounce_ms: Some(2_000),
            coalesce: true,
            env_keys: vec![],
            env_secrets: Default::default(),
        });
        let create = RoutineCreate {
            id: None,
            scope: Scope::Project { project: launch.clone() },
            name: "Log watch".into(),
            note: String::new(),
            reads: None,
            when,
            does: RoutineDoes::turn("Look."),
            settings: RoutineSettings::default(),
            gate: None,
        };
        let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
        let state = |w: &World| w.store.find::<Routine>(id.as_str()).unwrap().unwrap().state;
        if archived {
            archive(&mut w, &launch);
            assert_eq!(state(&w), RoutineState::Off, "the premise: archiving turns it off");
            w.ok(w.member(), Command::RoutineTurnOn(OnRoutine { routine: id.clone() }));
        }
        assert_eq!(state(&w), RoutineState::On, "archived {archived}");
        let counts = |w: &World| (w.store.all::<Ask>().unwrap().len(), w.store.all::<Notice>().unwrap().len());
        let (before, (asks, notices)) = ((project(&w, &launch).check_in, threads(&w, &launch)), counts(&w));

        let report = RoutineWatchReport::Failed { node: studio, error: "exit 1".into(), parked: true };
        let applied = w.hub(Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine: id.clone(), report })).expect("the watcher's state is taken");
        assert_eq!(state(&w), RoutineState::Off, "archived {archived}: a crash turns it off");
        assert_eq!(events_of(&applied.events, EventKind::RoutineTurnedOff).len(), 1, "archived {archived}: {:?}", applied.events);
        let told = events_of(&applied.events, EventKind::HiveTold).len();
        if archived {
            assert_eq!(told, 0, "no Hive told: {:?}", applied.events);
            assert_eq!(counts(&w), (asks, notices), "nobody asked, and no notice: {:?}", applied.events);
            assert_eq!((project(&w, &launch).check_in, threads(&w, &launch)), before, "its threads as they were");
        } else {
            assert_eq!(told, 1, "the premise: a live project's Hive is told: {:?}", applied.events);
            assert_eq!(counts(&w), (asks + 1, notices), "the premise: turning it on again is asked: {:?}", applied.events);
        }
    }
}
