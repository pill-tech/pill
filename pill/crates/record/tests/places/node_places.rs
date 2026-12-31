//! A paired machine is a place of its own: pairing a node makes its place,
//! away from the hub and linked by the node's id, so a project's places list
//! it. A place a member named for the machine is linked instead of a second
//! place; the hub's own machine keeps its one place; a renamed machine's
//! place follows its name; a machine that joins by a token gets its place
//! once it says it is no provider's sandbox; a revoked machine's place goes
//! or is switched off; a place a member made is never dropped; and a record
//! from before is given the places once.
//!
//! Run with `cargo test -p pill-record --test places node_places::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;

fn pair(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(
        w.member(),
        Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) }),
    ))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn place_row(w: &World, id: &PlaceId) -> Option<Place> {
    w.store.find::<Place>(id.as_str()).unwrap()
}

fn cpus(w: &mut World, node: &NodeId, total_cpus: u32) {
    w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: "Ubuntu 24.04".into(), sandbox: None, capacity: Some(pill_proto::vm::HostCapacity { total_ram_mb: 32_768, total_cpus }), threads_dir: None, home: None })).unwrap();
}

fn offer(w: &mut World, project: &ProjectId, tasks: &[&PlaceId], jobs: &[&PlaceId]) {
    let switches = |places: &[&PlaceId]| places.iter().map(|p| PlaceSwitch { place: (*p).clone(), on: true }).collect::<Vec<_>>();
    w.ok(w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads: Some(switches(tasks)), jobs: Some(switches(jobs)), job_box: None }));
}

fn places_of(w: &World, node: &NodeId) -> Vec<Place> {
    w.store.all::<Place>().unwrap().into_iter().filter(|p| p.node.as_ref() == Some(node)).collect()
}

#[test]
fn a_paired_machine_is_a_place_linked_by_its_id() {
    let mut w = World::new();
    let studio = pair(&mut w, "Studio server", "1a");
    let own = places_of(&w, &studio);
    assert_eq!(own.len(), 1, "{own:?}");
    let place = &own[0];
    // Room for a thread, its helpers and the threads it starts side by
    // side; full, work goes to the next machine rather than waiting.
    assert_eq!((place.name.as_str(), place.kind, place.location, place.at_once), ("Studio server", PlaceKind::Node, Where::Away, 8));
    assert_eq!(place.when_full, WhenFull::Next);
    assert!(place.reach.is_everywhere());
    assert!(place.auto_node, "made by the hub");
    assert!(w.store.find::<Node>(studio.as_str()).unwrap().unwrap().placed);

    // Renamed, its place follows.
    w.ok(w.member(), Command::NodeRename(NodeRename { node: studio.clone(), name: "Studio".into() }));
    assert_eq!(places_of(&w, &studio)[0].name, "Studio");

    // A place named for a machine is that machine's place: linked, not a second one.
    let box_place: PlaceId = made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd {
            region: None,
            reach: None,
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: "ssh".into(),
            name: "Linux build box".into(),
            location: Where::Away,
            at_once: 4,
            when_full: WhenFull::Queue,
        }),
    ));
    let build = pair(&mut w, "Linux build box", "2b");
    let linked = places_of(&w, &build);
    assert_eq!(linked.iter().map(|p| &p.id).collect::<Vec<_>>(), [&box_place]);
    assert_eq!(linked[0].kind, PlaceKind::Node);
    assert!(!linked[0].auto_node, "the member's place, linked by its name");
}

#[test]
fn the_hubs_own_machine_keeps_one_place() {
    let mut w = World::new();
    let here = w.place("This machine", 4);
    let own = pair(&mut w, "This machine's node", "3c");
    assert_eq!(places_of(&w, &own).len(), 1, "made when it paired");
    w.hub(Command::HubLocalNode(HubLocalNode { node: own.clone() })).unwrap();
    let left = places_of(&w, &own);
    assert_eq!(left.iter().map(|p| &p.id).collect::<Vec<_>>(), [&here], "{left:?}");
}

#[test]
fn a_record_from_before_gives_its_machines_their_places_once() {
    let dir = std::env::temp_dir().join(format!("pill-node-places-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let home = pair(&mut w, "Home server", "4d");
    // As a record from before had it: the node, with no place, and the
    // workspace not yet through the change.
    for place in places_of(&w, &home) {
        w.ok(w.member(), Command::PlaceRemove(OnPlace { place: place.id }));
    }
    assert!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().nodes_placed, "a new workspace is through it");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let text: String = raw.query_row("SELECT body FROM r_workspace WHERE id = ?", [WORKSPACE_KEY], |row| row.get(0)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value.as_object_mut().unwrap().remove("nodes_placed");
    raw.execute("UPDATE r_workspace SET body = ? WHERE id = ?", [value.to_string(), WORKSPACE_KEY.to_owned()]).unwrap();
    drop(raw);
    assert!(!w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().nodes_placed);
    assert!(places_of(&w, &home).is_empty());
    w.tick();
    assert_eq!(places_of(&w, &home).len(), 1);
    assert!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().nodes_placed);
    // Once: a place the member removes since stays removed.
    let place = places_of(&w, &home)[0].id.clone();
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place }));
    w.tick();
    assert!(places_of(&w, &home).is_empty());
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn join(w: &mut World, token: u8, key: u8, name: &str) -> NodeId {
    let m = w.member();
    w.send(m, Command::NodeJoinToken(NodeJoinToken { multi: true, expires: None, max_uses: None, digest: digest(token) })).unwrap();
    made(&w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(token), id: None, name: name.into(), os: "Ubuntu 24.04".into(), public_key: digest(key) })).unwrap())
}

