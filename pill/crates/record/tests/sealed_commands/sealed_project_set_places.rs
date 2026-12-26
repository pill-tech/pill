//! The places `project.set_places` names, for threads and for jobs, hold to
//! the sealed wall both ways (`itm_01M9TH7M1XF14T41068VB7TCZ0`;
//! `waves/active #13471`, `#12479` F3).
//!
//! - A place a thread is not told of (`setting::reach_seen`: one kept for a
//!   sealed compartment it is outside, or, from sealed work or a
//!   straddler, one it does not cover) is refused word for word as a place
//!   that is not there, in its places for threads and for jobs alike,
//!   before its project is looked at, the member is asked, or the command
//!   says the place "does not reach" the project (and so its name).
//! - An ask proposing another project's places names those places: one
//!   later kept for a sealed compartment hides the ask from open work, as
//!   any other setting the ask would change does (`ask_sealed_for`). The
//!   member still has it.
//! - Open work naming an open place that only does not reach the project
//!   is still told so, or asks the member, as before; places that reach
//!   the project are still set, the hub for jobs only.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_project_set_places::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::{json, Value};

const GHOST_PLACE: &str = "plc_01JD0000000000000000000000";
const GHOST_ASK: &str = "ask_01JD0000000000000000000000";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn ghost() -> PlaceId {
    GHOST_PLACE.parse().unwrap()
}

/// `project.set_places`, for threads and for jobs as given.
fn set(project: &ProjectId, threads: Option<&[&PlaceId]>, jobs: Option<&[&PlaceId]>) -> Command {
    let switches = |list: &[&PlaceId]| list.iter().map(|place| PlaceSwitch { place: (*place).clone(), on: true }).collect();
    Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads: threads.map(switches), jobs: jobs.map(switches), job_box: None })
}

/// Whether the places are for threads or for jobs.
#[derive(Clone, Copy, Debug)]
enum For {
    Threads,
    Jobs,
}

const BOTH: [For; 2] = [For::Threads, For::Jobs];

fn set_for(project: &ProjectId, kind: For, places: &[&PlaceId]) -> Command {
    match kind {
        For::Threads => set(project, Some(places), None),
        For::Jobs => set(project, None, Some(places)),
    }
}

/// What a refusal could have changed: the record's revision, every ask,
/// and every project's places for threads and for jobs.
fn snapshot(w: &World) -> (Revision, String, String) {
    let places: Vec<_> = w.store.all::<Project>().unwrap().into_iter().map(|p| (p.id, p.settings.task_places, p.settings.job_places)).collect();
    (w.store.revision(), serde_json::to_string(&w.store.all::<Ask>().unwrap()).unwrap(), serde_json::to_string(&places).unwrap())
}

fn place_name(w: &World, place: &PlaceId) -> String {
    w.store.find::<Place>(place.as_str()).unwrap().expect("the place is there").name
}

/// `kept` and `gone` (the same command but for one place's id) are
/// refused alike by `by`: both as no place, naming the id each was given,
/// word for word the same once the ids are taken out, and never saying the
/// kept place's name; nothing is recorded and nothing asked either way.
fn refused_alike(w: &mut World, by: &ThreadId, kept: Command, gone: Command, kept_id: &PlaceId, what: &str) {
    let name = place_name(w, kept_id);
    let before = snapshot(w);
    let refused = w.refused(World::agent(by), kept);
    let missing = w.refused(World::agent(by), gone);
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (&refused, &missing) else {
        panic!("{what}: refused as {refused:?} and {missing:?}, not both as no place");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Place, kept_id.as_str()), "{what}: {refused:?}");
    assert_eq!((missing_row.kind, missing_row.id.as_str()), (RowKind::Place, GHOST_PLACE), "{what}: {missing:?}");
    let said = format!("{refused} | {refused:?} | {}", serde_json::to_string(&refused).unwrap());
    assert!(!said.contains(&name), "{what}: the place's name was said: {said}");
    assert_eq!(
        said.replace(kept_id.as_str(), "<id>"),
        format!("{missing} | {missing:?} | {}", serde_json::to_string(&missing).unwrap()).replace(GHOST_PLACE, "<id>"),
        "{what}: a place the thread may not see and one not there read apart"
    );
    assert_eq!(snapshot(w), before, "{what}: nothing was recorded or asked");
}

