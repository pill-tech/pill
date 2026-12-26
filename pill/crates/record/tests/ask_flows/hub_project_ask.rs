//! An ask the hub raises on no thread and no item in a project it names
//! (`AskRaise::project`): a project View's gated write
//! (`view_contract.prepare`, F3 Extra Round 2, `waves/active #43925`).
//!
//! It used to be raised with no project at all, so it was Personal &
//! Home's: missing from the project's own Inbox, and, from a sealed
//! compartment's View, its row's `before → after` shown outside the wall.
//! Now it is kept in the project named (`derive::ask_place`): in that
//! project's Inbox (`derive::needs`), seen only by that project's own
//! threads, never told to the owner's assistant, and kept there after
//! every command (`hub::keep_asks`).
//!
//! Only the hub names one, and only on an ask with no thread and no item,
//! in a project that is there; anyone else naming one is refused.
//!
//! Run with `cargo test -p pill-record --test ask_flows hub_project_ask::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore as _;

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const GHOST_PROJECT: &str = "prj_01JD0000000000000000000000";

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let vault = w.project(name);
    let owner = w.member();
    let wall: CompartmentId = made(&w.ok(owner.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} wall"), sealed: true })));
    w.ok(owner, Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(wall) }));
    vault
}

/// The ask a project View's gated write raises, as `view_contracts` builds it.
fn confirm(w: &World, project: Option<&ProjectId>) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        id: None,
        item: None,
        thread: None,
        to: Some(w.owner.clone()),
        title: "Confirm a write change from Books".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: Some("confirm".into()),
            spec: PartSpec::Approve { action: "set_state row I_1 (work.items@1)".into(), does: "state: open \u{2192} done".into(), place: "View \u{b7} Books".into(), undo: "Change it back from the View".into() },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
        together: false,
        brief: Brief { context: "A View asks to make a write change. It runs once, only if you answer yes here, and this answer is never used for another change.".into(), ..Brief::default() },
        blocks: Vec::new(),
        kept_media: Vec::new(),
        project: project.cloned(),
    }
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("not raised: {other:?}"),
    }
}

fn need_project(w: &World, ask: &AskId) -> Option<ProjectId> {
    w.store.needs(&w.owner).unwrap().into_iter().find(|n| &n.ask.id == ask).expect("in the member's Inbox").project
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed".into() })
}

/// `by` is refused the ask word for word as one that is not there.
fn hidden_from(w: &mut World, by: &ThreadId, ask: &AskId, who: &str) {
    let ghost: AskId = GHOST_ASK.parse().unwrap();
    let kept = w.refused(World::agent(by), withdraw(ask));
    let missing = w.refused(World::agent(by), withdraw(&ghost));
    let (Rejected::NotFound { .. }, Rejected::NotFound { .. }) = (&kept, &missing) else {
        panic!("{who}: refused as {kept:?} and {missing:?}, not both as no ask");
    };
    assert_eq!(
        serde_json::to_string(&kept).unwrap().replace(ask.as_str(), "<id>"),
        serde_json::to_string(&missing).unwrap().replace(GHOST_ASK, "<id>"),
        "{who}: a hidden ask and one not there read apart"
    );
}

/// `by` sees the ask: never refused as one not there (taken back, or
/// refused only as not its own to withdraw).
fn seen_by(w: &mut World, by: &ThreadId, ask: &AskId, who: &str) {
    let got = w.send(World::agent(by), withdraw(ask));
    assert!(!matches!(got, Err(Rejected::NotFound { .. })), "{who}: should see the ask, refused as {got:?}");
}

fn queued(w: &World) -> Vec<(ThreadId, usize)> {
    w.store.all::<Thread>().unwrap().into_iter().map(|t| (t.id, t.queued.len())).collect()
}

