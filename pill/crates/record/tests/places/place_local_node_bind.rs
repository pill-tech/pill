//! A node place added on the hub's own machine (`where: here`) once the
//! hub's own node is paired names that node, so the machine's reach is the
//! place's: a sealed thread the place reaches may run there. Only while no
//! other place names the node (a node is one place), and never for a
//! revoked node or a provider's sandbox.
//!
//! Run with `cargo test -p pill-record --test places place_local_node_bind::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::machine_reaches;
use pill_proto::*;

fn pair(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(
        w.member(),
        Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) }),
    ))
}

/// The hub's own node, paired and named the hub's: the place made when it
/// paired goes, so no place names it yet.
fn local_node(w: &mut World, key: &str) -> NodeId {
    let node = pair(w, "studio", key);
    w.hub(Command::HubLocalNode(HubLocalNode { node: node.clone() })).unwrap();
    assert!(places_of(w, &node).is_empty(), "no place names the hub's node yet");
    node
}

fn here(name: &str, reach: Option<Reach>) -> Command {
    Command::PlaceAdd(PlaceAdd {
        id: None,
        provider: "here".into(),
        name: name.into(),
        kind: PlaceKind::Node,
        location: Where::Here,
        at_once: 2,
        when_full: WhenFull::Queue,
        keeps_idle: None,
        updates: None,
        region: None,
        reach,
    })
}

fn place_row(w: &World, id: &PlaceId) -> Place {
    w.store.find::<Place>(id.as_str()).unwrap().unwrap()
}

fn places_of(w: &World, node: &NodeId) -> Vec<Place> {
    w.store.all::<Place>().unwrap().into_iter().filter(|p| p.node.as_ref() == Some(node)).collect()
}

fn only(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, ..Reach::nowhere() }
}

fn sealed_in(project: &ProjectId) -> Reaching {
    Reaching::work(ReachCtx { project: Some(project.clone()), sealed: true, ..ReachCtx::default() })
}

#[test]
fn a_here_place_added_after_the_hubs_node_names_it() {
    let mut w = World::new();
    let local = local_node(&mut w, "1a");
    let open = w.project("Open");
    let sealed = w.project("Sealed");
    let node_row = w.store.find::<Node>(local.as_str()).unwrap().unwrap();
    let reaching = sealed_in(&sealed);

    // Placeless, the node reaches everywhere not sealed off: never a sealed thread.
    let places = w.store.all::<Place>().unwrap();
    assert!(!machine_reaches(&[], &places, &local, Some(&node_row), false, &reaching));

    let place: PlaceId = made(&w.ok(w.member(), here("Straddler", Some(only(&[&open, &sealed])))));
    let row = place_row(&w, &place);
    assert_eq!(row.node.as_ref(), Some(&local), "{row:?}");
    assert!(!row.auto_node, "the member's place");
    let places = w.store.all::<Place>().unwrap();
    assert!(machine_reaches(&[], &places, &local, Some(&node_row), false, &reaching), "the place's reach is the machine's");
    let elsewhere = sealed_in(&w.project("Elsewhere"));
    assert!(!machine_reaches(&[], &places, &local, Some(&node_row), false, &elsewhere), "only what the place reaches");

    // Removed, the machine is placeless again.
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: place.clone() }));
    assert!(w.store.find::<Place>(place.as_str()).unwrap().is_none());
    assert!(places_of(&w, &local).is_empty());
    let places = w.store.all::<Place>().unwrap();
    assert!(!machine_reaches(&[], &places, &local, Some(&node_row), false, &reaching));

    // And a place added again names it again.
    let again: PlaceId = made(&w.ok(w.member(), here("Again", Some(only(&[&open, &sealed])))));
    assert_eq!(place_row(&w, &again).node.as_ref(), Some(&local));
}

#[test]
fn a_node_already_named_by_a_place_is_not_named_twice() {
    let mut w = World::new();
    let local = local_node(&mut w, "2b");
    let first: PlaceId = made(&w.ok(w.member(), here("This machine", None)));
    assert_eq!(place_row(&w, &first).node.as_ref(), Some(&local));
    let second: PlaceId = made(&w.ok(w.member(), here("Second", None)));
    assert_eq!(place_row(&w, &second).node, None, "a node is one place");
    assert_eq!(places_of(&w, &local).iter().map(|p| &p.id).collect::<Vec<_>>(), [&first]);
}