fn report(w: &mut World, node: &NodeId, sandbox: Option<SandboxProviderId>) {
    let _ = w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: "Ubuntu 24.04".into(), sandbox, capacity: None, threads_dir: None, home: None }));
}

/// A fresh hub pairs its own machine's node, names it the hub's, then
/// turns the machine on as a place: one place, `This machine`, here.
#[test]
fn a_fresh_hubs_machine_is_one_place() {
    let mut w = World::new();
    let local = pair(&mut w, "studio", "5e");
    assert_eq!(places_of(&w, &local).len(), 1, "made when it paired");
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    assert!(places_of(&w, &local).is_empty(), "the place made when it paired goes with no `This machine` yet");
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: None }));
    let all: Vec<Place> = w.store.all::<Place>().unwrap().into_iter().filter(|p| p.kind.takes_threads()).collect();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!((all[0].name.as_str(), all[0].location, all[0].node.as_ref()), ("This machine", Where::Here, Some(&local)));
}

/// A thread already pinned to the place made when the hub's machine paired
/// is pinned to `This machine` once that is made, and the other goes.
#[test]
fn a_used_place_of_the_hubs_machine_is_folded_into_this_machine() {
    let mut w = World::new();
    let local = pair(&mut w, "studio", "6f");
    let made_place = places_of(&w, &local)[0].id.clone();
    let thread = w.thread(None, "Pinned early");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(made_place.clone()) }));
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    assert_eq!(places_of(&w, &local).len(), 1, "in use: kept until `This machine` is made");
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: None }));
    let left = places_of(&w, &local);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!((left[0].name.as_str(), left[0].location), ("This machine", Where::Here));
    assert!(w.store.find::<Place>(made_place.as_str()).unwrap().is_none());
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.pinned_place.as_ref(), Some(&left[0].id));
}

/// Only the places the hub made are dropped: a place a member made and
/// that was linked to the machine by its name stays, when the machine is
/// the hub's own and when it is revoked.
#[test]
fn a_place_a_member_made_is_never_dropped() {
    let mut w = World::new();
    let theirs: PlaceId = made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd {
            region: None,
            reach: None,
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: "ssh".into(),
            name: "Lab box".into(),
            location: Where::Away,
            at_once: 3,
            when_full: WhenFull::Queue,
        }),
    ));
    let lab = pair(&mut w, "Lab box", "7a");
    assert_eq!(places_of(&w, &lab).iter().map(|p| &p.id).collect::<Vec<_>>(), [&theirs], "linked, not a second place");
    w.hub(Command::HubLocalNode(HubLocalNode { node: lab.clone() })).unwrap();
    assert!(w.store.find::<Place>(theirs.as_str()).unwrap().is_some(), "not dropped for the hub's machine");
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: lab.clone() }));
    let kept = w.store.find::<Place>(theirs.as_str()).unwrap().expect("not dropped when revoked");
    assert_eq!(kept.state, PlaceState::Off, "but no thread is sent to a revoked machine");
}

/// A revoked machine's own place goes when nothing uses it; one a thread
/// is pinned to stays, switched off, and the thread is no longer kept to
/// it.
#[test]
fn a_revoked_machines_place_goes_or_is_switched_off() {
    let mut w = World::new();
    let spare = pair(&mut w, "Spare", "8b");
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: spare.clone() }));
    assert!(places_of(&w, &spare).is_empty(), "nothing used it: dropped");

    let busy = pair(&mut w, "Busy", "9c");
    let place = places_of(&w, &busy)[0].id.clone();
    let thread = w.thread(None, "Pinned there");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place.clone()) }));
    // It runs there when the machine is revoked: the hub is told to end it.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(&w, &thread).turn.clone().expect("a turn, running at its pin");
    assert_eq!(thread_row(&w, &thread).place.as_ref(), Some(&place));
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(busy.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let revoked = w.ok(w.member(), Command::NodeRevoke(OnNode { node: busy.clone() }));
    let said = events_of(&revoked.events, EventKind::NodeRevoked);
    assert_eq!(said[0].detail["running"], serde_json::json!([thread]));
    let left = w.store.find::<Place>(place.as_str()).unwrap().expect("in use: kept");
    assert_eq!(left.state, PlaceState::Off);
    assert!(left.auto_node && left.node.as_ref() == Some(&busy), "still the revoked machine's, so nothing is sent there");
    // The thread names a place that is still there: never one that is gone.
    let row = thread_row(&w, &thread);
    assert_eq!((row.pinned_place.as_ref(), row.place.as_ref()), (Some(&place), Some(&place)));
    // Its next turn is not kept to the revoked machine: it starts elsewhere.
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    let desk = w.place("Desk", 2);
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.place.as_ref()), (ThreadState::Running, Some(&desk)), "{row:?}");
}