/// `kept` among `with` (in that order, for threads or jobs) reads as the
/// ghost in its place: alone, and after places the thread may use.
fn place_reads_as_ghost(w: &mut World, by: &ThreadId, project: &ProjectId, with: &[&PlaceId], kept: &PlaceId, what: &str) {
    let ghost = ghost();
    for kind in BOTH {
        let alone = format!("{what}, for {kind:?}, alone");
        refused_alike(w, by, set_for(project, kind, &[kept]), set_for(project, kind, &[&ghost]), kept, &alone);
        if !with.is_empty() {
            let mut kept_list = with.to_vec();
            kept_list.push(kept);
            let mut gone_list = with.to_vec();
            gone_list.push(&ghost);
            let mixed = format!("{what}, for {kind:?}, after places it may use");
            refused_alike(w, by, set_for(project, kind, &kept_list), set_for(project, kind, &gone_list), kept, &mixed);
        }
    }
    // Named in both lists at once, the kept one only for jobs.
    let both = format!("{what}, for threads and jobs");
    let first = with.first().copied();
    let threads: Vec<&PlaceId> = first.into_iter().collect();
    refused_alike(w, by, set(project, Some(&threads), Some(&[kept])), set(project, Some(&threads), Some(&[&ghost])), kept, &both);
}

fn only(projects: &[&ProjectId]) -> Value {
    json!({ "projects": { "kind": "only", "projects": projects }, "threads": { "kind": "none" } })
}

fn compartments(of: &[&CompartmentId]) -> Value {
    json!({ "projects": { "kind": "compartments", "compartments": of }, "threads": { "kind": "none" } })
}

fn seal(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    compartment
}

fn reach_place(w: &mut World, place: &PlaceId, reach: Value) {
    w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": reach, "force": true })));
}

fn place(w: &mut World, name: &str, reach: Value) -> PlaceId {
    let id = w.place(name, 4);
    reach_place(w, &id, reach);
    id
}

fn hub_place(w: &mut World) -> PlaceId {
    made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd {
            id: None,
            provider: String::new(),
            name: "The workspace server".into(),
            kind: PlaceKind::Hub,
            location: Where::Away,
            at_once: 4,
            when_full: WhenFull::Next,
            keeps_idle: None,
            updates: None,
            region: None,
            reach: None,
        }),
    ))
}

/// Two open projects and two sealed ones (each its own compartment), a
/// Hive in each, a thread outside projects, a straddler, and a place kept
/// for each project, for the first sealed compartment, everywhere open,
/// and the hub.
struct Walls {
    launch: ProjectId,
    office: ProjectId,
    vault: ProjectId,
    annex: ProjectId,
    launch_hive: ThreadId,
    vault_hive: ThreadId,
    annex_hive: ThreadId,
    /// An open thread outside every project.
    home: ThreadId,
    /// The open project's thread under a sealed parent.
    straddler: ThreadId,
    /// An open thread of `launch` besides its Hive.
    worker: ThreadId,
    client: CompartmentId,
    launch_box: PlaceId,
    office_box: PlaceId,
    vault_box: PlaceId,
    client_box: PlaceId,
    annex_box: PlaceId,
    /// Open, everywhere: every open project and every thread outside
    /// projects, never a sealed compartment.
    shared_box: PlaceId,
    hub: PlaceId,
}

fn walls(w: &mut World) -> Walls {
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let vault = w.project("Client books");
    let annex = w.project("Annex audit");
    let client = seal(w, &vault, "Client");
    seal(w, &annex, "Annex");
    let launch_hive = w.hive(&launch);
    let vault_hive = w.hive(&vault);
    let annex_hive = w.hive(&annex);
    let home = w.thread(None, "Plan the week");
    let worker = w.thread(Some(&launch), "Print the posters");
    let inside = w.thread(Some(&vault), "Close the books");
    let mut create = new_thread(Some(&launch), "Straddles");
    create.parent = Some(ThreadParent { thread: inside, parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let launch_box = place(w, "Launch box", only(&[&launch]));
    let office_box = place(w, "Office box", only(&[&office]));
    let vault_box = place(w, "Vault box", only(&[&vault]));
    let client_box = place(w, "Client box", compartments(&[&client]));
    let annex_box = place(w, "Annex box", only(&[&annex]));
    let shared_box = place(w, "Shared box", serde_json::to_value(Reach::everywhere()).unwrap());
    let hub = hub_place(w);
    Walls {
        launch,
        office,
        vault,
        annex,
        launch_hive,
        vault_hive,
        annex_hive,
        home,
        straddler,
        worker,
        client,
        launch_box,
        office_box,
        vault_box,
        client_box,
        annex_box,
        shared_box,
        hub,
    }
}

fn places_of(w: &World, project: &ProjectId) -> (Vec<PlaceId>, Vec<PlaceId>) {
    let row = w.store.find::<Project>(project.as_str()).unwrap().unwrap();
    let ids = |list: Vec<PlaceSwitch>| list.into_iter().map(|s| s.place).collect();
    (ids(row.settings.task_places), ids(row.settings.job_places))
}

fn raised(applied: &Applied, what: &str) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("{what}: not asked of the member: {other:?}"),
    }
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed.".into() })
}

