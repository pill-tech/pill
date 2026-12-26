//! An ask names every resource the setting it would change names, nested
//! ones included (`itm_01M9VKP0TS31M15V5G7G8W5E3Q`; `waves/active #13822`
//! N2, audited `#13830`):
//!
//! - `role.update` (and `role.create`, screened alike though a thread is
//!   never let ask for a new role's `may_use`): each place and connection
//!   in `may_use`;
//! - `project.set_repos`: the Git account each repository reaches it
//!   through.
//!
//! One later kept for a sealed compartment (`reach.set ... force`) hides
//! the ask from open work, word for word as an ask that is not there
//! (`ask_sealed_for`), and lets go of the Hive it went through
//! (`ask::reroute_unseen`). The member still has it, and may withdraw it.
//!
//! Run with `cargo test -p pill-record --test asks ask_sealed_nested::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::{json, Value};

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn compartments(of: &[&CompartmentId]) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: of.iter().map(|c| (*c).clone()).collect() }, ..Reach::nowhere() }
}

fn seal(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    compartment
}

fn reach(w: &mut World, target: ReachTarget, reach: Reach) {
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target, reach: Some(reach), force: true }));
}

/// Two open projects and a sealed one, a Hive and a worker in the first, a
/// thread outside projects, and a place, a connection and a Git account
/// kept everywhere open: each open thread may name them.
struct Walls {
    launch: ProjectId,
    office: ProjectId,
    client: CompartmentId,
    launch_hive: ThreadId,
    worker: ThreadId,
    home: ThreadId,
    place: PlaceId,
    connection: ConnectionId,
    git_account: GitAccountId,
}

fn walls(w: &mut World) -> Walls {
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let vault = w.project("Client books");
    let client = seal(w, &vault, "Client");
    let launch_hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Print the posters");
    let home = w.thread(None, "Plan the week");
    let place = w.place("Shared box", 4);
    let connection: ConnectionId = made(&w.ok(
        w.member(),
        command("connection.make", json!({ "name": "Shared tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" } })),
    ));
    let git_account: GitAccountId = made(&w.ok(
        w.member(),
        command("git_account.add", json!({ "forge": "github", "login": "shared", "sign_in": { "kind": "app", "secret_ref": "git:shared", "how": "token" } })),
    ));
    for target in [
        ReachTarget::Place { place: place.clone() },
        ReachTarget::Connection { connection: connection.clone() },
        ReachTarget::GitAccount { git_account: git_account.clone() },
    ] {
        reach(w, target, Reach::everywhere());
    }
    Walls { launch, office, client, launch_hive, worker, home, place, connection, git_account }
}

/// Which nested resource a proposal names, and so which one is sealed after.
#[derive(Clone, Copy, Debug)]
enum Named {
    Place,
    Connection,
    GitAccount,
}

impl Named {
    fn target(self, walls: &Walls) -> ReachTarget {
        match self {
            Named::Place => ReachTarget::Place { place: walls.place.clone() },
            Named::Connection => ReachTarget::Connection { connection: walls.connection.clone() },
            Named::GitAccount => ReachTarget::GitAccount { git_account: walls.git_account.clone() },
        }
    }

    fn may_use(self, walls: &Walls) -> Value {
        match self {
            Named::Place => json!({ "places": [walls.place], "connections": [] }),
            Named::Connection => json!({ "places": [], "connections": [walls.connection] }),
            Named::GitAccount => unreachable!("a role uses no Git account"),
        }
    }
}