#[test]
fn the_hub_raises_a_views_ask_in_its_project_and_it_stays_there() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let ship = w.outcome(&launch, "Ship");
    let ask = raised(&w.hub(Command::AskRaise(confirm(&w, Some(&launch)))).unwrap());
    assert_eq!(ask.project.as_ref(), Some(&launch), "the project named");
    assert!(matches!(ask.raised.by, Actor::Hub), "{:?}", ask.raised.by);
    assert_eq!((ask.thread.as_ref(), ask.item.as_ref(), ask.for_hive.as_ref(), ask.to.as_ref()), (None, None, None, Some(&w.owner)));
    assert_eq!(need_project(&w, &ask.id).as_ref(), Some(&launch), "in the project's Inbox");
    // Every open ask is placed again after a write (`hub::keep_asks`): kept.
    w.file(w.member(), item_under(&ship, "Anything"));
    assert_eq!(w.ask(&ask.id).project.as_ref(), Some(&launch));
    assert_eq!(need_project(&w, &ask.id).as_ref(), Some(&launch));

    // None named: Personal & Home's, as before.
    let home = raised(&w.hub(Command::AskRaise(AskRaise { title: "Confirm a write change from Everything".into(), ..confirm(&w, None) })).unwrap());
    assert_eq!(home.project, None);
    assert_eq!(need_project(&w, &home.id), None);
}

#[test]
fn a_sealed_projects_view_ask_never_leaves_its_wall_nor_reaches_the_assistant() {
    let mut w = World::new();
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    let ship = w.outcome(&open, "Ship");
    let inside = w.thread(Some(&vault), "Review the books");
    let open_worker = w.thread(Some(&open), "Print the posters");
    let outside_projects = w.thread(None, "Plan the week");

    let before = queued(&w);
    let applied = w.hub(Command::AskRaise(confirm(&w, Some(&vault)))).unwrap();
    let ask = raised(&applied);
    assert_eq!(queued(&w), before, "no thread is told of it: not the owner's assistant, nor any outside the wall");
    assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "no thread is opened for it");
    assert_eq!(ask.project.as_ref(), Some(&vault), "never an ask of no project from behind a sealed wall");
    assert_eq!(need_project(&w, &ask.id).as_ref(), Some(&vault));

    hidden_from(&mut w, &open_worker, &ask.id, "an open project's thread");
    hidden_from(&mut w, &outside_projects, &ask.id, "a thread outside projects");
    // Placed again after a write elsewhere: still behind the wall.
    w.file(w.member(), item_under(&ship, "Anything"));
    assert_eq!(w.ask(&ask.id).project.as_ref(), Some(&vault), "kept behind the wall");
    hidden_from(&mut w, &outside_projects, &ask.id, "a thread outside projects, after");
    seen_by(&mut w, &inside, &ask.id, "the sealed project's own thread");
}

#[test]
fn only_the_hub_names_an_asks_project_on_no_thread_no_item_and_one_that_is_there() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Client books");
    let ship = w.outcome(&launch, "Ship");
    let (item, _) = w.file(w.member(), item_under(&ship, "Retry deploys"));
    let worker = w.thread(Some(&launch), "Builds the board");
    let page = match &w
        .ok(
            w.member(),
            Command::SidebarPageUpsert(SidebarPageUpsert {
                project: Some(launch.clone()),
                slug: Some("triage".into()),
                title: Some("Triage".into()),
                icon: Some("kanban".into()),
                bundle_sha256: format!("sha256:{:064x}", 1),
                ..Default::default()
            }),
        )
        .output
    {
        Output::SidebarPage { id, .. } => id.clone(),
        other => panic!("not a page: {other:?}"),
    };
    let asks_before = w.store.all::<Ask>().unwrap().len();

    // Anyone but the hub naming one: a thread, the member, a View. Refused
    // as not theirs to name; a sealed project a caller outside its wall
    // names reads as not there at all, before that.
    let callers = [("a thread", World::agent(&worker), false), ("the member", w.member(), true), ("a view", Actor::Page { page, member: w.owner.clone() }, false)];
    for (who, actor, sees_vault) in callers {
        for project in [&launch, &vault] {
            let got = w.refused(actor.clone(), Command::AskRaise(confirm(&w, Some(project))));
            let walled = !sees_vault && project == &vault && matches!(&got, Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == vault.as_str());
            assert!(matches!(got, Rejected::NotAllowed { .. }) || walled, "{who} naming {project}: {got:?}");
        }
    }
    // The hub naming one beside a thread or an item: placed by them.
    let on_thread = w.hub(Command::AskRaise(AskRaise { thread: Some(worker.clone()), ..confirm(&w, Some(&launch)) })).unwrap_err();
    assert!(matches!(on_thread, Rejected::Invalid { .. }), "{on_thread:?}");
    let on_item = w.hub(Command::AskRaise(AskRaise { item: Some(item.clone()), ..confirm(&w, Some(&launch)) })).unwrap_err();
    assert!(matches!(on_item, Rejected::Invalid { .. }), "{on_item:?}");
    // A project that is not there.
    let ghost: ProjectId = GHOST_PROJECT.parse().unwrap();
    let missing = w.hub(Command::AskRaise(confirm(&w, Some(&ghost)))).unwrap_err();
    assert!(matches!(&missing, Rejected::NotFound { row } if row.kind == RowKind::Project), "{missing:?}");
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks_before, "nothing raised by any refusal");
}