/// A machine that joins by a token has no place until it says what it is:
/// a provider's sandbox never gets one, a machine of its own does, once.
#[test]
fn a_joined_machine_is_placed_once_it_is_no_sandbox() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();

    let sandbox = join(&mut w, 0xd1, 0xd2, "bt-1f2e");
    assert!(places_of(&w, &sandbox).is_empty(), "no place before it says what it is");
    report(&mut w, &sandbox, Some(boat.clone()));
    assert!(places_of(&w, &sandbox).is_empty(), "a sandbox never gets one");
    report(&mut w, &sandbox, Some(boat));
    assert!(places_of(&w, &sandbox).is_empty());

    let desk = join(&mut w, 0xd3, 0xd4, "Desk");
    assert!(places_of(&w, &desk).is_empty());
    report(&mut w, &desk, None);
    let own = places_of(&w, &desk);
    assert_eq!(own.len(), 1, "{own:?}");
    assert!(own[0].auto_node && own[0].state == PlaceState::On);
    // Removed by the member, it stays removed when the machine says so again.
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: own[0].id.clone() }));
    report(&mut w, &desk, None);
    w.hub(Command::HubNodeReported(NodeReported { node: desk.clone(), os: "Ubuntu 26.04".into(), sandbox: None, capacity: None, threads_dir: None, home: None })).unwrap();
    assert!(places_of(&w, &desk).is_empty());

    // The hub's own machine joins with no second place.
    let local = join(&mut w, 0xd5, 0xd6, "This Mac");
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    report(&mut w, &local, None);
    assert!(places_of(&w, &local).is_empty());
}

/// A machine paired by hand that later says it is a provider's sandbox
/// loses the place made for it.
#[test]
fn a_paired_machine_that_turns_out_a_sandbox_loses_its_place() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let node = pair(&mut w, "bt-9a9a", "aa");
    assert_eq!(places_of(&w, &node).len(), 1);
    report(&mut w, &node, Some(boat));
    assert!(places_of(&w, &node).is_empty());
}

/// A sandbox's place that is still in use is switched off and let go of
/// the sandbox: it is no longer one the hub keeps for a machine.
#[test]
fn an_unlinked_sandbox_leftover_is_no_machines_place() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let node = pair(&mut w, "bt-7c7c", "7c");
    let place = places_of(&w, &node)[0].id.clone();
    let thread = w.thread(None, "Pinned there");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place.clone()) }));
    report(&mut w, &node, Some(boat));
    let left = place_row(&w, &place).expect("in use: kept");
    assert_eq!((left.state, left.node.as_ref(), left.auto_node), (PlaceState::Off, None, false), "{left:?}");
    assert_eq!(thread_row(&w, &thread).pinned_place, Some(place));
}

/// A machine that says how many CPUs it has runs one thread for each at
/// its place, eight at least, as the number changes; a number the member
/// set is kept.
#[test]
fn a_machines_place_follows_its_cpus_unless_the_member_set_it() {
    let mut w = World::new();
    let big = pair(&mut w, "Big box", "4e");
    let place = places_of(&w, &big)[0].id.clone();
    assert_eq!(place_row(&w, &place).unwrap().at_once, 8);
    cpus(&mut w, &big, 16);
    assert_eq!(place_row(&w, &place).unwrap().at_once, 16);
    cpus(&mut w, &big, 12);
    assert_eq!(place_row(&w, &place).unwrap().at_once, 12);
    cpus(&mut w, &big, 4);
    assert_eq!(place_row(&w, &place).unwrap().at_once, 8, "never fewer than eight");
    w.ok(w.member(), Command::PlaceUpdate(PlaceUpdate { place: place.clone(), name: None, kind: None, at_once: Some(5), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }));
    cpus(&mut w, &big, 32);
    assert_eq!(place_row(&w, &place).unwrap().at_once, 5, "the member's number is kept");
}

/// Once another machine runs threads, the hub's own machine is a place
/// too: it keeps running threads beside the other, whichever paired first.
#[test]
fn the_hubs_machine_is_a_place_once_another_machine_pairs() {
    for local_first in [true, false] {
        let mut w = World::new();
        let (local, studio) = if local_first {
            let local = pair(&mut w, "Mac", "1d");
            w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
            assert!(w.store.all::<Place>().unwrap().iter().all(|p| !p.kind.takes_threads()), "alone, no place yet");
            (local, pair(&mut w, "Studio", "2d"))
        } else {
            let studio = pair(&mut w, "Studio", "2d");
            let local = pair(&mut w, "Mac", "1d");
            w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
            (local, studio)
        };
        let here = places_of(&w, &local);
        assert_eq!(here.len(), 1, "{local_first}: {here:?}");
        let here = &here[0];
        assert_eq!((here.name.as_str(), here.location, here.state), ("This machine", Where::Here, PlaceState::On), "{local_first}");
        assert_eq!((here.at_once, &here.when_full), (8, &WhenFull::Next), "{local_first}: as a paired machine of its size");
        assert_eq!(places_of(&w, &studio).len(), 1, "{local_first}");

        // Both take threads: the first fills one, the next goes to the other.
        let mut at = std::collections::BTreeSet::new();
        for n in 0..9 {
            let thread = w.thread(None, &format!("Thread {n}"));
            w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
            let row = thread_row(&w, &thread);
            assert_eq!(row.state, ThreadState::Running, "{local_first}: {row:?}");
            at.insert(row.place.unwrap());
        }
        assert_eq!(at, [here.id.clone(), places_of(&w, &studio)[0].id.clone()].into_iter().collect(), "{local_first}");
    }
}