// ------------------------------------------------- 1. open Hive, own project

/// An open Hive setting its own open project's places to a sealed
/// compartment's place (kept for the sealed project, or for its whole
/// compartment) is refused as no place, never told the place "does not
/// reach" the project by name.
#[test]
fn an_open_hive_is_told_nothing_of_a_sealed_place_on_its_own_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    for (what, kept) in [("kept for the sealed project", &walls.vault_box), ("kept for its compartment", &walls.client_box)] {
        place_reads_as_ghost(&mut w, &walls.launch_hive, &walls.launch, &[&walls.launch_box], kept, what);
    }
    // Any other open thread of the project too.
    place_reads_as_ghost(&mut w, &walls.worker, &walls.launch, &[&walls.launch_box], &walls.vault_box, "the project's worker");
    assert_eq!(places_of(&w, &walls.launch), (Vec::new(), Vec::new()), "nothing was set");
}

// ----------------------------------------------- 2. sealed Hive, own project

/// A sealed Hive setting its own sealed project's places to an open place
/// it does not cover (kept for an open project, or everywhere open) is
/// refused as no place, never told the open place's name.
#[test]
fn a_sealed_hive_is_told_nothing_of_an_open_place_on_its_own_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    for (what, kept) in [
        ("kept for an open project", &walls.launch_box),
        ("kept for another open project", &walls.office_box),
        ("kept everywhere open", &walls.shared_box),
    ] {
        place_reads_as_ghost(&mut w, &walls.vault_hive, &walls.vault, &[&walls.vault_box], kept, what);
    }
    assert_eq!(places_of(&w, &walls.vault), (Vec::new(), Vec::new()), "nothing was set");
}

/// The hub, kept everywhere open, is no place a sealed Hive is told of by
/// the record's rule for every place a thread names (`setting::reach_seen`:
/// sealed work is told only of what covers it, and nothing broader reaches
/// in), as for a thread's, a routine's or an item's place, and as
/// `record.rows(places)` reads it. `places_list` still shows the hub to
/// every thread, but `project.set_places` holds to `reach_seen`: named for
/// jobs (where open work may list it), it reads as a place not there, and
/// for threads too, rather than as the hub that takes none.
#[test]
fn the_hub_reads_as_no_place_to_a_sealed_hive() {
    let mut w = World::new();
    let walls = walls(&mut w);
    place_reads_as_ghost(&mut w, &walls.vault_hive, &walls.vault, &[&walls.vault_box], &walls.hub, "the hub");
}

// ------------------------------------------------ 3. one sealed compartment
//                                                     and another

/// A sealed Hive naming another sealed compartment's place, on its own
/// project, is refused as no place, both ways between the two.
#[test]
fn a_sealed_hive_is_told_nothing_of_another_compartments_place() {
    let mut w = World::new();
    let walls = walls(&mut w);
    place_reads_as_ghost(&mut w, &walls.vault_hive, &walls.vault, &[&walls.vault_box], &walls.annex_box, "Client's Hive, Annex's place");
    place_reads_as_ghost(&mut w, &walls.annex_hive, &walls.annex, &[&walls.annex_box], &walls.vault_box, "Annex's Hive, Client's place");
    place_reads_as_ghost(&mut w, &walls.annex_hive, &walls.annex, &[&walls.annex_box], &walls.client_box, "Annex's Hive, Client's compartment place");
}

// ------------------------------------------------------------ 4. straddler