/// Every proposal under test: what it is, the resource it names nested,
/// and the command.
fn proposals(w: &World, walls: &Walls) -> Vec<(String, Named, Command)> {
    let role = w.project_role(&walls.launch, ProjectRole::Workhorse);
    let mut all = Vec::new();
    for named in [Named::Place, Named::Connection] {
        all.push((
            format!("role.update, may_use {named:?}"),
            named,
            command("role.update", json!({ "role": role, "may_use": named.may_use(walls) })),
        ));
    }
    all.push((
        "project.set_repos, another project's".into(),
        Named::GitAccount,
        Command::ProjectSetRepos(ProjectSetRepos {
            project: walls.office.clone(),
            repos: vec![RepoLink { repo: "acme/office".into(), git_account: Some(walls.git_account.clone()), profile: None, no_ai_attribution: false }],
        }),
    ));
    all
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

fn snapshot(w: &World) -> (Revision, String) {
    (w.store.revision(), serde_json::to_string(&w.store.all::<Ask>().unwrap()).unwrap())
}

/// `by` is refused `named` word for word as an ask that is not there, and
/// nothing changes.
fn hidden_from(w: &mut World, by: &ThreadId, named: &AskId, what: &str) {
    let ghost: AskId = GHOST_ASK.parse().unwrap();
    let before = snapshot(w);
    let kept = w.refused(World::agent(by), withdraw(named));
    let missing = w.refused(World::agent(by), withdraw(&ghost));
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { .. }) = (&kept, &missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as no ask");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Ask, named.as_str()), "{what}");
    assert_eq!(
        format!("{kept} | {kept:?} | {}", serde_json::to_string(&kept).unwrap()).replace(named.as_str(), "<id>"),
        format!("{missing} | {missing:?} | {}", serde_json::to_string(&missing).unwrap()).replace(GHOST_ASK, "<id>"),
        "{what}: a hidden ask and one not there read apart"
    );
    assert_eq!(snapshot(w), before, "{what}: nothing changed");
}

/// An open Hive's ask naming a place, a connection (a role's `may_use`) or
/// a Git account (a project's repositories) is seen by its project's
/// threads; once that resource is kept for a sealed compartment, the ask is
/// hidden from them and from the Hive itself, read as an ask that is not
/// there. The member still has it, and withdraws it.
#[test]
fn an_ask_naming_a_nested_resource_sealed_after_is_hidden_from_open_work() {
    let count = proposal_count();
    for index in 0..count {
        let (mut w, walls) = World::new_with_walls();
        let (what, named, proposal) = proposals(&w, &walls).swap_remove(index);
        let ask = raised(&w.ok(World::agent(&walls.launch_hive), proposal), &format!("{what}: the premise"));

        // Before the wall: the project's worker sees the Hive's ask (it may
        // not withdraw it).
        let peer = w.refused(World::agent(&walls.worker), withdraw(&ask));
        assert!(matches!(peer, Rejected::NotAllowed { .. }), "{what}: seen before the wall: {peer:?}");

        let target = named.target(&walls);
        reach(&mut w, target, compartments(&[&walls.client]));

        hidden_from(&mut w, &walls.worker, &ask, &format!("{what}: the project's worker"));
        hidden_from(&mut w, &walls.launch_hive, &ask, &format!("{what}: the Hive that asked"));
        assert_eq!(w.ask(&ask).state, AskState::Open, "{what}: the member still has it");
        w.ok(w.member(), withdraw(&ask));
        assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "{what}: the member withdraws it");
    }
}

/// A thread outside projects proposing another project's repositories
/// through a Git account: once that account is kept for a sealed
/// compartment, the ask is hidden from it and from the project's Hive.
#[test]
fn a_repos_ask_from_outside_projects_is_hidden_once_its_git_account_is_sealed() {
    let (mut w, walls) = World::new_with_walls();
    let office_hive = w.hive(&walls.office);
    let proposal = Command::ProjectSetRepos(ProjectSetRepos {
        project: walls.office.clone(),
        repos: vec![RepoLink { repo: "acme/office".into(), git_account: Some(walls.git_account.clone()), profile: None, no_ai_attribution: false }],
    });
    let ask = raised(&w.ok(World::agent(&walls.home), proposal), "the premise");
    let hive = w.refused(World::agent(&office_hive), withdraw(&ask));
    assert!(matches!(hive, Rejected::NotAllowed { .. }), "seen before the wall: {hive:?}");

    reach(&mut w, Named::GitAccount.target(&walls), compartments(&[&walls.client]));

    hidden_from(&mut w, &walls.home, &ask, "the home thread that asked");
    hidden_from(&mut w, &office_hive, &ask, "the project's Hive");
    assert_eq!(w.ask(&ask).state, AskState::Open, "the member still has it");
}