/// Folded into `This machine`, every row that named the place made when
/// the hub's machine paired names `This machine`: a project's places for
/// tasks and jobs, a role, a contact.
#[test]
fn what_named_the_hubs_machines_place_names_this_machine() {
    let mut w = World::new();
    let local = pair(&mut w, "studio", "3e");
    let early = places_of(&w, &local)[0].id.clone();
    let launch = w.project("Spring launch");
    offer(&mut w, &launch, &[&early], &[&early]);
    let builds = w.role("builds", |role| role.may_use.places = vec![early.clone()]);
    let ana: ContactId = made(&w.ok(w.member(), Command::ContactAdd(ContactAdd { id: None, name: "Ana".into(), addresses: Vec::new(), place: Some(early.clone()), projects: Vec::new() })));
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    assert!(place_row(&w, &early).is_some(), "in use: kept until `This machine` is made");
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: None }));
    assert!(place_row(&w, &early).is_none());
    let here = places_of(&w, &local)[0].id.clone();
    let settings = w.store.find::<Project>(launch.as_str()).unwrap().unwrap().settings;
    assert_eq!(settings.task_places, vec![PlaceSwitch { place: here.clone(), on: true }]);
    assert_eq!(settings.job_places, vec![PlaceSwitch { place: here.clone(), on: true }]);
    assert_eq!(w.store.find::<Role>(builds.as_str()).unwrap().unwrap().may_use.places, vec![here.clone()]);
    assert_eq!(w.store.find::<Contact>(ana.as_str()).unwrap().unwrap().place, Some(here));
}

/// A place the member removes is named by nothing after: a pinned thread,
/// a project's places for tasks and jobs, a contact let go of it. A role
/// that may use it keeps it until the role lets go.
#[test]
fn a_removed_place_is_named_by_nothing() {
    let mut w = World::new();
    let spare = w.place("Spare box", 2);
    let launch = w.project("Spring launch");
    offer(&mut w, &launch, &[&spare], &[&spare]);
    let thread = w.thread(None, "Pinned there");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(spare.clone()) }));
    let ana: ContactId = made(&w.ok(w.member(), Command::ContactAdd(ContactAdd { id: None, name: "Ana".into(), addresses: Vec::new(), place: Some(spare.clone()), projects: Vec::new() })));
    let builds = w.role("builds", |role| role.may_use.places = vec![spare.clone()]);
    let refused = w.refused(w.member(), Command::PlaceRemove(OnPlace { place: spare.clone() }));
    assert!(refused.to_string().contains("`builds`"), "{refused}");
    assert!(place_row(&w, &spare).is_some());
    assert_eq!(thread_row(&w, &thread).pinned_place.as_ref(), Some(&spare), "a refusal changes nothing");
    let let_go: RoleUpdate = serde_json::from_value(serde_json::json!({ "role": builds, "clear": ["may_use"] })).unwrap();
    w.ok(w.member(), Command::RoleUpdate(let_go));

    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: spare.clone() }));
    assert!(place_row(&w, &spare).is_none());
    let row = thread_row(&w, &thread);
    assert_eq!((row.pinned_place, row.place), (None, None));
    let settings = w.store.find::<Project>(launch.as_str()).unwrap().unwrap().settings;
    assert!(settings.task_places.is_empty() && settings.job_places.is_empty(), "{settings:?}");
    assert_eq!(w.store.find::<Contact>(ana.as_str()).unwrap().unwrap().place, None);
}

/// With its machine away, a thread at the place the hub made for it may
/// run only where it could have been put: at another machine's place its
/// project offers and its role may use, never at one either keeps it from.
#[test]
fn a_thread_falls_back_only_to_places_it_may_run_at() {
    let mut w = World::new();
    let a = pair(&mut w, "Laptop", "5a");
    let b = pair(&mut w, "Desktop", "5b");
    let (pa, pb) = (places_of(&w, &a)[0].id.clone(), places_of(&w, &b)[0].id.clone());
    let launch = w.project("Spring launch");
    offer(&mut w, &launch, &[&pa, &pb], &[]);
    let thread = w.thread(Some(&launch), "Tidy");
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = thread_row(&w, &thread);
    assert_eq!(row.place.as_ref(), Some(&pa), "the project's first place: {row:?}");
    assert_eq!(w.store.fallback_places(&row).unwrap(), vec![(pb.clone(), b.clone())]);

    // The project offers only the laptop: nowhere else.
    offer(&mut w, &launch, &[&pa], &[]);
    assert!(w.store.fallback_places(&row).unwrap().is_empty());
    offer(&mut w, &launch, &[&pa, &pb], &[]);

    // A role kept to the laptop: nowhere else.
    let confined = w.role("laptop only", |role| role.may_use.places = vec![pa.clone()]);
    let mut in_role = row.clone();
    in_role.role = Some(confined);
    assert!(w.store.fallback_places(&in_role).unwrap().is_empty());
    let both = w.role("both", |role| role.may_use.places = vec![pa.clone(), pb.clone()]);
    in_role.role = Some(both);
    assert_eq!(w.store.fallback_places(&in_role).unwrap(), vec![(pb.clone(), b.clone())]);

    // Pinned, it stays.
    let mut pinned = row.clone();
    pinned.pinned_place = Some(pa.clone());
    assert!(w.store.fallback_places(&pinned).unwrap().is_empty());

    // The desktop's place switched off, or the desktop revoked: nowhere.
    w.ok(w.member(), Command::PlaceUpdate(PlaceUpdate { place: pb.clone(), name: None, kind: None, at_once: None, when_full: None, state: Some(PlaceState::Off), keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }));
    assert!(w.store.fallback_places(&row).unwrap().is_empty());
    w.ok(w.member(), Command::PlaceUpdate(PlaceUpdate { place: pb.clone(), name: None, kind: None, at_once: None, when_full: None, state: Some(PlaceState::On), keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }));
    assert_eq!(w.store.fallback_places(&row).unwrap().len(), 1);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: b.clone() }));
    assert!(w.store.fallback_places(&row).unwrap().is_empty());
}