/// A straddler (an open project's thread under a sealed parent) naming an
/// open place it does not cover is refused as no place, ahead of the
/// project it straddles.
#[test]
fn a_straddler_is_told_nothing_of_an_open_place() {
    let mut w = World::new();
    let walls = walls(&mut w);
    for (what, kept) in [("kept for its own project", &walls.launch_box), ("kept for another open project", &walls.office_box), ("kept everywhere open", &walls.shared_box)] {
        place_reads_as_ghost(&mut w, &walls.straddler, &walls.launch, &[], kept, what);
    }
}

/// A place that covers a straddler (naming both its own open project and
/// the sealed one above it) is told of: the project it straddles is then
/// what is not there, word for word as a project that is not, with the
/// place's name never said.
#[test]
fn a_straddler_naming_a_place_it_covers_is_refused_its_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let both = place(&mut w, "Both sides box", only(&[&walls.launch, &walls.vault]));
    let name = place_name(&w, &both);
    let ghost_project: ProjectId = "prj_01JD0000000000000000000000".parse().unwrap();
    for kind in BOTH {
        let what = format!("for {kind:?}");
        let before = snapshot(&w);
        let refused = w.refused(World::agent(&walls.straddler), set_for(&walls.launch, kind, &[&both]));
        let missing = w.refused(World::agent(&walls.straddler), set_for(&ghost_project, kind, &[&both]));
        let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (&refused, &missing) else {
            panic!("{what}: refused as {refused:?} and {missing:?}, not both as no project");
        };
        assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Project, walls.launch.as_str()), "{what}");
        assert_eq!(missing_row.kind, RowKind::Project, "{what}");
        let said = format!("{refused} | {refused:?} | {}", serde_json::to_string(&refused).unwrap());
        assert!(!said.contains(&name), "{what}: the place's name was said: {said}");
        assert_eq!(
            said.replace(walls.launch.as_str(), "<id>"),
            format!("{missing} | {missing:?} | {}", serde_json::to_string(&missing).unwrap()).replace(ghost_project.as_str(), "<id>"),
            "{what}: the straddled project and one not there read apart"
        );
        assert_eq!(snapshot(&w), before, "{what}: nothing was recorded or asked");
    }
}

/// A place switched off is named all the same: an unseen one reads as a
/// place not there whether its switch is on or off, for threads and jobs.
#[test]
fn a_switched_off_place_is_screened_as_one_switched_on() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let off = |project: &ProjectId, kind: For, places: &[&PlaceId]| {
        let list: Vec<PlaceSwitch> = places.iter().map(|place| PlaceSwitch { place: (*place).clone(), on: false }).collect();
        let (threads, jobs) = match kind {
            For::Threads => (Some(list), None),
            For::Jobs => (None, Some(list)),
        };
        Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads, jobs, job_box: None })
    };
    let ghost = ghost();
    for kind in BOTH {
        for (who, by, project, seen, kept) in [
            ("an open Hive, a sealed place", &walls.launch_hive, &walls.launch, &walls.launch_box, &walls.vault_box),
            ("a sealed Hive, an open place", &walls.vault_hive, &walls.vault, &walls.vault_box, &walls.launch_box),
            ("a thread outside projects, another project's", &walls.home, &walls.office, &walls.office_box, &walls.client_box),
        ] {
            let what = format!("{who}, switched off, for {kind:?}");
            refused_alike(&mut w, by, off(project, kind, &[seen, kept]), off(project, kind, &[seen, &ghost]), kept, &what);
        }
    }
}

// ------------------------------------------------ 5. another project's ask