fn yes(ask: &Ask) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.id.clone(),
        part: ask.parts[0].id.clone(),
        value: AnswerValue::Yes,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    })
}

/// A project paused or stopped holds its own work, never the member's own
/// confirmation of a change its View asked to make
/// (`cascade::members_view_write`, F3 post-merge P2-1, `waves/reviews
/// #44305`). Held, it would read "On hold until its project resumes" and
/// stay unanswerable until the write's expiry withdrew it. Neither one
/// open when the project pauses or stops, nor one raised while it is
/// paused, is held, and the preflight never names it as held. A Hive ask
/// in the same project is held all the same.
#[test]
fn a_paused_or_stopped_project_never_holds_the_members_view_write_confirmation() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let writer = w.hive(&launch);
    let hives = raised(&w.ok(World::agent(&writer), Command::AskRaise(AskRaise { to: None, title: "Publish the notes".into(), ..confirm(&w, None) })));
    let open = raised(&w.hub(Command::AskRaise(confirm(&w, Some(&launch)))).unwrap());

    let before = w
        .store
        .what_stops(&pill_proto::reads::LifecyclePreflight { action: pill_proto::reads::LifecycleAction::Pause, target: pill_proto::reads::LifecycleTarget::Project { project: launch.clone() } }, &|_| true, &|_| true)
        .unwrap();
    let named: Vec<&str> = before.asks.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(named, [hives.id.as_str()], "only the Hive ask is named as held");

    for (stop, word) in [(false, "paused"), (true, "stopped")] {
        let halt = ProjectPause { project: launch.clone(), reason: "Waiting on the launch date".into(), keep: Keep::default() };
        w.ok(w.member(), if stop { Command::ProjectStop(halt) } else { Command::ProjectPause(halt) });
        assert!(w.ask(&hives.id).held.is_some(), "{word}: the project's own ask is held");
        assert!(w.ask(&open.id).held.is_none(), "{word}: the member's View write is never held");
        assert_eq!(need_project(&w, &open.id).as_ref(), Some(&launch), "{word}: still in the project's Inbox");
        let late = raised(&w.hub(Command::AskRaise(AskRaise { title: format!("Confirm a write change from Books ({word})"), ..confirm(&w, Some(&launch)) })).unwrap());
        assert!(late.held.is_none(), "{word}: one raised now is not held either");
        w.ok(w.member(), yes(&late));
        assert_eq!(w.ask(&late.id).state, AskState::Answered, "{word}: the member answers it now");
        let again = OnProject { project: launch.clone() };
        w.ok(w.member(), if stop { Command::ProjectStart(again) } else { Command::ProjectResume(again) });
        assert!(w.ask(&hives.id).held.is_none(), "{word}: going again, asked again");
    }
    w.ok(w.member(), yes(&open));
    assert_eq!(w.ask(&open.id).state, AskState::Answered);
}