/// Run at another place than the record put it at, the thread's row says
/// so, and the place it left has room again; never away from a pin.
#[test]
fn a_turn_run_at_a_fallback_place_moves_the_thread_there() {
    let mut w = World::new();
    let a = pair(&mut w, "Laptop", "6a");
    let b = pair(&mut w, "Desktop", "6b");
    let (pa, pb) = (places_of(&w, &a)[0].id.clone(), places_of(&w, &b)[0].id.clone());
    let launch = w.project("Spring launch");
    offer(&mut w, &launch, &[&pa, &pb], &[]);
    let thread = w.thread(Some(&launch), "Tidy");
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(&w, &thread).turn.clone().unwrap();
    let started = w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(b.clone()), harness: None, model: None, after: None, place: Some(pb.clone()), message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let row = thread_row(&w, &thread);
    assert_eq!((row.place.as_ref(), row.node.as_ref()), (Some(&pb), Some(&b)));
    let running = events_of(&started.events, EventKind::TurnRunning);
    assert_eq!(running[0].detail["place"], serde_json::json!(pb));

    // Pinned to the laptop, a start elsewhere never moves it.
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(pa.clone()) }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(&w, &thread).turn.clone().unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(b.clone()), harness: None, model: None, after: None, place: Some(pb.clone()), message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(thread_row(&w, &thread).place.as_ref(), Some(&pa));
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn room_for(w: &mut World, place: &PlaceId, at_once: u32) {
    w.ok(w.member(), Command::PlaceUpdate(PlaceUpdate { place: place.clone(), name: None, kind: None, at_once: Some(at_once), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }));
}

/// Two machines with room for one turn each, both running one, and two more
/// threads waiting: the first two threads, the waiting two, and the places.
fn two_full_machines(w: &mut World) -> ([ThreadId; 2], [ThreadId; 2], [PlaceId; 2]) {
    let a = pair(w, "Laptop", "7a");
    let b = pair(w, "Desktop", "7b");
    let (pa, pb) = (places_of(w, &a)[0].id.clone(), places_of(w, &b)[0].id.clone());
    room_for(w, &pa, 1);
    room_for(w, &pb, 1);
    let launch = w.project("Spring launch");
    offer(w, &launch, &[&pa, &pb], &[]);
    let threads: Vec<ThreadId> = (0..4).map(|n| w.thread(Some(&launch), &format!("Task {n}"))).collect();
    for thread in &threads {
        w.hub(wants(thread)).unwrap();
        w.pass(1);
    }
    let at = |n: usize| thread_row(w, &threads[n]);
    assert_eq!((at(0).place, at(1).place), (Some(pa.clone()), Some(pb.clone())));
    assert_eq!((at(2).state, at(3).state), (ThreadState::Queued, ThreadState::Queued));
    let [one, two, three, four] = <[ThreadId; 4]>::try_from(threads).unwrap();
    ([one, two], [three, four], [pa, pb])
}

/// Every machine full, what waits starts at whichever has room first: never
/// kept to the first of them, which may be the one whose machine is away.
#[test]
fn a_turn_waiting_for_full_machines_starts_at_the_first_with_room() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, last], [pa, pb]) = two_full_machines(&mut w);

    // The laptop's turn goes on. The desktop's ends: the next one runs there.
    w.hub(Command::HubTurnEnded(OnThread { thread: on_desktop })).unwrap();
    let row = thread_row(&w, &next);
    assert_eq!((row.state, row.place), (ThreadState::Running, Some(pb)));
    assert_eq!(thread_row(&w, &last).state, ThreadState::Queued, "no more than it has room for");

    w.hub(Command::HubTurnEnded(OnThread { thread: on_laptop })).unwrap();
    let row = thread_row(&w, &last);
    assert_eq!((row.state, row.place), (ThreadState::Running, Some(pa)));
}

/// One that was moved to wait for a place waits for that one alone, and one
/// waiting for a place that keeps its work waits for it too.
#[test]
fn a_turn_moved_to_wait_for_a_place_waits_for_that_one() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, last], [pa, pb]) = two_full_machines(&mut w);
    let who = Runner::Thread { thread: next.clone() };
    w.ok(w.member(), Command::QueueMove(QueueMove { who, to: Capacity::Place { place: pa.clone() } }));

    // Room on the desktop: the one behind it takes that.
    w.hub(Command::HubTurnEnded(OnThread { thread: on_desktop })).unwrap();
    assert_eq!(thread_row(&w, &next).state, ThreadState::Queued);
    assert_eq!(thread_row(&w, &last).place, Some(pb));

    w.hub(Command::HubTurnEnded(OnThread { thread: on_laptop })).unwrap();
    let row = thread_row(&w, &next);
    assert_eq!((row.state, row.place), (ThreadState::Running, Some(pa)));
}

#[test]
fn a_turn_waiting_for_a_place_that_keeps_its_work_waits_for_that_one() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, _], [pa, pb]) = two_full_machines(&mut w);
    w.ok(w.member(), Command::PlaceUpdate(PlaceUpdate { place: pa.clone(), name: None, kind: None, at_once: None, when_full: Some(WhenFull::Queue), state: None, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }));

    w.hub(Command::HubTurnEnded(OnThread { thread: on_desktop })).unwrap();
    assert_eq!(thread_row(&w, &next).state, ThreadState::Queued, "not at {pb}");

    w.hub(Command::HubTurnEnded(OnThread { thread: on_laptop })).unwrap();
    let row = thread_row(&w, &next);
    assert_eq!((row.state, row.place), (ThreadState::Running, Some(pa)));
}