/// An open Hive, and a thread outside projects, proposing another open
/// project's places with a sealed place among them are refused as no
/// place: nothing is asked of the member.
#[test]
fn proposing_a_sealed_place_for_another_project_asks_nothing() {
    let mut w = World::new();
    let walls = walls(&mut w);
    for (who, by) in [("an open Hive", &walls.launch_hive), ("a thread outside projects", &walls.home)] {
        place_reads_as_ghost(&mut w, by, &walls.office, &[&walls.office_box], &walls.vault_box, who);
        place_reads_as_ghost(&mut w, by, &walls.office, &[&walls.office_box], &walls.client_box, &format!("{who}, a compartment's"));
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing was asked");
}

/// A sealed Hive proposing the places of a sibling sealed project in its
/// own compartment: a place it is not told of (an open one, another
/// compartment's) reads as a place not there, nothing asked; one kept for
/// the compartment it shares is asked of the member.
#[test]
fn a_sealed_hive_proposing_a_sibling_sealed_projects_places() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let ledger = w.project("Client ledger");
    w.ok(w.member(), command("project.set_compartment", json!({ "project": ledger, "compartment": walls.client })));
    for (what, kept) in [("an open place", &walls.launch_box), ("everywhere open", &walls.shared_box), ("another compartment's", &walls.annex_box)] {
        place_reads_as_ghost(&mut w, &walls.vault_hive, &ledger, &[&walls.client_box], kept, what);
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing was asked");
    for kind in BOTH {
        let applied = w.ok(World::agent(&walls.vault_hive), set_for(&ledger, kind, &[&walls.client_box]));
        raised(&applied, &format!("the shared compartment's place, for {kind:?}"));
    }
    assert_eq!(places_of(&w, &ledger), (Vec::new(), Vec::new()), "asked, not set");
}

// ----------------------------------------------------- 6. open work, as was

/// An open Hive naming an open place that only does not reach its own
/// project is still told so, by name; and open work proposing it for
/// another open project still asks the member.
#[test]
fn an_open_place_that_does_not_reach_is_told_as_before() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let office_name = place_name(&w, &walls.office_box);
    for kind in BOTH {
        let refused = w.refused(World::agent(&walls.launch_hive), set_for(&walls.launch, kind, &[&walls.launch_box, &walls.office_box]));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{kind:?}: {refused:?}");
        let said = refused.to_string();
        assert!(said.contains("does not reach Spring launch") && said.contains(&office_name), "{kind:?}: {said}");
    }
    for (who, by) in [("an open Hive", &walls.launch_hive), ("a thread outside projects", &walls.home)] {
        for kind in BOTH {
            let applied = w.ok(World::agent(by), set_for(&walls.office, kind, &[&walls.launch_box]));
            raised(&applied, &format!("{who}, for {kind:?}"));
        }
    }
    assert_eq!(places_of(&w, &walls.office), (Vec::new(), Vec::new()), "asked, not set");
}

// ---------------------------------------------- 7. a place sealed after

/// An ask proposing another open project's places, for threads or for
/// jobs, is hidden from open work once a place it names is kept for a
/// sealed compartment: from the thread that asked and from its project's
/// threads, read as an ask that is not there. The member still has it.
#[test]
fn an_ask_naming_a_place_sealed_after_is_hidden_from_open_work() {
    for kind in BOTH {
        let mut w = World::new();
        let walls = walls(&mut w);
        let ghost_ask: AskId = GHOST_ASK.parse().unwrap();
        let ask = raised(&w.ok(World::agent(&walls.launch_hive), set_for(&walls.office, kind, &[&walls.office_box])), "the premise");
        let from_home = raised(&w.ok(World::agent(&walls.home), set_for(&walls.office, kind, &[&walls.office_box])), "the premise, from home");

        // Before the wall: the project's worker sees the Hive's ask (it may
        // not withdraw it), and the Hive sees the home thread's.
        let peer = w.refused(World::agent(&walls.worker), withdraw(&ask));
        assert!(matches!(peer, Rejected::NotAllowed { .. }), "{kind:?}: seen before the wall: {peer:?}");
        let hive = w.refused(World::agent(&walls.launch_hive), withdraw(&from_home));
        assert!(matches!(hive, Rejected::NotAllowed { .. }), "{kind:?}: seen before the wall: {hive:?}");

        reach_place(&mut w, &walls.office_box, compartments(&[&walls.client]));

        for (who, by, named) in [
            ("the project's worker", &walls.worker, &ask),
            ("the Hive that asked", &walls.launch_hive, &ask),
            ("the Hive, the home thread's ask", &walls.launch_hive, &from_home),
            ("the home thread that asked", &walls.home, &from_home),
        ] {
            let what = format!("{who}, for {kind:?}");
            let before = snapshot(&w);
            let kept = w.refused(World::agent(by), withdraw(named));
            let missing = w.refused(World::agent(by), withdraw(&ghost_ask));
            let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { .. }) = (&kept, &missing) else {
                panic!("{what}: refused as {kept:?} and {missing:?}, not both as no ask");
            };
            assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Ask, named.as_str()), "{what}");
            assert_eq!(
                format!("{kept} | {kept:?}").replace(named.as_str(), "<id>"),
                format!("{missing} | {missing:?}").replace(GHOST_ASK, "<id>"),
                "{what}: a hidden ask and one not there read apart"
            );
            assert_eq!(snapshot(&w), before, "{what}: nothing changed");
        }
        for ask in [&ask, &from_home] {
            assert_eq!(w.ask(ask).state, AskState::Open, "{kind:?}: the member still has it");
            w.ok(w.member(), withdraw(ask));
            assert_eq!(w.ask(ask).state, AskState::Withdrawn, "{kind:?}: the member withdraws it");
        }
    }
}