#[test]
fn turning_the_hubs_machine_on_names_its_node_once() {
    let mut w = World::new();
    let local = local_node(&mut w, "3c");
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: None }));
    let own = places_of(&w, &local);
    assert_eq!(own.len(), 1, "{own:?}");
    assert_eq!((own[0].name.as_str(), own[0].location), ("This machine", Where::Here));
}

#[test]
fn a_revoked_hub_node_is_named_by_no_new_place() {
    let mut w = World::new();
    let local = local_node(&mut w, "4d");
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: local.clone() }));
    assert!(w.store.find::<Node>(local.as_str()).unwrap().unwrap().revoked);
    let place: PlaceId = made(&w.ok(w.member(), here("Here", None)));
    assert_eq!(place_row(&w, &place).node, None);
}

#[test]
fn a_sandbox_hub_node_is_named_by_no_new_place() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let local = local_node(&mut w, "5e");
    let _ = w.hub(Command::HubNodeReported(NodeReported { node: local.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(boat), capacity: None, threads_dir: None }));
    assert!(w.store.find::<Node>(local.as_str()).unwrap().unwrap().sandbox.is_some());
    let place: PlaceId = made(&w.ok(w.member(), here("Here", None)));
    assert_eq!(place_row(&w, &place).node, None);
}

#[test]
fn a_here_place_with_no_hub_node_names_none() {
    let mut w = World::new();
    let place = w.place("This machine", 2);
    assert_eq!(place_row(&w, &place).node, None);
}

#[test]
fn an_away_or_other_kind_place_never_names_the_hubs_node() {
    let mut w = World::new();
    let local = local_node(&mut w, "6f");
    let mut away = here("Away", None);
    if let Command::PlaceAdd(a) = &mut away {
        a.location = Where::Away;
    }
    let away: PlaceId = made(&w.ok(w.member(), away));
    assert_eq!(place_row(&w, &away).node, None);
    assert!(places_of(&w, &local).is_empty());
}

/// Review 1 P2-1: only the first node place here (the one the hub names its
/// node by each time it starts) names the node. With `This machine` gone
/// and another here-place already made, a newer one names nothing, so the
/// hub's next start names the node by one place only.
#[test]
fn only_the_first_here_place_names_the_node_across_a_restart() {
    let mut w = World::new();
    let local = local_node(&mut w, "7a");
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: None }));
    let first = places_of(&w, &local);
    assert_eq!(first.len(), 1, "{first:?}");
    let p0 = first[0].id.clone();
    let p1: PlaceId = made(&w.ok(w.member(), here("Second", None)));
    assert_eq!(place_row(&w, &p1).node, None, "P0 names the node");
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: p0.clone() }));
    assert!(places_of(&w, &local).is_empty());
    let p2: PlaceId = made(&w.ok(w.member(), here("Third", None)));
    assert_eq!(place_row(&w, &p2).node, None, "P1 is the hub's machine's place: P2 never names the node");
    // The hub starts again: it names its node by the first place here.
    let _ = w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    let named = places_of(&w, &local);
    assert_eq!(named.iter().map(|p| &p.id).collect::<Vec<_>>(), [&p1], "one place names the node: {named:?}");
    assert_eq!(place_row(&w, &p2).node, None);
}

#[test]
fn a_hub_place_here_never_names_the_hubs_node() {
    let mut w = World::new();
    let local = local_node(&mut w, "8b");
    let mut hub = here("The hub", None);
    if let Command::PlaceAdd(a) = &mut hub {
        a.kind = PlaceKind::Hub;
    }
    let hub: PlaceId = made(&w.ok(w.member(), hub));
    assert_eq!(place_row(&w, &hub).node, None);
    assert!(places_of(&w, &local).is_empty());
    // And a node place here after it still names the node.
    let node_place: PlaceId = made(&w.ok(w.member(), here("This machine", None)));
    assert_eq!(place_row(&w, &node_place).node.as_ref(), Some(&local));
}