/// Machines it may run at but for their room are told apart from none.
#[test]
fn the_places_a_thread_may_fall_back_to_say_which_are_full() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], _, [_, pb]) = two_full_machines(&mut w);
    let row = thread_row(&w, &on_laptop);
    let desktop = thread_row(&w, &on_desktop).place.and_then(|place| place_row(&w, &place)).and_then(|place| place.node).unwrap();
    let there = vec![(pb, desktop)];
    let found = w.store.fallbacks(&row).unwrap();
    assert_eq!((found.room, found.full), (vec![], there));
}

fn stranded(w: &World, thread: &ThreadId, places: &[&PlaceId]) -> Command {
    let row = thread_row(w, thread);
    Command::HubTurnStranded(TurnStranded { thread: thread.clone(), turn: row.turn.unwrap(), place: row.place.unwrap(), places: places.iter().map(|place| (*place).clone()).collect() })
}

fn entry(w: &World, thread: &ThreadId) -> Option<QueueEntry> {
    w.store.find::<QueueEntry>(&Runner::Thread { thread: thread.clone() }.key()).unwrap()
}

fn ends(w: &mut World, thread: &ThreadId) {
    w.pass(1);
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// The laptop is away and the desktop never short of work, more coming all
/// the while: what is let in at the laptop runs on the desktop in the order
/// it came, never passed by what came after it.
#[test]
fn a_turn_let_in_at_a_machine_away_is_never_passed_by_newer_work() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, last], [pa, pb]) = two_full_machines(&mut w);
    let launch = thread_row(&w, &next).project;
    let mut came = vec![on_laptop.clone(), next, last];
    let (mut at_laptop, mut at_desktop) = (on_laptop, on_desktop);
    for round in 0..20 {
        w.hub(stranded(&w, &at_laptop, &[&pb])).unwrap();
        assert_eq!(thread_row(&w, &at_laptop).state, ThreadState::Running, "it is let in still");
        let newer = w.thread(launch.as_ref(), &format!("Newer {round}"));
        w.hub(wants(&newer)).unwrap();
        came.push(newer);

        ends(&mut w, &at_desktop);
        let first = came.remove(0);
        assert_eq!(at_laptop, first, "round {round}");
        let row = thread_row(&w, &first);
        assert_eq!((row.state, row.place), (ThreadState::Running, Some(pb.clone())), "round {round}: the oldest runs next");
        assert_eq!(entry(&w, &first), None);
        // The room it left at the laptop goes to the next in line.
        assert_eq!(thread_row(&w, &came[0]).place, Some(pa.clone()), "round {round}");
        (at_laptop, at_desktop) = (came[0].clone(), first);
    }
}

/// A person's turn, or one said to run next, let in at a machine that is
/// away is as urgent as it was: older work a person does not wait on never
/// goes first.
#[test]
fn an_urgent_turn_let_in_at_a_machine_away_stays_urgent() {
    for run_next in [false, true] {
        let mut w = World::new();
        let ([on_laptop, on_desktop], [older, oldest_but_one], [pa, pb]) = two_full_machines(&mut w);
        let launch = thread_row(&w, &older).project;
        let urgent = w.thread(launch.as_ref(), "Urgent");
        w.hub(Command::HubTurnWanted(TurnWanted { thread: urgent.clone(), person_waiting: !run_next, move_up_only_if_queued: false })).unwrap();
        if run_next {
            w.ok(w.member(), Command::QueueRunNext(OnQueued { who: Runner::Thread { thread: urgent.clone() } }));
        }
        let before = entry(&w, &urgent).unwrap();
        ends(&mut w, &on_laptop);
        assert_eq!(thread_row(&w, &urgent).place, Some(pa), "the most urgent is let in first");
        w.pass(1);
        w.hub(stranded(&w, &urgent, &[&pb])).unwrap();
        let again = entry(&w, &urgent).unwrap();
        assert_eq!((again.entered_at, again.person_waiting, again.run_next), (before.entered_at, before.person_waiting, before.run_next), "as it stood");
        assert!(again.why.as_deref().is_some_and(|why| why.contains("its machine is away") && why.contains("Desktop")), "{:?}", again.why);

        ends(&mut w, &on_desktop);
        assert_eq!(thread_row(&w, &urgent).place, Some(pb), "run next {run_next}");
        assert!([older, oldest_but_one].iter().all(|thread| thread_row(&w, thread).place != thread_row(&w, &urgent).place));
    }
}

/// Room that came before the hub said a turn found none is taken at once,
/// and what the hub says of a turn moved or over since changes nothing.
#[test]
fn a_turn_said_to_be_stranded_takes_room_that_came_meanwhile() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], _, [_, pb]) = two_full_machines(&mut w);
    let late = stranded(&w, &on_laptop, &[&pb]);
    room_for(&mut w, &pb, 4);
    assert_eq!(w.hub(late.clone()).unwrap().output, Output::Done);
    assert_eq!((thread_row(&w, &on_laptop).place, entry(&w, &on_laptop)), (Some(pb.clone()), None));
    assert!(matches!(w.hub(late.clone()).unwrap().output, Output::Skipped { .. }), "at another place now");
    ends(&mut w, &on_laptop);
    assert!(matches!(w.hub(late).unwrap().output, Output::Skipped { .. }), "over");
    assert_eq!(thread_row(&w, &on_desktop).place, Some(pb));
}