/// A worker its project's Hive started asks the member for another open
/// project's places by way of that Hive (`via`). Once a place the ask
/// names is kept for a sealed compartment, the Hive no longer sees the
/// ask, and it is let go of it (`ask::reroute_unseen`); the member still
/// has the ask.
#[test]
fn an_ask_naming_a_place_sealed_after_is_let_go_by_the_hive_it_went_through() {
    for kind in BOTH {
        let mut w = World::new();
        let walls = walls(&mut w);
        let role = w.project_role(&walls.launch, ProjectRole::Workhorse);
        let worker = w.thread_in(&walls.launch, &role, "Hang the posters");
        let ask = raised(&w.ok(World::agent(&worker), set_for(&walls.office, kind, &[&walls.office_box])), "the premise");
        let via = w.ask(&ask).via.unwrap_or_else(|| panic!("{kind:?}: the premise: asked by way of a Hive"));
        let hive = w.store.find::<Thread>(via.as_str()).unwrap().expect("the Hive is there");
        assert_eq!(hive.project.as_ref(), Some(&walls.launch), "{kind:?}: the premise: the worker's own project's Hive");

        reach_place(&mut w, &walls.office_box, compartments(&[&walls.client]));

        let row = w.ask(&ask);
        assert_eq!(row.via, None, "{kind:?}: the Hive that no longer sees it is let go");
        assert_eq!(row.state, AskState::Open, "{kind:?}: the member still has it");
        let hidden = w.refused(World::agent(&via), withdraw(&ask));
        assert!(matches!(&hidden, Rejected::NotFound { row } if row.kind == RowKind::Ask), "{kind:?}: {hidden:?}");
    }
}

// ------------------------------------------------------ 8. positive controls

/// Places that reach the project are set, by open and sealed Hives alike,
/// for threads and for jobs; the hub, for jobs only; the member sets any
/// that reach.
#[test]
fn places_that_reach_are_still_set() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let done = |w: &mut World, by: Actor, sent: Command, what: &str| {
        let applied = w.ok(by, sent);
        assert!(matches!(applied.output, Output::Done), "{what}: {:?}", applied.output);
    };

    let launch_hive = World::agent(&walls.launch_hive);
    done(&mut w, launch_hive.clone(), set(&walls.launch, Some(&[&walls.launch_box, &walls.shared_box]), Some(&[&walls.shared_box, &walls.launch_box])), "open Hive");
    assert_eq!(
        places_of(&w, &walls.launch),
        (vec![walls.launch_box.clone(), walls.shared_box.clone()], vec![walls.shared_box.clone(), walls.launch_box.clone()])
    );
    done(&mut w, launch_hive.clone(), set(&walls.launch, None, Some(&[&walls.hub])), "open Hive, the hub for jobs");
    assert_eq!(places_of(&w, &walls.launch).1, vec![walls.hub.clone()]);
    let hub = w.refused(launch_hive, set(&walls.launch, Some(&[&walls.hub]), None));
    assert!(matches!(hub, Rejected::Invalid { .. }) && hub.to_string().contains("is the hub"), "the hub takes no threads: {hub:?}");

    let vault_hive = World::agent(&walls.vault_hive);
    done(&mut w, vault_hive, set(&walls.vault, Some(&[&walls.vault_box, &walls.client_box]), Some(&[&walls.client_box])), "sealed Hive");
    assert_eq!(places_of(&w, &walls.vault), (vec![walls.vault_box.clone(), walls.client_box.clone()], vec![walls.client_box.clone()]));

    for (project, places) in [(&walls.launch, [&walls.shared_box, &walls.launch_box]), (&walls.vault, [&walls.client_box, &walls.vault_box]), (&walls.annex, [&walls.annex_box, &walls.annex_box])] {
        let member = w.member();
        done(&mut w, member.clone(), set(project, Some(&places[..1]), Some(&places[1..])), "the member");
        done(&mut w, member, set(project, None, Some(&[&walls.hub])), "the member, the hub for jobs");
    }
}