/// A worker its project's Hive started asks the member by way of that Hive
/// (`via`). Once a nested resource the ask names is kept for a sealed
/// compartment, the Hive no longer sees the ask and is let go of it
/// (`ask::reroute_unseen`); the member still has it.
#[test]
fn an_ask_naming_a_nested_resource_sealed_after_is_let_go_by_the_hive_it_went_through() {
    let count = proposal_count();
    for index in 0..count {
        let (mut w, walls) = World::new_with_walls();
        let (what, named, proposal) = proposals(&w, &walls).swap_remove(index);
        let role = w.project_role(&walls.launch, ProjectRole::Workhorse);
        let worker = w.thread_in(&walls.launch, &role, "Hang the posters");
        let ask = raised(&w.ok(World::agent(&worker), proposal), &format!("{what}: the premise"));
        let via = w.ask(&ask).via.unwrap_or_else(|| panic!("{what}: the premise: asked by way of a Hive"));
        let hive = w.store.find::<Thread>(via.as_str()).unwrap().expect("the Hive is there");
        assert_eq!(hive.project.as_ref(), Some(&walls.launch), "{what}: the premise: the worker's own project's Hive");

        reach(&mut w, named.target(&walls), compartments(&[&walls.client]));

        let row = w.ask(&ask);
        assert_eq!(row.via, None, "{what}: the Hive that no longer sees it is let go");
        assert_eq!(row.state, AskState::Open, "{what}: the member still has it");
        hidden_from(&mut w, &via, &ask, &format!("{what}: the Hive it went through"));
    }
}

/// Positive control: an ask whose nested resources are kept for other open
/// work only (never a sealed compartment) stays seen by the Hive that
/// asked and by the project's worker; the Hive may still withdraw it.
#[test]
fn an_ask_naming_a_nested_resource_moved_between_open_projects_stays_seen() {
    let count = proposal_count();
    for index in 0..count {
        let (mut w, walls) = World::new_with_walls();
        let (what, named, proposal) = proposals(&w, &walls).swap_remove(index);
        let ask = raised(&w.ok(World::agent(&walls.launch_hive), proposal), &format!("{what}: the premise"));
        let open = Reach { projects: ProjectReach::Only { projects: vec![walls.launch.clone(), walls.office.clone()] }, ..Reach::nowhere() };
        reach(&mut w, named.target(&walls), open);
        let peer = w.refused(World::agent(&walls.worker), withdraw(&ask));
        assert!(matches!(peer, Rejected::NotAllowed { .. }), "{what}: still seen: {peer:?}");
        assert_eq!(w.ask(&ask).state, AskState::Open, "{what}");
        w.ok(World::agent(&walls.launch_hive), withdraw(&ask));
        assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "{what}: the Hive that asked withdraws it");
    }
}

/// A thread never asks for a new role with a `may_use`: `role.create`
/// with one is the member's alone, refused outright, so no such ask is
/// ever raised (`ask_sealed_for` screens its `may_use` all the same).
#[test]
fn a_thread_never_asks_for_a_new_roles_may_use() {
    let (mut w, walls) = World::new_with_walls();
    for named in [Named::Place, Named::Connection] {
        let before = snapshot(&w);
        let refused = w.refused(
            World::agent(&walls.launch_hive),
            command("role.create", json!({ "scope": { "kind": "project", "project": walls.launch }, "name": "Builder", "text": "Builds.", "may_use": named.may_use(&walls) })),
        );
        assert!(matches!(refused, Rejected::MembersOnly { .. }), "{named:?}: {refused:?}");
        assert_eq!(snapshot(&w), before, "{named:?}: nothing asked");
    }
}

fn proposal_count() -> usize {
    let (w, walls) = World::new_with_walls();
    proposals(&w, &walls).len()
}

trait WithWalls {
    fn new_with_walls() -> (World, Walls);
}

impl WithWalls for World {
    fn new_with_walls() -> (World, Walls) {
        let mut w = World::new();
        let walls = walls(&mut w);
        (w, walls)
    }
}