/// A place never runs more than it may because two turns found its last
/// room: the one told of second is refused, nothing of it written.
#[test]
fn a_turn_is_never_moved_to_a_place_that_filled_up_meanwhile() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], _, [pa, pb]) = two_full_machines(&mut w);
    let desktop = place_row(&w, &pb).unwrap().node;
    let turn = thread_row(&w, &on_laptop).turn.unwrap();
    let start = Command::HubTurnStarted(TurnStart { thread: on_laptop.clone(), turn, node: desktop, harness: None, model: None, after: None, place: Some(pb.clone()), message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false });
    let refused = w.hub(start.clone()).unwrap_err();
    assert!(matches!(&refused, Rejected::Full { capacity: Capacity::Place { place }, .. } if *place == pb), "{refused:?}");
    let row = thread_row(&w, &on_laptop);
    assert_eq!((row.state, row.place, row.node), (ThreadState::Running, Some(pa), None));

    // With room there, it moves.
    room_for(&mut w, &pb, 4);
    w.hub(start).unwrap();
    assert_eq!(thread_row(&w, &on_laptop).place, Some(pb));
    assert_eq!(thread_row(&w, &on_desktop).state, ThreadState::Running);
}

fn say(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(serde_json::from_value(serde_json::json!({ "thread": thread, "text": text })).unwrap()));
}

/// Taken out of the queue, a turn let in at a machine that is away ends, and
/// what it was to take stays queued and rests, as for a turn still waiting
/// to be let in. The room it held goes to the next, and it is moved to wait
/// for no one place.
#[test]
fn a_stranded_turn_taken_out_of_the_queue_keeps_its_message() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, last], [pa, pb]) = two_full_machines(&mut w);
    say(&mut w, &on_laptop, "Water the plants");
    say(&mut w, &last, "Feed the cat");
    w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    let who = |thread: &ThreadId| Runner::Thread { thread: thread.clone() };
    let refused = w.refused(w.member(), Command::QueueMove(QueueMove { who: who(&on_laptop), to: Capacity::Place { place: pa.clone() } })).to_string();
    assert!(refused.contains("queue_cancel") && !refused.contains("pin"), "{refused}");

    w.pass(1);
    let turn = thread_row(&w, &on_laptop).turn;
    let cancelled = w.ok(w.member(), Command::QueueCancel(OnQueued { who: who(&on_laptop) }));
    assert!(events_of(&cancelled.events, EventKind::ThreadInterruptAsked).is_empty(), "its message is not stopped with it");
    let over = events_of(&cancelled.events, EventKind::TurnEnded);
    assert_eq!((over.len(), &over[0].detail["how"], &over[0].detail["turn"]), (1, &serde_json::json!("interrupted"), &serde_json::json!(turn)));
    assert_eq!(entry(&w, &on_laptop), None);
    // As one still waiting to be let in is left.
    w.ok(w.member(), Command::QueueCancel(OnQueued { who: who(&last) }));
    for (thread, text) in [(&on_laptop, "Water the plants"), (&last, "Feed the cat")] {
        let row = thread_row(&w, thread);
        assert_eq!((row.state, row.turn, row.wait_cancelled_at.is_some()), (ThreadState::Asleep, None, true), "{text}");
        assert_eq!(row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), [text]);
    }
    assert_eq!(thread_row(&w, &next).place.as_ref(), Some(&pa), "the room it held is the next one's");

    // Room at the desktop is nothing to it while it rests. Asked for again,
    // it is as any thread whose last turn is over: kept to the place that
    // turn was let in at, it runs there once there is room.
    ends(&mut w, &on_desktop);
    assert_eq!(thread_row(&w, &on_laptop).state, ThreadState::Asleep);
    w.hub(wants(&on_laptop)).unwrap();
    let again = entry(&w, &on_laptop).unwrap();
    assert_eq!((again.waits_for, again.stranded.is_empty()), (Capacity::Place { place: pa.clone() }, true));
    ends(&mut w, &next);
    let row = thread_row(&w, &on_laptop);
    assert_eq!((row.state, row.place), (ThreadState::Running, Some(pa)));
}

/// A stranded turn's place in the queue goes with the turn, whatever ends
/// it, and its next turn waits as any does.
#[test]
fn a_stranded_turns_wait_goes_with_its_turn() {
    let mut w = World::new();
    let ([on_laptop, _], _, [_, pb]) = two_full_machines(&mut w);
    w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    ends(&mut w, &on_laptop);
    assert_eq!(entry(&w, &on_laptop), None);
    w.hub(wants(&on_laptop)).unwrap();
    assert_eq!(thread_row(&w, &on_laptop).state, ThreadState::Queued);
    assert!(entry(&w, &on_laptop).unwrap().stranded.is_empty());
}

/// Sent to a cloud sandbox while it waits for a machine's room, and no more
/// sandboxes may be awake: it waits for a sandbox's room alone, as long in
/// line as it was, never given a machine's, and the room it had is free.
#[test]
fn a_stranded_turn_sent_to_a_cloud_sandbox_waits_for_a_sandboxs_room_alone() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, last], [pa, pb]) = two_full_machines(&mut w);
    w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    let entered_at = entry(&w, &on_laptop).unwrap().entered_at;
    let capabilities = SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() };
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/cloud".into(), name: Some("Cloud".into()), credential: None, fields: Some(SandboxFields::default()), capabilities: Some(capabilities), key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let cloud = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let target: ExecTarget = serde_json::from_value(serde_json::json!(format!("sandbox:{cloud}"))).unwrap();
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: on_laptop.clone(), target: Some(target), continue_with: None }));

    let turn = thread_row(&w, &on_laptop).turn.unwrap();
    let waits = Command::HubTurnSandboxWait(TurnSandboxWait { thread: on_laptop.clone(), turn: turn.clone(), provider: Some(cloud.clone()) });
    let waits_for = Capacity::Sandbox { provider: Some(cloud) };
    assert_eq!(w.hub(waits).unwrap().output, Output::Queued { who: Runner::Thread { thread: on_laptop.clone() }, waits_for: waits_for.clone(), turn: Some(turn) });
    let waiting = entry(&w, &on_laptop).unwrap();
    assert_eq!((waiting.waits_for, waiting.stranded.is_empty(), waiting.entered_at), (waits_for, true, entered_at));
    assert_eq!(thread_row(&w, &next).place, Some(pa), "the laptop's room is another's");

    ends(&mut w, &on_desktop);
    assert_eq!(thread_row(&w, &last).place, Some(pb));
    assert_eq!(thread_row(&w, &on_laptop).state, ThreadState::Queued, "a machine's room is not what it waits for");
}

/// Said to be stranded again with nothing changed, nothing is written.
#[test]
fn a_turn_said_to_be_stranded_again_changes_nothing() {
    let mut w = World::new();
    let ([on_laptop, _], _, [_, pb]) = two_full_machines(&mut w);
    w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    let before = entry(&w, &on_laptop);
    w.pass(1);
    let again = w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    assert_eq!((again.output, again.events.len()), (Output::Done, 0));
    assert_eq!(entry(&w, &on_laptop), before);
}

/// Its machine is back just as the queue gave it room elsewhere, and its
/// room there went to the next: it is never put back over it.
#[test]
fn a_turn_given_room_elsewhere_never_goes_back_over_its_machines_room() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, _], [pa, pb]) = two_full_machines(&mut w);
    w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    ends(&mut w, &on_desktop);
    assert_eq!((thread_row(&w, &on_laptop).place, thread_row(&w, &next).place), (Some(pb.clone()), Some(pa.clone())));

    let laptop = place_row(&w, &pa).unwrap().node;
    let turn = thread_row(&w, &on_laptop).turn.unwrap();
    let back = |message: Option<&str>| Command::HubTurnStarted(TurnStart { thread: on_laptop.clone(), turn: turn.clone(), node: laptop.clone(), harness: None, model: None, after: None, place: None, message: message.map(str::to_owned), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false });
    let refused = w.hub(back(Some("m-1"))).unwrap_err();
    assert!(matches!(&refused, Rejected::Full { capacity: Capacity::Place { place }, .. } if *place == pa), "{refused:?}");
    let row = thread_row(&w, &on_laptop);
    assert_eq!((row.state, row.place, row.node), (ThreadState::Running, Some(pb), None), "it keeps the room it was given");

    // With room there, it may.
    room_for(&mut w, &pa, 3);
    w.hub(back(Some("m-1"))).unwrap();
    let row = thread_row(&w, &on_laptop);
    assert_eq!((row.place, row.node), (Some(pa), laptop));
}

/// A turn its machine began by itself, let in elsewhere, runs there already:
/// told of with no message, where it runs is written whatever room is left.
#[test]
fn a_turn_its_machine_began_is_never_refused_for_that_machines_room() {
    let mut w = World::new();
    let ([on_laptop, on_desktop], [next, _], [pa, pb]) = two_full_machines(&mut w);
    w.hub(stranded(&w, &on_laptop, &[&pb])).unwrap();
    ends(&mut w, &on_desktop);
    assert_eq!((thread_row(&w, &on_laptop).place, thread_row(&w, &next).place), (Some(pb), Some(pa.clone())));

    let laptop = place_row(&w, &pa).unwrap().node;
    let turn = thread_row(&w, &on_laptop).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: on_laptop.clone(), turn, node: laptop.clone(), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let row = thread_row(&w, &on_laptop);
    assert_eq!((row.state, row.place, row.node), (ThreadState::Running, Some(pa), laptop));
}

/// A place switched off, or whose machine is paused, keeps no work waiting
/// for it alone, though its work waits for it when it is full.
#[test]
fn a_turn_never_waits_only_for_a_place_that_takes_no_work() {
    for paused in [false, true] {
        let mut w = World::new();
        let ([_, on_desktop], [next, _], [pa, pb]) = two_full_machines(&mut w);
        let off = (!paused).then_some(PlaceState::Off);
        w.ok(w.member(), Command::PlaceUpdate(PlaceUpdate { place: pa.clone(), name: None, kind: None, at_once: None, when_full: Some(WhenFull::Queue), state: off, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }));
        if paused {
            let laptop = place_row(&w, &pa).unwrap().node.unwrap();
            w.ok(w.member(), Command::NodePause(OnNode { node: laptop }));
        }
        ends(&mut w, &on_desktop);
        let row = thread_row(&w, &next);
        assert_eq!((row.state, row.place), (ThreadState::Running, Some(pb)), "paused {paused}");
    }
}
