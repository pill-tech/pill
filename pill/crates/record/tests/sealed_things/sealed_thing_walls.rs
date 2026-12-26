//! Thing walls (`security/thing-walls`): a thing (an issue, a pull request,
//! a branch) has one row per key on each side of a sealed compartment's
//! wall. Work on one wall finds, writes, links, reports and is woken by its
//! own wall's row alone; an id of another wall's row reads as one that is
//! not there, word for word. Work that straddles a wall keeps no things. A
//! rewall pass puts each link on the row of its item's wall when walls
//! change, and once on upgrade; the readers never rest on it.
//!
//! Run with `cargo test -p pill-record --test sealed_things sealed_thing_walls::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;
use serde_json::{json, Value};

const GHOST: &str = "01JD0000000000000000000000";
const KEY: &str = "git.example/vault/pull/7";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn ghost<T: std::str::FromStr>(prefix: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}_{GHOST}").parse().expect("a well-formed id")
}

struct Walls {
    /// Sealed in one compartment.
    a: CompartmentId,
    client_a: ProjectId,
    client_b: ProjectId,
    /// Sealed in another.
    c: CompartmentId,
    client_c: ProjectId,
    /// Open.
    launch: ProjectId,
    office: ProjectId,
}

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
    Walls { a, client_a, client_b, c, client_c, launch, office }
}

fn world() -> (World, Walls) {
    let mut w = World::new();
    let walls = walls(&mut w);
    (w, walls)
}

/// `thing.upsert` as `by`, with more fields in `more`.
fn upsert(w: &mut World, by: Actor, key: &str, more: Value) -> ThingId {
    let mut args = json!({ "key": key, "kind": "pull_request", "source": "git" });
    for (field, value) in more.as_object().cloned().unwrap_or_default() {
        args[field] = value;
    }
    made(&w.ok(by, command("thing.upsert", args)))
}

/// `thing.upsert` as the member.
fn member_upsert(w: &mut World, key: &str, more: Value) -> ThingId {
    let member = w.member();
    upsert(w, member, key, more)
}

fn thing(w: &World, id: &ThingId) -> Thing {
    w.store.find::<Thing>(id.as_str()).unwrap().unwrap_or_else(|| panic!("{id} is not in the record"))
}

fn things_of_key(w: &World, key: &str) -> Vec<Thing> {
    let mut rows: Vec<Thing> = w.store.all::<Thing>().unwrap().into_iter().filter(|t| t.key == key).collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    rows
}

fn links(w: &World, item: &ItemId) -> Vec<ThingId> {
    let mut things: Vec<ThingId> = w.store.all::<ItemThing>().unwrap().into_iter().filter(|l| &l.item == item).map(|l| l.thing).collect();
    things.sort();
    things
}

/// An item in `project` about `key`, closing on `closes_on`, filed by the member.
fn item_in(w: &mut World, project: &ProjectId, title: &str, key: &str, closes_on: ClosesOn) -> ItemId {
    let outcome = w.outcome(project, "The work");
    let mut file = item_under(&outcome, title);
    file.things = vec![about(key)];
    file.closes_on = closes_on;
    w.file(w.member(), file).0
}

/// An item owed by `thread`, under no outcome, about `key`.
fn owed_by(thread: &ThreadId, title: &str, key: Option<&str>) -> ItemFile {
    let mut file = item_under(&ghost("out"), title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    file.things = key.map(|k| vec![about(k)]).unwrap_or_default();
    file
}

fn check(name: &str) -> ClosesOn {
    ClosesOn::Check { name: name.into(), version: None }
}

fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// Two refusals read the same, word for word, once each id is set aside,
/// and both are about no row of `kind`.
fn read_alike(kind: RowKind, kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    let row = |refused: &Rejected| match refused {
        Rejected::NotFound { row } => row.clone(),
        other => panic!("{what}: refused as {other:?}, not as nothing"),
    };
    let (kept_row, missing_row) = (row(kept), row(missing));
    assert_eq!(kept_row.kind, kind, "{what}: {kept:?}");
    assert_eq!(missing_row.kind, kind, "{what}: {missing:?}");
    assert_eq!(kept_row.id, kept_id, "{what}: {kept_row:?}");
    assert_eq!(missing_row.id, missing_id, "{what}: {missing_row:?}");
    assert_eq!(
        format!("{kept} | {kept:?} | {}", serde_json::to_string(kept).unwrap()).replace(kept_id, "<id>"),
        format!("{missing} | {missing:?} | {}", serde_json::to_string(missing).unwrap()).replace(missing_id, "<id>"),
        "{what}: another wall's row and a missing one read apart"
    );
}

fn said(applied: &Applied) -> String {
    serde_json::to_string(&(&applied.events, &applied.output)).unwrap()
}

// ------------------------------------------------------------------ R1

/// Each wall finds and writes its own row of a key: distinct ids, and no
/// title, address, state or version crosses. The member picks a wall with
/// `project`; a walled caller's own project names its own wall.
#[test]
fn each_wall_keeps_its_own_row_of_a_key() {
    let (mut w, Walls { a, c, client_a, client_b, client_c, launch, .. }) = world();
    let sealed = member_upsert(&mut w, KEY, json!({ "project": client_a, "title": "Rotate the vault keys", "url": "https://git.example/vault/pull/7", "state": "open", "version": "s1" }));
    let worker = w.thread(Some(&launch), "Print quotes");
    let open_said = w.ok(World::agent(&worker), command("thing.upsert", json!({ "key": KEY, "title": "Posters", "version": "o1" })));
    let open: ThingId = made(&open_said);
    assert_ne!(open, sealed, "an open thread found the sealed row");
    assert!(!said(&open_said).contains(sealed.as_str()), "the answer or its events name the sealed row");

    let row = thing(&w, &sealed);
    assert_eq!((row.title.as_str(), row.url.as_deref(), row.state.as_deref(), row.version.as_deref()), ("Rotate the vault keys", Some("https://git.example/vault/pull/7"), Some("open"), Some("s1")));
    assert_eq!(row.wall, Some(a.clone()));
    let row = thing(&w, &open);
    assert_eq!((row.title.as_str(), row.url.as_deref(), row.version.as_deref(), row.wall.as_ref()), ("Posters", None, Some("o1"), None), "nothing of the sealed row came in");

    // Every caller on a wall finds that wall's row, and only it.
    let home = w.thread(None, "Setting up");
    let neighbour = w.thread(Some(&client_b), "Client B notes");
    let other = w.thread(Some(&client_c), "Client C notes");
    assert_eq!(upsert(&mut w, World::agent(&home), KEY, json!({ "title": "Home words" })), open);
    assert_eq!(member_upsert(&mut w, KEY, json!({})), open, "the member's row with no project is the open one");
    assert_eq!(upsert(&mut w, World::agent(&neighbour), KEY, json!({ "title": "Vault keys, again" })), sealed);
    assert_eq!(upsert(&mut w, World::agent(&neighbour), KEY, json!({ "project": client_a })), sealed, "its own wall's project");
    let third = upsert(&mut w, World::agent(&other), KEY, json!({ "title": "Deck" }));
    assert!(third != open && third != sealed);
    assert_eq!(thing(&w, &third).wall, Some(c.clone()));
    assert_eq!(member_upsert(&mut w, KEY, json!({ "project": client_c })), third, "the member picks a wall by project");
    assert_eq!(member_upsert(&mut w, KEY, json!({ "project": launch })), open, "an open project's wall is the open one");

    assert_eq!(thing(&w, &open).title, "Home words", "open work wrote the open row");
    assert_eq!(thing(&w, &sealed).title, "Vault keys, again", "the compartment wrote its own row");
    assert_eq!(thing(&w, &third).title, "Deck");
    assert_eq!(things_of_key(&w, KEY).len(), 3, "one row per wall");

    // Filing finds the new item's wall's row, and makes one there if none.
    let in_a = item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Manual);
    let in_open = item_in(&mut w, &launch, "Ship the posters", KEY, ClosesOn::Manual);
    assert_eq!(links(&w, &in_a), vec![sealed.clone()]);
    assert_eq!(links(&w, &in_open), vec![open.clone()]);
    let fresh = item_in(&mut w, &client_b, "Ship the brief", "git.example/vault/pull/8", ClosesOn::Manual);
    let made_there = links(&w, &fresh);
    assert_eq!(thing(&w, &made_there[0]).wall, Some(a));
}

/// A thread or routine names only a project on its own wall: another
/// wall's reads as a project that is not there.
#[test]
fn a_walled_caller_naming_another_walls_project_reads_it_as_missing() {
    let (mut w, Walls { client_a, client_c, launch, .. }) = world();
    let no_project: ProjectId = ghost("prj");
    let sealed = w.thread(Some(&client_a), "Client work");
    let worker = w.thread(Some(&launch), "Print quotes");
    for (who, by, across) in [("sealed", &sealed, &launch), ("sealed", &sealed, &client_c), ("open", &worker, &client_a)] {
        let refused = w.refused(World::agent(by), command("thing.upsert", json!({ "key": KEY, "project": across })));
        let missing = w.refused(World::agent(by), command("thing.upsert", json!({ "key": KEY, "project": no_project })));
        read_alike(RowKind::Project, &refused, across.as_str(), &missing, no_project.as_str(), &format!("{who} naming {across}"));
    }
    assert!(things_of_key(&w, KEY).is_empty(), "nothing was written");
}

/// Work that straddles a wall keeps no things: it upserts none, and an
/// item it owes names none.
#[test]
fn straddling_work_keeps_no_things() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let root = w.thread(Some(&client_a), "Client work");
    let straddler = helper_of(&mut w, &root, Some(&launch), "Straddles");
    match w.refused(World::agent(&straddler), command("thing.upsert", json!({ "key": KEY }))) {
        Rejected::NotAllowed { .. } => {}
        other => panic!("refused as {other:?}"),
    }
    match w.refused(w.member(), Command::ItemFile(owed_by(&straddler, "Ship it", Some(KEY)))) {
        Rejected::NotAllowed { .. } => {}
        other => panic!("refused as {other:?}"),
    }
    assert!(things_of_key(&w, KEY).is_empty(), "nothing was written");
    // With no things, it is filed as before.
    w.file(w.member(), owed_by(&straddler, "Ship it", None));
}

// ------------------------------------------------------------------ R2

/// A new version from outside never front-runs the compartment's own: the
/// later in-wall report still reopens its items, and the version a check
/// is wanted for is the wall's own.
#[test]
fn an_outsiders_version_never_front_runs_the_walls_own() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let sealed_item = item_in(&mut w, &client_a, "Pass the filing check", KEY, check("ci"));
    let sealed = links(&w, &sealed_item)[0].clone();
    // The item's own project reports: another project of the compartment
    // changes none of its items (`itm_01M9N3DSBBERDH58M34RZKF6H9`).
    let inside = w.thread(Some(&client_a), "Client A notes");
    w.ok(World::agent(&inside), command("thing.report", json!({ "thing": sealed, "version": "1", "check": { "name": "ci", "passed": true } })));
    assert_eq!(w.item(&sealed_item).state, ItemState::Closed);

    // The outsider bumps "its" version to 2 first.
    let worker = w.thread(Some(&launch), "Print quotes");
    let open = upsert(&mut w, World::agent(&worker), KEY, json!({ "version": "2" }));
    assert_ne!(open, sealed);
    assert_eq!(thing(&w, &sealed).version.as_deref(), Some("1"));
    assert_eq!(w.item(&sealed_item).state, ItemState::Closed);
    // The compartment's own report of 2 is still a new version.
    let bumped = w.ok(World::agent(&inside), command("thing.upsert", json!({ "key": KEY, "version": "2" })));
    let reported = events_of(&bumped.events, EventKind::ThingReported);
    assert_eq!(reported.len(), 1, "{:?}", bumped.events);
    assert_eq!(reported[0].detail["version_changed"], true);
    assert_eq!(w.item(&sealed_item).state, ItemState::Open, "the in-wall report reopened it");

    // A check closes on the wall's own version, whatever the open row says.
    w.ok(World::agent(&worker), command("thing.report", json!({ "thing": open, "version": "3" })));
    let pass = |version: &str| command("thing.report", json!({ "thing": sealed, "check": { "name": "ci", "passed": true, "version": version } }));
    w.ok(World::agent(&inside), pass("3"));
    assert_eq!(w.item(&sealed_item).state, ItemState::Open, "a check made for the open row's version closed it");
    w.ok(World::agent(&inside), pass("2"));
    assert_eq!(w.item(&sealed_item).state, ItemState::Closed, "a check made for its own wall's version closes it");
}

// ------------------------------------------------------------------ R3

/// A command naming a thing by id.
type Naming = Box<dyn Fn(&ThingId) -> Command>;

/// Every input naming another wall's row by id is refused as an id that is
/// not there, byte for byte: `thing.report`, `thing.link`, an ask part's
/// `on.thing` (raised and edited) and a check proof's `thing`; both ways.
/// Each thread names its own project's item (a Home thread an open one),
/// so `item.close` reaches the proof's thing rather than stopping at the
/// project.
#[test]
fn another_walls_thing_id_reads_as_missing_everywhere() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let no_thing: ThingId = ghost("thg");
    let sealed_item = item_in(&mut w, &client_a, "Pass the filing check", KEY, check("ci"));
    let open_item = item_in(&mut w, &launch, "Pass the poster check", KEY, check("ci"));
    let sealed = links(&w, &sealed_item)[0].clone();
    let open = links(&w, &open_item)[0].clone();
    assert_ne!(sealed, open);
    let inside = w.thread(Some(&client_a), "Client A notes");
    let outside = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let own_item = |by: &ThreadId| if by == &inside { sealed_item.clone() } else { open_item.clone() };

    for (who, by, across) in [("open", &outside, &sealed), ("home", &home, &sealed), ("sealed", &inside, &open)] {
        let before = (thing(&w, across), w.item(&sealed_item), w.item(&open_item));
        let pairs: Vec<(&str, Naming)> = vec![
            ("thing.report", Box::new(|t: &ThingId| command("thing.report", json!({ "thing": t, "event": "merged", "version": "9" })))),
            ("thing.link", {
                let item = own_item(by);
                Box::new(move |t: &ThingId| command("thing.link", json!({ "item": item, "thing": t, "relation": "about" })))
            }),
            ("item.close", {
                let item = own_item(by);
                Box::new(move |t: &ThingId| command("item.close", json!({ "item": item, "proof": { "kind": "check", "name": "ci", "thing": t }, "version": "1" })))
            }),
            ("ask.raise", {
                let by = by.clone();
                Box::new(move |t: &ThingId| question(&by, Some(t)))
            }),
        ];
        for (name, make) in &pairs {
            let refused = w.refused(World::agent(by), make(across));
            let missing = w.refused(World::agent(by), make(&no_thing));
            read_alike(RowKind::Thing, &refused, across.as_str(), &missing, no_thing.as_str(), &format!("{who}: {name}"));
        }
        assert_eq!((thing(&w, across), w.item(&sealed_item), w.item(&open_item)), before, "{who}: something changed");
    }

    // An ask updated to name another wall's row reads the same way.
    let ask: AskId = made(&w.ok(World::agent(&outside), question(&outside, None)));
    let update = |t: &ThingId| {
        let mut part = PartKind::Text.example();
        part["id"] = "p2".into();
        part["on"] = json!({ "thing": t });
        command("ask.update", json!({ "ask": ask, "reason": "One more thing to say.", "add_parts": [part] }))
    };
    let refused = w.refused(World::agent(&outside), update(&sealed));
    let missing = w.refused(World::agent(&outside), update(&no_thing));
    read_alike(RowKind::Thing, &refused, sealed.as_str(), &missing, no_thing.as_str(), "ask.update");

    // The member reaches every wall, but links a row only to an item of
    // its own wall: across, it reads as a row that is not there.
    let refused = w.refused(w.member(), command("thing.link", json!({ "item": open_item, "thing": sealed })));
    let missing = w.refused(w.member(), command("thing.link", json!({ "item": open_item, "thing": no_thing })));
    read_alike(RowKind::Thing, &refused, sealed.as_str(), &missing, no_thing.as_str(), "member: thing.link across");

    // Controls: each side still uses its own row.
    w.ok(World::agent(&inside), command("thing.report", json!({ "thing": sealed, "event": "merged" })));
    w.ok(World::agent(&outside), command("thing.report", json!({ "thing": open, "event": "merged" })));
    w.ok(World::agent(&inside), question(&inside, Some(&sealed)));
    w.ok(World::agent(&outside), question(&outside, Some(&open)));
}

/// An ask a thread raises, its one part on `thing` when given.
fn question(thread: &ThreadId, thing: Option<&ThingId>) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    if let Some(thing) = thing {
        part["on"] = json!({ "thing": thing });
    }
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Which venue for the launch?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

// --------------------------------------------------------- wakes and waits

fn wake_on(thread: &ThreadId, event: &str) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: None, event: Some(event.into()) })
}

fn wake_row(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().expect("the wake is there")
}

fn woken(w: &World, thread: &ThreadId) -> Vec<QueuedMessage> {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.into_iter().filter(|m| m.id.starts_with("wake:")).collect()
}

fn waits_open(w: &World, item: &ItemId, event: &str) -> bool {
    w.item(item).open_waits().any(|wait| matches!(&wait.on, WaitOn::Event { pattern } if pattern == event))
}

/// An event on a thing wakes threads and items, and resolves waits, on the
/// thing's wall alone, either way; what a thread is told names only its
/// own wall's thing. On the wall, another project's report (one in the
/// same sealed compartment) wakes and resolves none of them
/// (`itm_01M9P2HPGC5ATWV60FP23B3X3N`); the project's own does.
#[test]
fn event_wakes_and_waits_stay_on_their_wall() {
    let (mut w, Walls { client_a, client_b, launch, .. }) = world();
    let inside = w.thread(Some(&client_a), "Client work");
    let outside = w.thread(Some(&launch), "Print quotes");
    let reporter_in = w.thread(Some(&client_b), "Client B notes");
    let sealed = member_upsert(&mut w, KEY, json!({ "project": client_a, "title": "Rotate the vault keys" }));
    let open = upsert(&mut w, World::agent(&outside), KEY, json!({ "title": "Print the posters" }));
    let sealed_item = item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Manual);
    let open_item = item_in(&mut w, &launch, "Ship the posters", KEY, ClosesOn::Manual);
    for item in [&sealed_item, &open_item] {
        w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: "ci.passed".into() }, why: "Goes on once ci passes.".into(), stuck_after: None }));
    }
    let item_wake = |item: &ItemId| Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: None, event: Some("ci.passed".into()) });
    let in_wake: WakeId = made(&w.ok(World::agent(&inside), wake_on(&inside, "ci.passed")));
    let out_wake: WakeId = made(&w.ok(World::agent(&outside), wake_on(&outside, "ci.passed")));
    let in_item_wake: WakeId = made(&w.ok(w.member(), item_wake(&sealed_item)));
    let out_item_wake: WakeId = made(&w.ok(w.member(), item_wake(&open_item)));

    // Open work reports: only the open side answers.
    let arrived = w.ok(World::agent(&outside), command("thing.report", json!({ "thing": open, "event": "ci.passed" })));
    assert_eq!(wake_row(&w, &out_wake).state, WakeState::Fired);
    assert_eq!(wake_row(&w, &out_item_wake).state, WakeState::Fired);
    assert_eq!(wake_row(&w, &in_wake).state, WakeState::Pending, "an open report woke a sealed thread");
    assert_eq!(wake_row(&w, &in_item_wake).state, WakeState::Pending, "an open report woke a sealed item");
    assert!(!waits_open(&w, &open_item, "ci.passed"));
    assert!(waits_open(&w, &sealed_item, "ci.passed"), "an open report resolved a sealed item's wait");
    assert!(woken(&w, &inside).is_empty());
    assert!(!said(&arrived).contains(inside.as_str()) && !said(&arrived).contains(sealed_item.as_str()), "an open report's events name sealed work");
    let told = woken(&w, &outside);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].text, format!("Your wake {out_wake} fired: the event `ci.passed` arrived on `Print the posters` ({open})."));

    // Another project in the compartment reports on the same row: nothing
    // of Client A's answers, and nothing across the wall either.
    let out_again: WakeId = made(&w.ok(World::agent(&outside), wake_on(&outside, "ci.passed")));
    w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: open_item.clone() }, on: WaitOn::Event { pattern: "ci.passed".into() }, why: "Again.".into(), stuck_after: None }));
    let next_door = w.ok(World::agent(&reporter_in), command("thing.report", json!({ "thing": sealed, "event": "ci.passed" })));
    assert_eq!(wake_row(&w, &in_wake).state, WakeState::Pending, "another project's report woke Client A's thread");
    assert_eq!(wake_row(&w, &in_item_wake).state, WakeState::Pending, "another project's report woke Client A's item");
    assert!(waits_open(&w, &sealed_item, "ci.passed"), "another project's report resolved Client A's wait");
    assert_eq!(wake_row(&w, &out_again).state, WakeState::Pending, "a sealed report woke an open thread");
    assert!(woken(&w, &inside).is_empty(), "Client A's thread was told another project's report");
    assert!(events_of(&next_door.events, EventKind::WakeFired).is_empty() && events_of(&next_door.events, EventKind::ItemWaitResolved).is_empty());

    // Client A's own thread reports: only the sealed side answers, and is
    // told its own thing.
    let arrived = w.ok(World::agent(&inside), command("thing.report", json!({ "thing": sealed, "event": "ci.passed" })));
    assert_eq!(wake_row(&w, &in_wake).state, WakeState::Fired);
    assert_eq!(wake_row(&w, &in_item_wake).state, WakeState::Fired);
    assert_eq!(wake_row(&w, &out_again).state, WakeState::Pending, "a sealed report woke an open thread");
    assert!(!waits_open(&w, &sealed_item, "ci.passed"));
    assert!(waits_open(&w, &open_item, "ci.passed"), "a sealed report resolved an open item's wait");
    let told = woken(&w, &inside);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].text, format!("Your wake {in_wake} fired: the event `ci.passed` arrived on `Rotate the vault keys` ({sealed})."));
    for message in woken(&w, &outside) {
        assert!(!message.text.contains("Rotate the vault keys") && !message.text.contains(sealed.as_str()), "{}", message.text);
    }
    assert!(!said(&arrived).contains(outside.as_str()) && !said(&arrived).contains(open_item.as_str()), "a sealed report's events name open work");

    // The member reports on the sealed row: still the sealed side alone.
    let arrived = w.ok(w.member(), command("thing.report", json!({ "thing": sealed, "event": "ci.passed" })));
    assert_eq!(wake_row(&w, &out_again).state, WakeState::Pending, "the member's sealed report woke an open thread");
    assert!(waits_open(&w, &open_item, "ci.passed"));
    assert!(!said(&arrived).contains(outside.as_str()));
}

/// A straddling thread's wake is never fired by a report on either side,
/// and so never told either side's thing.
#[test]
fn a_straddling_threads_wake_hears_neither_side() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let root = w.thread(Some(&client_a), "Client work");
    let straddler = helper_of(&mut w, &root, Some(&launch), "Straddles");
    let wake: WakeId = made(&w.ok(w.member(), wake_on(&straddler, "ci.passed")));
    let sealed = member_upsert(&mut w, KEY, json!({ "project": client_a, "title": "Rotate the vault keys" }));
    let open = member_upsert(&mut w, KEY, json!({ "title": "Print the posters" }));
    for thing in [&sealed, &open] {
        w.ok(w.member(), command("thing.report", json!({ "thing": thing, "event": "ci.passed" })));
        assert_eq!(wake_row(&w, &wake).state, WakeState::Pending);
    }
    assert!(woken(&w, &straddler).is_empty());
}

// ------------------------------------------------------------------ rewall

fn rewalled(applied: &Applied, kind: EventKind) -> usize {
    events_of(&applied.events, kind).into_iter().filter(|e| e.detail["rewalled"] == true).count()
}

/// A project moves into a sealed compartment. A row linked to its items
/// alone moves with them, id and words kept. A row its items share with
/// open work is split: the moved items get a new row on the new wall with
/// the key, kind and source alone, the row kept on the open wall is
/// blanked too (who wrote its words is not known), and a proof naming the
/// old row names the new one. A key the wall has a row of already is
/// linked to that row.
#[test]
fn a_project_moving_into_a_sealed_compartment_takes_its_links_along() {
    let (mut w, Walls { a, client_a, launch, office, .. }) = world();
    let alone_key = "git.example/office/pull/1";
    let shared_key = "git.example/shared/pull/2";
    let known_key = "git.example/known/pull/3";
    let alone_item = item_in(&mut w, &office, "Pack the desks", alone_key, ClosesOn::Manual);
    let alone = links(&w, &alone_item)[0].clone();
    member_upsert(&mut w, alone_key, json!({ "title": "Desks", "version": "4" }));
    let shared_item = item_in(&mut w, &office, "Book the movers", shared_key, check("ci"));
    let staying = item_in(&mut w, &launch, "Print the posters", shared_key, ClosesOn::Manual);
    let shared = links(&w, &shared_item)[0].clone();
    assert_eq!(links(&w, &staying), vec![shared.clone()]);
    member_upsert(&mut w, shared_key, json!({ "title": "Shared words", "url": "https://git.example/shared/pull/2", "state": "open", "version": "7" }));
    w.ok(w.member(), command("thing.report", json!({ "thing": shared, "check": { "name": "ci", "passed": true } })));
    assert_eq!(w.item(&shared_item).state, ItemState::Closed);
    let known = member_upsert(&mut w, known_key, json!({ "project": client_a, "title": "Known on A" }));
    let known_item = item_in(&mut w, &office, "Sign the lease", known_key, ClosesOn::Manual);
    let known_open = links(&w, &known_item)[0].clone();
    assert_ne!(known_open, known);

    let moved = w.ok(w.member(), command("project.set_compartment", json!({ "project": office, "compartment": a })));

    // In place.
    assert_eq!(links(&w, &alone_item), vec![alone.clone()]);
    let row = thing(&w, &alone);
    assert_eq!((row.wall.as_ref(), row.title.as_str(), row.version.as_deref()), (Some(&a), "Desks", Some("4")));
    // Split.
    let new = links(&w, &shared_item);
    assert_eq!(new.len(), 1);
    assert_ne!(new[0], shared);
    let row = thing(&w, &new[0]);
    assert_eq!((row.key.as_str(), row.kind.as_str(), row.source.as_str(), row.wall.as_ref()), (shared_key, "pull_request", "git", Some(&a)), "the key, kind and source are copied");
    assert_eq!((row.title.as_str(), row.url.as_ref(), row.state.as_ref(), row.version.as_ref(), row.reported_at), ("", None, None, None, None), "no shared words crossed");
    let kept = thing(&w, &shared);
    assert_eq!((kept.wall.as_ref(), kept.key.as_str(), kept.kind.as_str()), (None, shared_key, "pull_request"));
    assert_eq!((kept.title.as_str(), kept.url.as_ref(), kept.state.as_ref(), kept.version.as_ref(), kept.reported_at), ("", None, None, None, None), "the shared words survive on no side");
    assert_eq!(events_of(&moved.events, EventKind::ThingUpserted).iter().filter(|e| e.row.id == shared.as_str() && e.detail["blanked"] == true).count(), 1);
    assert_eq!(links(&w, &staying), vec![shared.clone()], "open work keeps the open row");
    match w.item(&shared_item).proof.map(|p| p.what) {
        Some(ProofOf::Check { thing: Some(of), .. }) => assert_eq!(of, new[0], "the proof names the new row"),
        other => panic!("{other:?}"),
    }
    // Re-pointed onto the row the wall had.
    assert_eq!(links(&w, &known_item), vec![known.clone()]);
    assert!(rewalled(&moved, EventKind::ThingUnlinked) >= 2 && rewalled(&moved, EventKind::ThingLinked) >= 2, "{:?}", moved.events);

    // Moving back out puts each link back on the open wall, and moving in
    // again puts it back behind the wall.
    let again = w.ok(w.member(), command("project.set_compartment", json!({ "project": office, "compartment": Value::Null })));
    assert!(rewalled(&again, EventKind::ThingUpserted) + rewalled(&again, EventKind::ThingLinked) > 0, "moving back out rewalls");
    let back = w.ok(w.member(), command("project.set_compartment", json!({ "project": office, "compartment": a })));
    let after: Vec<ThingId> = [&alone_item, &shared_item, &known_item].iter().flat_map(|i| links(&w, i)).collect();
    for id in &after {
        assert_eq!(thing(&w, id).wall, Some(a.clone()), "{id}");
    }
    assert!(rewalled(&back, EventKind::ThingUpserted) + rewalled(&back, EventKind::ThingLinked) > 0);
}

/// Unsealing a compartment brings its rows back to the open wall: in place
/// when no open row of the key is there, onto the open row when one is.
#[test]
fn unsealing_brings_rows_back_to_the_open_wall() {
    let (mut w, Walls { c, client_c, launch, .. }) = world();
    let only_c = "git.example/deck/pull/1";
    let both = "git.example/deck/pull/2";
    let deck = item_in(&mut w, &client_c, "Ship the deck", only_c, ClosesOn::Manual);
    let deck_row = links(&w, &deck)[0].clone();
    let deck_two = item_in(&mut w, &client_c, "Ship the deck notes", both, ClosesOn::Manual);
    let posters = item_in(&mut w, &launch, "Ship the posters", both, ClosesOn::Manual);
    let open_row = links(&w, &posters)[0].clone();
    assert_eq!(thing(&w, &deck_row).wall, Some(c.clone()));

    let unsealed = w.ok(w.member(), command("compartment.update", json!({ "compartment": c, "sealed": false })));
    assert_eq!(links(&w, &deck), vec![deck_row.clone()]);
    assert_eq!(thing(&w, &deck_row).wall, None, "in place, back to open");
    assert_eq!(links(&w, &deck_two), vec![open_row.clone()], "onto the open row of the key");
    assert!(rewalled(&unsealed, EventKind::ThingLinked) >= 1);

    // Sealed again: they move back behind the wall.
    w.ok(w.member(), command("compartment.update", json!({ "compartment": c, "sealed": true })));
    assert_eq!(thing(&w, &deck_row).wall, Some(c.clone()));
    let back = links(&w, &deck_two);
    assert_ne!(back, vec![open_row.clone()], "split off the open row it shares with the posters");
    assert_eq!(thing(&w, &back[0]).wall, Some(c));
    assert_eq!(links(&w, &posters), vec![open_row]);
}

/// An item moved to another project, and the items a thread owes when it
/// moves, follow onto their new wall.
#[test]
fn a_moved_item_and_a_moved_threads_items_follow_their_wall() {
    let (mut w, Walls { a, client_a, launch, .. }) = world();
    let item = item_in(&mut w, &launch, "Print the posters", KEY, ClosesOn::Manual);
    let row = links(&w, &item)[0].clone();
    let outcome = w.outcome(&client_a, "Client work");
    w.ok(w.member(), command("item.move", json!({ "item": item, "outcome": outcome })));
    assert_eq!(links(&w, &item), vec![row.clone()]);
    assert_eq!(thing(&w, &row).wall, Some(a.clone()), "its only item moved: the row moved with it");

    let home = w.thread(None, "Setting up");
    let key = "git.example/home/pull/1";
    let (owed, _) = w.file(World::agent(&home), owed_by(&home, "Tidy the notes", Some(key)));
    let other = item_in(&mut w, &launch, "Keep the notes", key, ClosesOn::Manual);
    let open_row = links(&w, &owed)[0].clone();
    assert_eq!(links(&w, &other), vec![open_row.clone()]);
    w.ok(w.member(), command("thread.move", json!({ "thread": home, "project": client_a })));
    let now = links(&w, &owed);
    assert_ne!(now, vec![open_row.clone()]);
    assert_eq!(thing(&w, &now[0]).wall, Some(a));
    assert_eq!(links(&w, &other), vec![open_row]);
}

// ------------------------------------------------------- upgrade, rollback

fn temp_world(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-thing-walls-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(SqliteStore::open(&path).unwrap()), path)
}

/// A row's JSON as a build from before wrote it: no `wall`.
fn strip_wall(raw: &rusqlite::Connection, id: &ThingId) {
    let body: String = raw.query_row("SELECT body FROM r_thing WHERE id = ?", [id.as_str()], |row| row.get(0)).unwrap();
    let mut value: Value = serde_json::from_str(&body).unwrap();
    value.as_object_mut().unwrap().remove("wall");
    raw.execute("UPDATE r_thing SET body = ? WHERE id = ?", [value.to_string(), id.to_string()]).unwrap();
}

/// Points a link at another row, as a build from before shared one row.
fn relink(raw: &rusqlite::Connection, item: &ItemId, from: &ThingId, to: &ThingId) {
    let old = item_thing_key(item, from);
    let body: String = raw.query_row("SELECT body FROM r_item_thing WHERE id = ?", [&old], |row| row.get(0)).unwrap();
    let mut value: Value = serde_json::from_str(&body).unwrap();
    value["thing"] = json!(to);
    raw.execute("UPDATE r_item_thing SET id = ?, thing = ?, body = ? WHERE id = ?", [item_thing_key(item, to), to.to_string(), value.to_string(), old]).unwrap();
}

/// A record from before: one row per key, shared by sealed and open items,
/// and no mark on the workspace. Until the pass runs, readers fail closed;
/// one tick puts every link on its wall and sets the mark; a second tick
/// does nothing.
#[test]
fn a_record_from_before_is_walled_once_on_upgrade() {
    let (mut w, path) = temp_world("upgrade");
    let Walls { a, client_a, client_b, launch, .. } = walls(&mut w);
    let shared_key = "git.example/shared/pull/1";
    let sealed_key = "git.example/vault/pull/2";
    let open_item = item_in(&mut w, &launch, "Print the posters", shared_key, ClosesOn::Manual);
    let sealed_item = item_in(&mut w, &client_a, "Ship the filing", shared_key, ClosesOn::Manual);
    let shared = links(&w, &open_item)[0].clone();
    let split_off = links(&w, &sealed_item)[0].clone();
    member_upsert(&mut w, shared_key, json!({ "title": "Shared words", "version": "3" }));
    let only_sealed = item_in(&mut w, &client_a, "Ship the brief", sealed_key, ClosesOn::Manual);
    let legacy = links(&w, &only_sealed)[0].clone();
    member_upsert(&mut w, sealed_key, json!({ "project": client_a, "title": "Vault words", "version": "5" }));

    let raw = rusqlite::Connection::open(&path).unwrap();
    relink(&raw, &sealed_item, &split_off, &shared);
    raw.execute("DELETE FROM r_thing WHERE id = ?", [split_off.as_str()]).unwrap();
    for id in [&shared, &legacy] {
        strip_wall(&raw, id);
    }
    let body: String = raw.query_row("SELECT body FROM r_workspace WHERE id = ?", [WORKSPACE_KEY], |row| row.get(0)).unwrap();
    let mut value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["things_walled"], true, "a new workspace is through it");
    value.as_object_mut().unwrap().remove("things_walled");
    raw.execute("UPDATE r_workspace SET body = ? WHERE id = ?", [value.to_string(), WORKSPACE_KEY.to_owned()]).unwrap();
    drop(raw);
    assert!(!w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().things_walled);
    assert_eq!(links(&w, &sealed_item), vec![shared.clone()]);
    assert_eq!(thing(&w, &legacy).wall, None, "the legacy row reads as open");

    // Before the pass: the sealed side is kept from the legacy rows.
    let neighbour = w.thread(Some(&client_b), "Client B notes");
    let no_thing: ThingId = ghost("thg");
    let refused = w.refused(World::agent(&neighbour), command("thing.report", json!({ "thing": legacy, "event": "merged" })));
    let missing = w.refused(World::agent(&neighbour), command("thing.report", json!({ "thing": no_thing, "event": "merged" })));
    read_alike(RowKind::Thing, &refused, legacy.as_str(), &missing, no_thing.as_str(), "before the pass");

    let ticked = w.tick();
    assert!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().things_walled, "the mark is set");
    // In place: the legacy row only sealed items had.
    assert_eq!(links(&w, &only_sealed), vec![legacy.clone()]);
    let row = thing(&w, &legacy);
    assert_eq!((row.wall.as_ref(), row.title.as_str(), row.version.as_deref()), (Some(&a), "Vault words", Some("5")));
    // Split: the sealed item gets a blank row of its own, and the shared
    // row stays open, blanked: who wrote its words is not known.
    assert_eq!(links(&w, &open_item), vec![shared.clone()]);
    let row = thing(&w, &shared);
    assert_eq!((row.wall.as_ref(), row.title.as_str(), row.version.as_ref()), (None, "", None));
    let new = links(&w, &sealed_item);
    assert_ne!(new, vec![shared.clone()]);
    let row = thing(&w, &new[0]);
    assert_eq!((row.wall.as_ref(), row.title.as_str(), row.version.as_ref()), (Some(&a), "", None));
    assert!(events_of(&ticked, EventKind::ThingLinked).iter().all(|e| e.detail["rewalled"] == true));
    w.ok(World::agent(&neighbour), command("thing.report", json!({ "thing": legacy, "event": "merged" })));

    // Once: a second tick emits nothing.
    let again = w.tick();
    assert!(again.is_empty(), "{again:?}");
}

/// The row as a build from before reads it: no `wall`, and no refusal of
/// fields it does not know.
#[derive(serde::Deserialize, Debug)]
#[allow(dead_code)]
struct LegacyThing {
    id: ThingId,
    kind: String,
    source: String,
    key: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    reported_at: Option<Millis>,
    rev: Revision,
    created_rev: Revision,
}

/// A build from before reads what this one writes, and the record's tables
/// are at the same version.
#[test]
fn a_build_from_before_reads_walled_rows_and_the_schema_is_unchanged() {
    let (mut w, path) = temp_world("rollback");
    let Walls { a, client_a, .. } = walls(&mut w);
    let sealed = member_upsert(&mut w, KEY, json!({ "project": client_a, "title": "Vault words", "version": "2" }));
    let open = member_upsert(&mut w, KEY, json!({ "title": "Open words" }));
    let raw = rusqlite::Connection::open(&path).unwrap();
    for (id, wall) in [(&sealed, Some(&a)), (&open, None)] {
        let body: String = raw.query_row("SELECT body FROM r_thing WHERE id = ?", [id.as_str()], |row| row.get(0)).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value.get("wall"), wall.map(|c| json!(c)).as_ref(), "{body}");
        let legacy: LegacyThing = serde_json::from_str(&body).unwrap_or_else(|err| panic!("{body}: {err}"));
        assert_eq!(&legacy.id, id);
        assert_eq!(legacy.key, normalize_key(KEY));
    }
    let workspace: String = raw.query_row("SELECT body FROM r_workspace WHERE id = ?", [WORKSPACE_KEY], |row| row.get(0)).unwrap();
    assert!(serde_json::from_str::<Value>(&workspace).unwrap()["things_walled"] == true);
    let version: u32 = raw.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    assert_eq!(version, pill_record::CURRENT_SCHEMA_VERSION, "thing walls add no schema version of their own");
    assert_eq!(w.store.schema_version().unwrap(), pill_record::CURRENT_SCHEMA_VERSION);
}

// ------------------------------------------------------------- Step 4

/// Rewrites a row's JSON in place, as a build from before (or a drift)
/// left it.
fn edit_body(raw: &rusqlite::Connection, table: &str, id: &str, edit: impl FnOnce(&mut Value)) {
    let body: String = raw.query_row(&format!("SELECT body FROM {table} WHERE id = ?"), [id], |row| row.get(0)).unwrap();
    let mut value: Value = serde_json::from_str(&body).unwrap();
    edit(&mut value);
    raw.execute(&format!("UPDATE {table} SET body = ? WHERE id = ?"), [value.to_string(), id.to_owned()]).unwrap();
}

/// The workspace as a record from before had it: the pass not yet run.
fn unmark(raw: &rusqlite::Connection) {
    edit_body(raw, "r_workspace", WORKSPACE_KEY, |value| {
        value.as_object_mut().unwrap().remove("things_walled");
    });
}

fn blank(row: &Thing) -> bool {
    row.title.is_empty() && row.url.is_none() && row.state.is_none() && row.version.is_none() && row.reported_at.is_none()
}

/// P2-1: a legacy row two sealed compartments shared splits blank on both
/// sides and is blanked itself, whichever item's id sorts first: no
/// compartment inherits words of unknown origin.
#[test]
fn a_row_two_sealed_compartments_shared_splits_blank_in_either_order() {
    for a_first in [true, false] {
        let (mut w, path) = temp_world(if a_first { "two-walls-a" } else { "two-walls-c" });
        let Walls { a, c, client_a, client_c, .. } = walls(&mut w);
        let (ia, ic) = if a_first {
            let ia = item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Manual);
            (ia, item_in(&mut w, &client_c, "Ship the deck", KEY, ClosesOn::Manual))
        } else {
            let ic = item_in(&mut w, &client_c, "Ship the deck", KEY, ClosesOn::Manual);
            (item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Manual), ic)
        };
        assert_eq!(ia < ic, a_first, "the ids sort as asked");
        let x = links(&w, &ia)[0].clone();
        let rc = links(&w, &ic)[0].clone();
        member_upsert(&mut w, KEY, json!({ "project": client_a, "title": "A's words", "url": "https://git.example/vault/pull/7", "state": "open", "version": "a1" }));

        let raw = rusqlite::Connection::open(&path).unwrap();
        relink(&raw, &ic, &rc, &x);
        raw.execute("DELETE FROM r_thing WHERE id = ?", [rc.as_str()]).unwrap();
        strip_wall(&raw, &x);
        unmark(&raw);
        drop(raw);

        w.tick();
        let what = if a_first { "A's item first" } else { "C's item first" };
        let (on_a, on_c) = (links(&w, &ia), links(&w, &ic));
        assert!(on_a != vec![x.clone()] && on_c != vec![x.clone()], "{what}: a link stayed on the shared row");
        assert_eq!(thing(&w, &on_a[0]).wall, Some(a.clone()), "{what}");
        assert_eq!(thing(&w, &on_c[0]).wall, Some(c.clone()), "{what}");
        for row in [thing(&w, &on_a[0]), thing(&w, &on_c[0]), thing(&w, &x)] {
            assert!(blank(&row), "{what}: {row:?} kept words of unknown origin");
        }
        assert!(w.store.all::<Thing>().unwrap().iter().all(|t| t.title != "A's words"), "{what}: the words survive somewhere");
    }
}

/// P2-4: before the pass, a legacy row still links sealed items and a
/// straddling one. A report on it by the member (an event, a passed check
/// and a new version together) closes, reopens, wakes and resolves nothing
/// across the wall, and the version a sealed item's check needs is never
/// read from it.
#[test]
fn a_link_left_across_a_wall_is_passed_over_by_every_reader() {
    let (mut w, path) = temp_world("stale-links");
    let Walls { client_a, launch, .. } = walls(&mut w);
    let open = member_upsert(&mut w, KEY, json!({ "title": "Open words" }));
    let open_item = item_in(&mut w, &launch, "Print the posters", KEY, ClosesOn::Manual);
    assert_eq!(links(&w, &open_item), vec![open.clone()]);
    let ev_item = item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Event { pattern: "merged".into() });
    let ck_item = item_in(&mut w, &client_a, "Pass the filing check", KEY, check("ci"));
    let v_item = item_in(&mut w, &client_a, "Pass the filing build", KEY, check("build"));
    let sealed = links(&w, &ev_item)[0].clone();
    let inside = w.thread(Some(&client_a), "Client work");
    w.ok(World::agent(&inside), command("thing.report", json!({ "thing": sealed, "version": "1", "check": { "name": "build", "passed": true } })));
    assert_eq!(w.item(&v_item).state, ItemState::Closed);
    let thread_wake: WakeId = made(&w.ok(World::agent(&inside), wake_on(&inside, "merged")));
    let item_wake: WakeId = made(&w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: ev_item.clone() }, due_at: None, event: Some("merged".into()) })));
    w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: ck_item.clone() }, on: WaitOn::Event { pattern: "merged".into() }, why: "Goes on once merged.".into(), stuck_after: None }));
    let root = w.thread(Some(&client_a), "Client root");
    let straddler = helper_of(&mut w, &root, Some(&launch), "Straddles");
    let mut file = owed_by(&straddler, "Straddle the wall", None);
    file.closes_on = ClosesOn::Event { pattern: "merged".into() };
    let (straddling, _) = w.file(w.member(), file);

    let raw = rusqlite::Connection::open(&path).unwrap();
    for item in [&ev_item, &ck_item, &v_item] {
        relink(&raw, item, &sealed, &open);
    }
    edit_body(&raw, "r_item", v_item.as_str(), |value| value["proof"]["what"]["thing"] = json!(open));
    let key = item_thing_key(&straddling, &open);
    let body = json!({ "item": straddling, "thing": open, "relation": "", "rev": 1, "created_rev": 1 }).to_string();
    raw.execute(
        "INSERT INTO r_item_thing (id, rev, created_rev, gone, body, item, thing) VALUES (?1, 1, 1, 0, ?2, ?3, ?4)",
        [key, body, straddling.to_string(), open.to_string()],
    )
    .unwrap();
    unmark(&raw);
    drop(raw);
    assert_eq!(links(&w, &straddling), vec![open.clone()]);
    let before = (w.item(&ev_item), w.item(&ck_item), w.item(&v_item), w.item(&straddling));

    let report = command("thing.report", json!({ "thing": open, "version": "o-secret-7", "event": "merged", "check": { "name": "ci", "passed": true } }));
    let arrived = w.ok(w.member(), report);
    assert_eq!((w.item(&ev_item), w.item(&ck_item), w.item(&v_item), w.item(&straddling)), before, "a report across the wall changed an item");
    assert_eq!(wake_row(&w, &thread_wake).state, WakeState::Pending);
    assert_eq!(wake_row(&w, &item_wake).state, WakeState::Pending);
    assert!(waits_open(&w, &ck_item, "merged"));
    assert!(woken(&w, &inside).is_empty());
    for id in [&ev_item, &ck_item, &v_item, &straddling] {
        assert!(!said(&arrived).contains(id.as_str()), "the report's events name {id}");
    }

    // The version a sealed item's check needs is never read off the row
    // across the wall: neither told, nor asked for.
    let manual = command("item.close", json!({ "item": ck_item, "proof": { "kind": "manual", "note": "Done." } }));
    let told = format!("{:?}", w.refused(w.member(), manual));
    assert!(!told.contains("o-secret-7"), "{told}");
    w.ok(w.member(), command("item.close", json!({ "item": ck_item, "proof": { "kind": "check", "name": "ci" }, "version": "1" })));
    assert_eq!(w.item(&ck_item).state, ItemState::Closed);
}

/// P2-3: a standing approval's `never` names a row, and stands for its key
/// on every wall: the row the sealed side has of the key is never covered
/// either, and the sealed ask about it is not answered by the rule.
#[test]
fn a_never_list_holds_for_the_key_on_every_wall() {
    use pill_record::RecordStore;
    let (mut w, Walls { client_a, .. }) = world();
    let open = member_upsert(&mut w, KEY, json!({}));
    let inside = w.thread(Some(&client_a), "Client work");
    let sealed_item = item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Manual);
    let sealed = links(&w, &sealed_item)[0].clone();
    assert_ne!(sealed, open);
    let other_item = item_in(&mut w, &client_a, "Ship the brief", "git.example/vault/pull/99", ClosesOn::Manual);
    let other = links(&w, &other_item)[0].clone();
    let gated = |item: &ItemId| {
        let mut part = PartKind::Text.example();
        part["id"] = "p1".into();
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: Some(inside.clone()),
            to: None,
            title: "Send it out?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: Some("outside".into()),
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        })
    };
    let held: AskId = made(&w.ok(World::agent(&inside), gated(&sealed_item)));
    let answered: AskId = made(&w.ok(World::agent(&inside), gated(&other_item)));
    let words = "You may send things out without asking me, never that pull request.";
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: words.into(),
            origin: Some(Origin { member: w.owner.clone(), words: words.into(), at: w.now, said_in: None, thread: None }),
            kind: RuleKind::Standing {
                standing: Standing {
                    gate: "outside".into(),
                    limits: Limits { min_gap: None, at_most: None, days: Vec::new(), ends_at: None },
                    per_thing: false,
                    never: vec![open.clone()],
                    notice_after_use: false,
                },
            },
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&held).state, AskState::Open, "the rule answered an ask about a row of a key it never covers");
    assert_eq!(w.ask(&answered).state, AskState::Withdrawn, "control: another key is covered");
    assert!(w.store.standing_for(&inside, "outside", Some(&sealed), w.now).unwrap().is_empty(), "the sealed row of the key is covered");
    assert!(w.store.standing_for(&inside, "outside", Some(&open), w.now).unwrap().is_empty());
    assert_eq!(w.store.standing_for(&inside, "outside", Some(&other), w.now).unwrap().len(), 1);
}

/// A proof naming a thing by id.
type ProofNaming = Box<dyn Fn(&ThingId) -> Value>;

/// M1: a proof's thing is checked whatever version the item names, and an
/// event proof's thing is checked too: across the wall it reads as a thing
/// that is not there. Sent by a thread of the item's own project, which may
/// close it (another project's, even in the same compartment, may not:
/// `a_neighbouring_project_never_closes_an_item_on_its_proof`).
#[test]
fn a_proofs_thing_is_checked_whatever_the_item_names() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let no_thing: ThingId = ghost("thg");
    let posters = item_in(&mut w, &launch, "Print the posters", KEY, ClosesOn::Manual);
    let open = links(&w, &posters)[0].clone();
    let named = item_in(&mut w, &client_a, "Pass the filing check", KEY, ClosesOn::Check { name: "ci".into(), version: Some("v1".into()) });
    let on_event = item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Event { pattern: "merged".into() });
    let inside = w.thread(Some(&client_a), "Client A notes");
    let proofs: [(&ItemId, ProofNaming); 2] = [
        (&named, Box::new(|t: &ThingId| json!({ "kind": "check", "name": "ci", "thing": t }))),
        (&on_event, Box::new(|t: &ThingId| json!({ "kind": "event", "name": "merged", "thing": t }))),
    ];
    for (item, proof) in &proofs {
        for by in [World::agent(&inside), w.member()] {
            let close = |t: &ThingId| command("item.close", json!({ "item": item, "proof": proof(t), "version": "v1" }));
            let refused = w.refused(by.clone(), close(&open));
            let missing = w.refused(by.clone(), close(&no_thing));
            read_alike(RowKind::Thing, &refused, open.as_str(), &missing, no_thing.as_str(), &format!("{item} by {by:?}"));
            assert!(w.item(item).state.owed());
        }
    }
    // Its own wall's row closes them.
    let sealed = links(&w, &named)[0].clone();
    for (item, proof) in &proofs {
        w.ok(World::agent(&inside), command("item.close", json!({ "item": item, "proof": proof(&sealed), "version": "v1" })));
        assert_eq!(w.item(item).state, ItemState::Closed);
    }
}

/// M2: a thread or a routine names no id for a thing it records, whatever
/// the id: another wall's and a free one read alike, refused as every new
/// row's chosen id is (`CHOSEN_ID_REFUSED`, #7197), and nothing is
/// written. The member may.
#[test]
fn a_thread_names_no_id_for_a_thing() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let sealed = member_upsert(&mut w, KEY, json!({ "project": client_a }));
    let worker = w.thread(Some(&launch), "Print quotes");
    let free = "thg_01JD0000000000000000000009";
    let named = |id: &str| command("thing.upsert", json!({ "id": id, "key": "git.example/launch/pull/1" }));
    let before = w.store.all::<Thing>().unwrap().len();
    let taken = w.refused(World::agent(&worker), named(sealed.as_str()));
    let untaken = w.refused(World::agent(&worker), named(free));
    assert!(matches!(&taken, Rejected::Invalid { reason } if reason == pill_record::CHOSEN_ID_REFUSED), "{taken:?}");
    assert_eq!(format!("{taken} | {taken:?}"), format!("{untaken} | {untaken:?}"));
    assert_eq!(w.store.all::<Thing>().unwrap().len(), before, "a thing was written");
    let made_by_member: ThingId = made(&w.ok(w.member(), named(free)));
    assert_eq!(made_by_member.as_str(), free);
}

/// M5: an answer holds for the version the asking thread sees: a member
/// answering (who reaches every wall) never stores another wall's version
/// for a sealed thread's ask.
#[test]
fn an_answer_holds_for_the_version_the_asker_sees() {
    let (mut w, path) = temp_world("asker-sight");
    let Walls { client_a, launch, .. } = walls(&mut w);
    let open = member_upsert(&mut w, KEY, json!({ "version": "o9" }));
    let worker = w.thread(Some(&launch), "Print quotes");
    let inside = w.thread(Some(&client_a), "Client work");
    let sealed = upsert(&mut w, World::agent(&inside), KEY, json!({ "version": "a1" }));
    // Asks for the `outside` gate, which the member answers.
    let to_member = |thread: &ThreadId, thing: &ThingId| match question(thread, Some(thing)) {
        Command::AskRaise(mut raise) => {
            raise.gate = Some("outside".into());
            Command::AskRaise(raise)
        }
        other => other,
    };
    let own: AskId = made(&w.ok(World::agent(&inside), to_member(&inside, &sealed)));
    // Later than a retry of it would be: another ask.
    w.pass(3 * MINUTE);
    let legacy: AskId = made(&w.ok(World::agent(&inside), to_member(&inside, &sealed)));
    let theirs: AskId = made(&w.ok(World::agent(&worker), to_member(&worker, &open)));
    let raw = rusqlite::Connection::open(&path).unwrap();
    edit_body(&raw, "r_ask", legacy.as_str(), |value| value["parts"][0]["on"]["thing"] = json!(open));
    drop(raw);
    let answer = |ask: &AskId| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Text { text: "The east hall.".into() }, through: "the app".into(), note: String::new(), expect_rev: None });
    for ask in [&own, &legacy, &theirs] {
        w.ok(w.member(), answer(ask));
    }
    let version = |ask: &AskId| w.ask(ask).parts[0].answer.as_ref().unwrap().on.version.clone();
    assert_eq!(version(&own), Some("a1".into()));
    assert_eq!(version(&legacy), None, "the sealed asker was given the open row's version");
    assert_eq!(version(&theirs), Some("o9".into()));
}

/// M9: removing a compartment rewalls too: a row left on its wall after
/// its items moved out (a drift) comes back to the open wall.
#[test]
fn removing_a_compartment_brings_its_rows_home() {
    let (mut w, path) = temp_world("compartment-remove");
    let Walls { c, client_c, .. } = walls(&mut w);
    let deck = item_in(&mut w, &client_c, "Ship the deck", KEY, ClosesOn::Manual);
    let row = links(&w, &deck)[0].clone();
    member_upsert(&mut w, KEY, json!({ "project": client_c, "title": "Deck words" }));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": client_c, "compartment": Value::Null })));
    assert_eq!(thing(&w, &row).wall, None, "moved out with its project");
    let raw = rusqlite::Connection::open(&path).unwrap();
    edit_body(&raw, "r_thing", row.as_str(), |value| value["wall"] = json!(c));
    drop(raw);
    assert_eq!(thing(&w, &row).wall, Some(c.clone()), "drifted");

    let removed = w.ok(w.member(), command("compartment.remove", json!({ "compartment": c })));
    let back = thing(&w, &row);
    assert_eq!((back.wall.as_ref(), back.title.as_str()), (None, "Deck words"), "in place: every link of it is open");
    assert_eq!(links(&w, &deck), vec![row]);
    assert_eq!(rewalled(&removed, EventKind::ThingUpserted), 1, "{:?}", removed.events);
}

// ------------------------------------------- item.close across projects

/// An ask `thread` raises for the `outside` gate, answered by the member.
fn answered(w: &mut World, thread: &ThreadId) -> AskId {
    let raise = match question(thread, None) {
        Command::AskRaise(mut raise) => {
            raise.gate = Some("outside".into());
            Command::AskRaise(raise)
        }
        other => other,
    };
    let ask: AskId = made(&w.ok(World::agent(thread), raise));
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Text { text: "The east hall.".into() }, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Answered, "the premise: answered");
    ask
}

fn close_on(item: &ItemId, proof: Value) -> Command {
    command("item.close", json!({ "item": item, "proof": proof }))
}

fn item_json(w: &World, item: &ItemId) -> Value {
    let mut row = serde_json::to_value(w.item(item)).unwrap();
    row["rev"] = Value::Null;
    row
}

/// Two projects sealed in one compartment see each other's work, but with
/// `item.close` a thread of one closes none of the other's items on a
/// check, an event or an answered ask (nor learns how one closes from a
/// proof of the wrong kind): refused as another project's, the item left
/// as it was. A thread of the item's own project closes each. (A thing's
/// report is held the same way: `a_neighbouring_project_never_closes_an_item_by_a_report`.)
#[test]
fn a_neighbouring_project_never_closes_an_item_on_its_proof() {
    let (mut w, Walls { client_a, client_b, .. }) = world();
    let inside = w.thread(Some(&client_a), "Client A work");
    let neighbour = w.thread(Some(&client_b), "Client B notes");
    let ask = answered(&mut w, &inside);
    let items = [
        (item_in(&mut w, &client_a, "Pass the filing check", KEY, check("ci-filing")), json!({ "kind": "check", "name": "ci-filing" })),
        (item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Event { pattern: "filing.merged".into() }), json!({ "kind": "event", "name": "filing.merged" })),
        (item_in(&mut w, &client_a, "Book the venue", KEY, ClosesOn::Answer { ask: Some(ask.clone()) }), json!({ "kind": "answer", "ask": ask })),
    ];
    for (item, proof) in &items {
        let before = item_json(&w, item);
        for sent in [proof.clone(), json!({ "kind": "manual", "note": "Done" })] {
            let refused = w.refused(World::agent(&neighbour), close_on(item, sent.clone()));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{item}, {sent}: {refused:?}");
            let said = refused.to_string();
            assert!(said.contains("own project only"), "{said}");
            for secret in ["ci-filing", "filing.merged", ask.as_str()] {
                assert!(!said.contains(secret), "{item}, {sent}: says how it closes: {said}");
            }
            assert_eq!(item_json(&w, item), before, "{item}: as it was");
        }
    }
    for (item, proof) in &items {
        w.ok(World::agent(&inside), close_on(item, proof.clone()));
        assert_eq!(w.item(item).state, ItemState::Closed);
    }
}

/// A sealed compartment's item that closes on an event or a check reads,
/// to `item.close` from anyone the wall keeps it from (an open project's
/// thread, a thread at Home, another compartment's thread, work that
/// straddles the wall), word for word as an item that is not there, and
/// nothing changes.
#[test]
fn a_sealed_item_reads_as_missing_to_item_close() {
    let (mut w, Walls { client_a, client_c, launch, .. }) = world();
    let ghost_item: ItemId = ghost("itm");
    let items = [
        (item_in(&mut w, &client_a, "Ship the filing", KEY, ClosesOn::Event { pattern: "filing.merged".into() }), json!({ "kind": "event", "name": "filing.merged" })),
        (item_in(&mut w, &client_a, "Pass the filing check", KEY, check("ci-filing")), json!({ "kind": "check", "name": "ci-filing" })),
    ];
    let open = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let other = w.thread(Some(&client_c), "Client C work");
    let root = w.thread(Some(&client_a), "Client work");
    let straddler = helper_of(&mut w, &root, Some(&launch), "Straddles");
    for (who, by) in [("an open project's thread", &open), ("a thread at Home", &home), ("another compartment's thread", &other), ("a straddler", &straddler)] {
        for (item, proof) in &items {
            let before = item_json(&w, item);
            for sent in [proof.clone(), json!({ "kind": "manual", "note": "Done" })] {
                let kept = w.refused(World::agent(by), close_on(item, sent.clone()));
                let missing = w.refused(World::agent(by), close_on(&ghost_item, sent.clone()));
                read_alike(RowKind::Item, &kept, item.as_str(), &missing, ghost_item.as_str(), &format!("{who}: {item}, {sent}"));
            }
            assert_eq!(item_json(&w, item), before, "{who}: {item} as it was");
        }
    }
}

/// `thing.report` as `by` on `thing`: the event `merged` and a passed `ci`
/// check made for the version `v`, at that version; then both again with
/// no version named.
fn report_all(w: &mut World, by: Actor, thing: &ThingId, v: &str) {
    w.ok(by.clone(), command("thing.report", json!({ "thing": thing, "version": v, "event": "merged", "check": { "name": "ci", "passed": true, "version": v } })));
    w.ok(by.clone(), command("thing.report", json!({ "thing": thing, "event": "merged", "check": { "name": "ci", "passed": true } })));
}

/// `itm_01M9N3DSBBERDH58M34RZKF6H9`: a thread of another project on the
/// thing's wall (another project in the same sealed compartment, or
/// another open project) finds the same thing row and reports on it: an
/// event, a passed check, by `thing.report`, at a new version and at none.
/// It closes none of the first project's linked items, each left as it
/// was, as `item.close` leaves it; the report itself is taken (the thing's
/// version moves). Its new version still reopens an item closed on a proof
/// for an older one (no proof for another version stands, whoever moves
/// it on), but it never closes that item again. A thread of the item's
/// own project, reporting the same, closes them.
#[test]
fn a_neighbouring_project_never_closes_an_item_by_a_report() {
    let (mut w, Walls { client_a, client_b, launch, office, .. }) = world();
    for (wall, own, other) in [("sealed", &client_a, &client_b), ("open", &launch, &office)] {
        let key = format!("git.example/{wall}/pull/11");
        let on_event = item_in(&mut w, own, "Ship it", &key, ClosesOn::Event { pattern: "merged".into() });
        let on_check = item_in(&mut w, own, "Pass the check", &key, check("ci"));
        let rebuilt = item_in(&mut w, own, "Pass the build", &key, check("build"));
        let row = links(&w, &on_event)[0].clone();
        assert_eq!(links(&w, &on_check), vec![row.clone()], "{wall}: one row on the wall");
        let mine = w.thread(Some(own), "Own work");
        let neighbour = w.thread(Some(other), "Next door");
        // The neighbour finds the same row by its key.
        assert_eq!(upsert(&mut w, World::agent(&neighbour), &key, json!({ "title": "Next door's words" })), row, "{wall}: the neighbour finds the row");
        let build = |v: &str| command("thing.report", json!({ "thing": row, "check": { "name": "build", "passed": true, "version": v } }));
        w.ok(World::agent(&mine), command("thing.report", json!({ "thing": row, "version": "1" })));
        w.ok(World::agent(&mine), build("1"));
        assert_eq!(w.item(&rebuilt).state, ItemState::Closed, "{wall}: the premise");

        let before = [item_json(&w, &on_event), item_json(&w, &on_check)];
        report_all(&mut w, World::agent(&neighbour), &row, "2");
        assert_eq!(thing(&w, &row).version.as_deref(), Some("2"), "{wall}: the neighbour's report is taken");
        assert_eq!([item_json(&w, &on_event), item_json(&w, &on_check)], before, "{wall}: another project's report closed an item");
        // Its new version reopens what closed on version 1, but its check
        // for version 2 closes nothing.
        assert_eq!(w.item(&rebuilt).state, ItemState::Open, "{wall}: a proof for an older version still stands");
        w.ok(World::agent(&neighbour), build("2"));
        assert_eq!(w.item(&rebuilt).state, ItemState::Open, "{wall}: another project's check closed it again");

        // Its own project closes them.
        report_all(&mut w, World::agent(&mine), &row, "3");
        w.ok(World::agent(&mine), build("3"));
        for (what, item) in [("event", &on_event), ("check", &on_check), ("build", &rebuilt)] {
            assert_eq!(w.item(item).state, ItemState::Closed, "{wall}: its own project's {what} closes it");
        }
    }
}

/// The ways through `own_project` hold for a report too: a thread at Home,
/// the member, the hub, someone outside, a thread of another project that
/// owes the item, holds its claim or helps the thread that holds it, and a
/// workspace routine running a check each close the linked item by a
/// report; a routine scoped to another project does not, and one scoped to
/// the item's own project does.
#[test]
fn a_report_closes_an_item_for_whoever_may_change_it() {
    let (mut w, Walls { launch, office, .. }) = world();
    let mut n = 0;
    let mut fresh = |w: &mut World, file: Option<ItemFile>| -> (ItemId, ThingId) {
        n += 1;
        let key = format!("git.example/open/pull/{}", 100 + n);
        let item = match file {
            Some(mut file) => {
                file.things = vec![about(&key)];
                file.closes_on = ClosesOn::Event { pattern: "merged".into() };
                w.file(w.member(), file).0
            }
            None => item_in(w, &launch, "Ship it", &key, ClosesOn::Event { pattern: "merged".into() }),
        };
        let row = links(w, &item)[0].clone();
        (item, row)
    };
    let merged = |row: &ThingId| command("thing.report", json!({ "thing": row, "event": "merged" }));

    // A thread at Home, the member, the hub and someone outside.
    let home = w.thread(None, "Setting up");
    for by in [World::agent(&home), w.member(), Actor::Hub, Actor::Outside { name: "ci".into() }] {
        let (item, row) = fresh(&mut w, None);
        w.ok(by.clone(), merged(&row));
        assert_eq!(w.item(&item).state, ItemState::Closed, "{by:?} closes it");
    }

    // Another project's thread that holds the claim (it moved the item
    // out of its project), and a helper of it.
    let worker = w.thread(Some(&launch), "Print quotes");
    let mut create = new_thread(None, "Look it up");
    create.parent = Some(ThreadParent { thread: worker.clone(), parent_as: ParentAs::Helper });
    let aide: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(create)));
    for (who, by) in [("the claim's holder", &worker), ("a helper of it", &aide)] {
        let (item, row) = fresh(&mut w, None);
        w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
        w.ok(World::agent(&worker), command("item.move", json!({ "item": item, "project": office })));
        let moved = w.item(&item);
        assert_eq!((moved.project.as_ref(), moved.claim.map(|c| c.thread)), (Some(&office), Some(worker.clone())), "the premise: its claim, in another project");
        w.ok(World::agent(by), merged(&row));
        assert_eq!(w.item(&item).state, ItemState::Closed, "{who} closes it");
    }

    // A thread moved to another project still closes what it owes (a
    // workspace role's thread: a project's own role stays with it).
    let helper_role = w.role("Helper", |_| {});
    let owner = w.thread_in(&launch, &helper_role, "Stalls");
    let (item, row) = fresh(&mut w, Some(owed_by(&owner, "Owed by it", None)));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: owner.clone(), project: Some(office.clone()) }));
    let owed = w.item(&item);
    assert_eq!((owed.thread.as_ref(), owed.project.as_ref()), (Some(&owner), Some(&launch)), "the premise: it owes an item of another project");
    w.ok(World::agent(&owner), merged(&row));
    assert_eq!(w.item(&item).state, ItemState::Closed, "the thread that owes it closes it");

    // Routines running a check.
    let routine = |w: &mut World, scope: Value| -> RoutineId {
        let create = json!({ "scope": scope, "name": "Nightly ci", "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
        let id: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
        w.hub(Command::HubRunStarted(RunStart { id: None, routine: id.clone(), asked: true, cause: None })).unwrap();
        id
    };
    let passed = |row: &ThingId| command("thing.report", json!({ "thing": row, "check": { "name": "ci", "passed": true } }));
    let checked = |w: &mut World, launch: &ProjectId, key: &str| {
        let item = item_in(w, launch, "Pass the check", key, check("ci"));
        let row = links(w, &item)[0].clone();
        (item, row)
    };
    let next_door = routine(&mut w, json!({ "kind": "project", "project": office }));
    let (item, row) = checked(&mut w, &launch, "git.example/open/pull/201");
    let before = item_json(&w, &item);
    w.ok(Actor::Routine { routine: next_door }, passed(&row));
    assert_eq!(item_json(&w, &item), before, "another project's routine closed it");
    let own = routine(&mut w, json!({ "kind": "project", "project": launch }));
    w.ok(Actor::Routine { routine: own }, passed(&row));
    assert_eq!(w.item(&item).state, ItemState::Closed, "its own project's routine closes it");
    let workspace = routine(&mut w, json!({ "kind": "workspace" }));
    let (item, row) = checked(&mut w, &launch, "git.example/open/pull/202");
    w.ok(Actor::Routine { routine: workspace }, passed(&row));
    assert_eq!(w.item(&item).state, ItemState::Closed, "a workspace routine closes it");
}

// ------------------------------------- a shared row across two projects

/// How often `item`'s Hive was told it was sent back, in `applied`.
fn sent_back(applied: &Applied, item: &ItemId) -> usize {
    events_of(&applied.events, EventKind::HiveTold)
        .into_iter()
        .filter(|e| e.row.id == item.as_str() && e.detail["why"].as_str().is_some_and(|why| why.starts_with("Sent back")))
        .count()
}

fn pinned(name: &str, version: &str) -> ClosesOn {
    ClosesOn::Check { name: name.into(), version: Some(version.into()) }
}

fn pinned_to(item: &Item) -> Option<&str> {
    match &item.closes_on {
        ClosesOn::Check { version, .. } => version.as_deref(),
        _ => None,
    }
}

/// A routine of `scope` that runs a check, its run started: the actor of
/// that run.
fn running_check(w: &mut World, scope: Value) -> Actor {
    let create = json!({ "scope": scope, "name": "Nightly ci", "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
    let id: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: id.clone(), asked: true, cause: None })).unwrap();
    Actor::Routine { routine: id }
}

/// `itm_01M9P2HPGC5ATWV60FP23B3X3N`: an item whose check is pinned to a
/// version names what it needs itself. Another project on the thing's
/// wall (another project in the same sealed compartment, or another open
/// project) moving the shared row on, by `thing.report` or by
/// `thing.upsert`, neither re-pins it nor reopens it, and its Hive is told
/// nothing: it stays closed, pinned to its version, in its first round.
/// Its own project's thread, the member, the hub, someone outside (and on
/// the open wall a thread at Home and a workspace routine) re-pin it to
/// the version they report and reopen it, and its Hive is told: one the
/// neighbour reported first (they catch up to it), and a new one.
#[test]
fn a_neighbours_new_version_never_repins_nor_reopens_a_pinned_check() {
    let (mut w, Walls { client_a, client_b, launch, office, .. }) = world();
    let home = w.thread(None, "Setting up");
    let workspace = running_check(&mut w, json!({ "kind": "workspace" }));
    for (wall, own, other) in [("sealed", &client_a, &client_b), ("open", &launch, &office)] {
        let key = format!("git.example/{wall}/pull/21");
        let item = item_in(&mut w, own, "Pass the pinned check", &key, pinned("ci", "1"));
        let row = links(&w, &item)[0].clone();
        let mine = w.thread(Some(own), "Own work");
        let neighbour = w.thread(Some(other), "Next door");
        assert_eq!(upsert(&mut w, World::agent(&neighbour), &key, json!({})), row, "{wall}: the neighbour finds the row");
        let passed = |v: &str| command("thing.report", json!({ "thing": row, "version": v, "check": { "name": "ci", "passed": true, "version": v } }));
        w.ok(World::agent(&mine), passed("1"));
        assert_eq!(w.item(&item).state, ItemState::Closed, "{wall}: the premise");

        let before = item_json(&w, &item);
        let by_report = w.ok(World::agent(&neighbour), command("thing.report", json!({ "thing": row, "version": "2" })));
        assert_eq!(thing(&w, &row).version.as_deref(), Some("2"), "{wall}: the neighbour's report is taken");
        let by_upsert = w.ok(World::agent(&neighbour), command("thing.upsert", json!({ "key": key, "kind": "pull_request", "source": "git", "version": "3" })));
        assert_eq!(thing(&w, &row).version.as_deref(), Some("3"), "{wall}: the neighbour's upsert is taken");
        for (how, bumped) in [("report", &by_report), ("upsert", &by_upsert)] {
            assert_eq!(sent_back(bumped, &item), 0, "{wall}: a neighbour's {how} told the item's Hive");
            assert!(events_of(&bumped.events, EventKind::ItemReopened).is_empty(), "{wall}: a neighbour's {how} reopened it");
        }
        assert_eq!(item_json(&w, &item), before, "{wall}: a neighbour's new version re-pinned or reopened it");
        let kept = w.item(&item);
        assert_eq!((kept.state, kept.round, pinned_to(&kept)), (ItemState::Closed, 0, Some("1")), "{wall}");

        // Those who may change it re-pin and reopen it, and its Hive hears:
        // catching up to the version the neighbour reported first (the row
        // is at 3 now), and on a version new to the row.
        let mut by = vec![
            ("its own project's thread", World::agent(&mine)),
            ("the member", w.member()),
            ("the hub", Actor::Hub),
            ("someone outside", Actor::Outside { name: "ci".into() }),
        ];
        if wall == "open" {
            by.push(("a thread at Home", World::agent(&home)));
            by.push(("a workspace routine", workspace.clone()));
        }
        let mut at = 3;
        for (who, actor) in by {
            for front_run in [true, false] {
                let how = if front_run { "caught up after a neighbour's report" } else { "on a new version" };
                if front_run && at > 3 {
                    // The neighbour gets to the next version first.
                    at += 1;
                    let before = item_json(&w, &item);
                    w.ok(World::agent(&neighbour), command("thing.report", json!({ "thing": row, "version": at.to_string() })));
                    assert_eq!(item_json(&w, &item), before, "{wall}: {who}: a neighbour's front-run re-pinned or reopened it");
                } else if !front_run {
                    at += 1;
                }
                let next = at.to_string();
                let round = w.item(&item).round;
                let bumped = w.ok(actor.clone(), command("thing.report", json!({ "thing": row, "version": next })));
                let now = w.item(&item);
                assert_eq!((now.state, now.round, pinned_to(&now)), (ItemState::Open, round + 1, Some(next.as_str())), "{wall}: {who} {how}: re-pins and reopens it");
                assert_eq!(sent_back(&bumped, &item), 1, "{wall}: {who} {how}: its Hive is told");
                // Closed again, on that version, for the next.
                w.ok(World::agent(&mine), command("thing.report", json!({ "thing": row, "check": { "name": "ci", "passed": true, "version": next } })));
                assert_eq!(w.item(&item).state, ItemState::Closed, "{wall}: {who} {how}: closed again");
            }
        }
    }
}

/// Review 1 P1-1 (`itm_01M9P2HPGC5ATWV60FP23B3X3N`): a neighbour on the
/// wall reports the next version of the shared row first (a front-run, or
/// a race between two projects watching one pull request). The pinned
/// check stays closed on its version, and a neighbour's replay does
/// nothing more; but the item's own project's report or upsert of that
/// same version, no longer new to the row, still re-pins it, reopens it
/// and tells its Hive, and its own replay changes nothing more. A report
/// of that version with a passed check for it re-pins, reopens and closes
/// it on that version in one go.
#[test]
fn an_owner_catches_up_a_pinned_check_a_neighbour_front_ran() {
    let (mut w, Walls { client_a, client_b, launch, office, .. }) = world();
    for (wall, own, other) in [("sealed", &client_a, &client_b), ("open", &launch, &office)] {
        let key = format!("git.example/{wall}/pull/71");
        let item = item_in(&mut w, own, "Pass the pinned check", &key, pinned("ci", "1"));
        let row = links(&w, &item)[0].clone();
        let mine = w.thread(Some(own), "Own work");
        let neighbour = w.thread(Some(other), "Next door");
        assert_eq!(upsert(&mut w, World::agent(&neighbour), &key, json!({})), row, "{wall}: the neighbour finds the row");
        let report_at = |v: &str| command("thing.report", json!({ "thing": row, "version": v }));
        let passed_at = |v: &str| command("thing.report", json!({ "thing": row, "version": v, "check": { "name": "ci", "passed": true, "version": v } }));
        let upsert_at = |v: &str| command("thing.upsert", json!({ "key": key, "kind": "pull_request", "source": "git", "version": v }));
        w.ok(World::agent(&mine), passed_at("1"));
        assert_eq!(w.item(&item).state, ItemState::Closed, "{wall}: the premise");

        for (how, bump, at) in [("thing.report", &report_at as &dyn Fn(&str) -> Command, "2"), ("thing.upsert", &upsert_at, "3")] {
            // The neighbour gets there first, and again.
            let before = item_json(&w, &item);
            let round = w.item(&item).round;
            for _ in 0..2 {
                let applied = w.ok(World::agent(&neighbour), bump(at));
                assert_eq!(sent_back(&applied, &item), 0, "{wall}: {how}: a neighbour told the item's Hive");
            }
            assert_eq!(thing(&w, &row).version.as_deref(), Some(at), "{wall}: {how}: the neighbour's version is taken");
            assert_eq!(item_json(&w, &item), before, "{wall}: {how}: a neighbour re-pinned or reopened it");

            // Its own project names the same version: it catches up.
            let caught = w.ok(World::agent(&mine), bump(at));
            let now = w.item(&item);
            assert_eq!((now.state, now.round, pinned_to(&now)), (ItemState::Open, round + 1, Some(at)), "{wall}: {how}: its own project's version did not catch it up");
            assert_eq!(sent_back(&caught, &item), 1, "{wall}: {how}: its Hive is told");

            // Its own replay changes nothing more.
            let again = w.ok(World::agent(&mine), bump(at));
            let now = w.item(&item);
            assert_eq!((now.state, now.round, pinned_to(&now)), (ItemState::Open, round + 1, Some(at)), "{wall}: {how}: a replay reopened it again");
            assert_eq!(sent_back(&again, &item), 0, "{wall}: {how}: a replay told its Hive again");
            assert!(events_of(&again.events, EventKind::ItemReopened).is_empty(), "{wall}: {how}");

            w.ok(World::agent(&mine), passed_at(at));
            assert_eq!(w.item(&item).state, ItemState::Closed, "{wall}: {how}: closed again on {at}");
        }

        // Front-run again; its own report of that version with a passed
        // check for it catches up and closes on it at once.
        let round = w.item(&item).round;
        w.ok(World::agent(&neighbour), report_at("4"));
        assert_eq!((w.item(&item).state, pinned_to(&w.item(&item)).map(str::to_owned)), (ItemState::Closed, Some("3".to_owned())), "{wall}: the premise");
        let caught = w.ok(World::agent(&mine), passed_at("4"));
        let now = w.item(&item);
        assert_eq!((now.state, now.round, pinned_to(&now)), (ItemState::Closed, round + 1, Some("4")), "{wall}: one report catches up and closes it");
        assert_eq!(now.proof.and_then(|p| p.version).as_deref(), Some("4"), "{wall}: closed on the version it caught up to");
        assert_eq!(sent_back(&caught, &item), 1, "{wall}: its Hive is told");
    }
}

/// An item that closed on a check naming no version, or on an event made
/// at a version, is still reopened by a neighbour's new version on the
/// shared row (no proof for an older version stands, invariant 11), but
/// quietly: the item's Hive is not told it was sent back. Its own
/// project's new version reopens it and tells its Hive. Alike by
/// `thing.report` and by `thing.upsert`.
#[test]
fn a_neighbours_new_version_reopens_unpinned_proofs_quietly() {
    let (mut w, Walls { client_a, client_b, launch, office, .. }) = world();
    for (wall, own, other) in [("sealed", &client_a, &client_b), ("open", &launch, &office)] {
        let key = format!("git.example/{wall}/pull/31");
        let on_check = item_in(&mut w, own, "Pass the check", &key, check("ci"));
        let on_event = item_in(&mut w, own, "Ship it", &key, ClosesOn::Event { pattern: "merged".into() });
        let row = links(&w, &on_check)[0].clone();
        let mine = w.thread(Some(own), "Own work");
        let neighbour = w.thread(Some(other), "Next door");
        assert_eq!(upsert(&mut w, World::agent(&neighbour), &key, json!({})), row, "{wall}: the neighbour finds the row");
        let close_both = |v: &str| command("thing.report", json!({ "thing": row, "version": v, "event": "merged", "check": { "name": "ci", "passed": true, "version": v } }));
        let items = [("check", &on_check), ("event", &on_event)];

        w.ok(World::agent(&mine), close_both("1"));
        for (what, item) in items {
            let closed = w.item(item);
            assert_eq!((closed.state, closed.proof.and_then(|p| p.version)), (ItemState::Closed, Some("1".to_owned())), "{wall}: {what}: the premise");
        }
        let bumped = w.ok(World::agent(&neighbour), command("thing.report", json!({ "thing": row, "version": "2" })));
        for (what, item) in items {
            let now = w.item(item);
            assert_eq!((now.state, now.round, now.proof.is_none()), (ItemState::Open, 1, true), "{wall}: {what}: a proof for an older version still stands");
            assert_eq!(sent_back(&bumped, item), 0, "{wall}: {what}: a neighbour's new version told the item's Hive");
        }

        w.ok(World::agent(&mine), close_both("2"));
        let bumped = w.ok(World::agent(&mine), command("thing.report", json!({ "thing": row, "version": "3" })));
        for (what, item) in items {
            let now = w.item(item);
            assert_eq!((now.state, now.round), (ItemState::Open, 2), "{wall}: {what}: its own project's new version reopens it");
            assert_eq!(sent_back(&bumped, item), 1, "{wall}: {what}: its own project's new version tells its Hive");
        }

        // The same by `thing.upsert`: a neighbour's new version reopens
        // quietly, its own project's tells its Hive.
        let upsert_at = |v: &str| command("thing.upsert", json!({ "key": key, "kind": "pull_request", "source": "git", "version": v }));
        w.ok(World::agent(&mine), close_both("3"));
        let bumped = w.ok(World::agent(&neighbour), upsert_at("4"));
        for (what, item) in items {
            let now = w.item(item);
            assert_eq!((now.state, now.round, now.proof.is_none()), (ItemState::Open, 3, true), "{wall}: {what}: a neighbour's upsert left a stale proof standing");
            assert_eq!(sent_back(&bumped, item), 0, "{wall}: {what}: a neighbour's upsert told the item's Hive");
        }
        w.ok(World::agent(&mine), close_both("4"));
        let bumped = w.ok(World::agent(&mine), upsert_at("5"));
        for (what, item) in items {
            let now = w.item(item);
            assert_eq!((now.state, now.round), (ItemState::Open, 4), "{wall}: {what}: its own project's upsert reopens it");
            assert_eq!(sent_back(&bumped, item), 1, "{wall}: {what}: its own project's upsert tells its Hive");
        }
    }
}

/// Work of one project waiting on the event `deployed`: a thread's own
/// wake, a wake the member set on an item, `item.file`'s own wake on an
/// item that closes on the event, an item parked until it, and an item's
/// wait on it. Each item is about `key`, another thing than the one
/// reported, so a report closes none of them.
struct Armed {
    thread: ThreadId,
    thread_wake: WakeId,
    item_wake: WakeId,
    filed_wake: WakeId,
    parked: ItemId,
    waiting: ItemId,
}

fn arm(w: &mut World, project: &ProjectId, thread: &ThreadId, key: &str) -> Armed {
    let thread_wake: WakeId = made(&w.ok(World::agent(thread), wake_on(thread, "deployed")));
    let noted = item_in(w, project, "Print the notes", key, ClosesOn::Manual);
    let set = WakeSet { id: None, target: WakeTarget::Item { item: noted }, due_at: None, event: Some("deployed".into()) };
    let item_wake: WakeId = made(&w.ok(w.member(), Command::WakeSet(set)));
    let filed = item_in(w, project, "Tag the release", key, ClosesOn::Event { pattern: "deployed".into() });
    let filed_wake = w
        .store
        .all::<Wake>()
        .unwrap()
        .into_iter()
        .find(|wake| matches!(&wake.target, WakeTarget::Item { item } if *item == filed) && wake.event.as_deref() == Some("deployed"))
        .expect("item.file sets a wake on what the item closes on")
        .id;
    let parked = item_in(w, project, "Tell the press", key, ClosesOn::Manual);
    w.ok(w.member(), Command::ItemPark(ItemPark { item: parked.clone(), until: None, event: Some("deployed".into()), epoch: None }));
    assert_eq!(w.item(&parked).state, ItemState::Later, "the premise: parked");
    let waiting = item_in(w, project, "Ship after the deploy", key, ClosesOn::Manual);
    w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: waiting.clone() }, on: WaitOn::Event { pattern: "deployed".into() }, why: "Goes on once deployed.".into(), stuck_after: None }));
    Armed { thread: thread.clone(), thread_wake, item_wake, filed_wake, parked, waiting }
}

impl Armed {
    fn wakes(&self) -> [(&'static str, &WakeId); 3] {
        [("its thread's wake", &self.thread_wake), ("an item's wake", &self.item_wake), ("item.file's own wake", &self.filed_wake)]
    }

    fn untouched(&self, w: &World, what: &str) {
        for (which, wake) in self.wakes() {
            assert_eq!(wake_row(w, wake).state, WakeState::Pending, "{what}: {which} fired");
        }
        assert_eq!(w.item(&self.parked).state, ItemState::Later, "{what}: a parked item came back");
        assert!(waits_open(w, &self.waiting, "deployed"), "{what}: a wait resolved");
        assert!(woken(w, &self.thread).is_empty(), "{what}: the thread was told");
    }

    fn fired(&self, w: &World, what: &str) {
        for (which, wake) in self.wakes() {
            assert_eq!(wake_row(w, wake).state, WakeState::Fired, "{what}: {which} did not fire");
        }
        assert_eq!(w.item(&self.parked).state, ItemState::Open, "{what}: the parked item did not come back");
        assert!(!waits_open(w, &self.waiting, "deployed"), "{what}: the wait did not resolve");
        assert_eq!(woken(w, &self.thread).len(), 1, "{what}: the thread was not told");
    }
}

/// `itm_01M9P2HPGC5ATWV60FP23B3X3N`: another project on the thing's wall
/// (another project in the same sealed compartment, or another open one)
/// reporting an event, on the shared row or on a row it made itself, and
/// its project's routine doing the same, fire none of the first project's
/// wakes (its threads', its items', `item.file`'s own, a parked item's)
/// nor a thread at Home's, resolve none of its waits, and tell none of its
/// threads anything of the thing. The first project's own thread fires
/// them (and still no thread at Home's).
#[test]
fn a_neighbours_event_wakes_and_resolves_nothing_of_another_project() {
    let (mut w, Walls { client_a, client_b, launch, office, .. }) = world();
    let home = w.thread(None, "Setting up");
    let home_wake: WakeId = made(&w.ok(World::agent(&home), wake_on(&home, "deployed")));
    for (wall, own, other) in [("sealed", &client_a, &client_b), ("open", &launch, &office)] {
        let key = format!("git.example/{wall}/pull/41");
        let shared = item_in(&mut w, own, "Ship the release", &key, ClosesOn::Manual);
        let row = links(&w, &shared)[0].clone();
        let mine = w.thread(Some(own), "Own work");
        let neighbour = w.thread(Some(other), "Next door");
        assert_eq!(upsert(&mut w, World::agent(&neighbour), &key, json!({})), row, "{wall}: the neighbour finds the row");
        let its_own = upsert(&mut w, World::agent(&neighbour), &format!("git.example/{wall}/pull/42"), json!({ "title": "Next door's words" }));
        let next_door = running_check(&mut w, json!({ "kind": "project", "project": other }));
        let armed = arm(&mut w, own, &mine, &format!("git.example/{wall}/pull/43"));

        for (how, by, on) in [
            ("the neighbour, on the shared row", World::agent(&neighbour), &row),
            ("the neighbour, on a row it made", World::agent(&neighbour), &its_own),
            ("the neighbour's routine", next_door, &row),
        ] {
            let applied = w.ok(by, command("thing.report", json!({ "thing": on, "event": "deployed" })));
            let what = format!("{wall}: {how}");
            armed.untouched(&w, &what);
            assert_eq!(wake_row(&w, &home_wake).state, WakeState::Pending, "{what}: woke a thread at Home");
            assert!(woken(&w, &home).is_empty(), "{what}: told a thread at Home");
            assert!(events_of(&applied.events, EventKind::WakeFired).is_empty(), "{what}: {:?}", applied.events);
            assert!(events_of(&applied.events, EventKind::ItemWaitResolved).is_empty(), "{what}: {:?}", applied.events);
        }

        w.ok(World::agent(&mine), command("thing.report", json!({ "thing": row, "event": "deployed" })));
        armed.fired(&w, &format!("{wall}: its own project's thread"));
        let told = woken(&w, &mine);
        let first = format!("Your wake {} fired: the event `deployed` arrived on ", armed.thread_wake);
        assert!(told[0].text.starts_with(&first) && told[0].text.ends_with(&format!("({row}).")), "{wall}: {}", told[0].text);
        assert!(told.iter().all(|m| !m.text.contains("Next door's words") && !m.text.contains(its_own.as_str())), "{wall}: {told:?}");
        assert_eq!(wake_row(&w, &home_wake).state, WakeState::Pending, "{wall}: a project's thread woke a thread at Home");
    }
}

/// On the thing's wall, an event fires the wakes and resolves the waits of
/// work its reporter may change: its own project's thread and routine
/// (not a thread at Home's), and a thread at Home, a workspace routine,
/// the member, the hub and someone outside (a thread at Home's too). A
/// thread wakes a helper under it and the thread it helps, whatever their
/// projects, and no other project's thread.
#[test]
fn an_event_wakes_what_its_reporter_may_change() {
    let (mut w, Walls { launch, office, .. }) = world();
    let row = member_upsert(&mut w, "git.example/open/pull/51", json!({ "title": "The release" }));
    let home = w.thread(None, "Setting up");
    let mine = w.thread(Some(&launch), "Own work");
    let own_routine = running_check(&mut w, json!({ "kind": "project", "project": launch }));
    let workspace = running_check(&mut w, json!({ "kind": "workspace" }));
    let cases = [
        ("its own project's thread", World::agent(&mine), false),
        ("its own project's routine", own_routine, false),
        ("a thread at Home", World::agent(&home), true),
        ("a workspace routine", workspace, true),
        ("the member", w.member(), true),
        ("the hub", Actor::Hub, true),
        ("someone outside", Actor::Outside { name: "ci".into() }, true),
    ];
    for (n, (who, by, wakes_home)) in cases.into_iter().enumerate() {
        let worker = w.thread(Some(&launch), "Waits on the deploy");
        let armed = arm(&mut w, &launch, &worker, &format!("git.example/open/pull/{}", 60 + n));
        let home_wake: WakeId = made(&w.ok(World::agent(&home), wake_on(&home, "deployed")));
        w.ok(by, command("thing.report", json!({ "thing": row, "event": "deployed" })));
        armed.fired(&w, who);
        let want = if wakes_home { WakeState::Fired } else { WakeState::Pending };
        assert_eq!(wake_row(&w, &home_wake).state, want, "{who}: a thread at Home's wake");
    }

    // A helper in another project and the thread it helps wake each other;
    // the helper wakes none of its parent's project's other threads.
    let parent = w.thread(Some(&launch), "Leads");
    let aide = helper_of(&mut w, &parent, Some(&office), "Looks it up");
    let beside = w.thread(Some(&launch), "Beside");
    let wake = |w: &mut World, thread: &ThreadId| -> WakeId { made(&w.ok(World::agent(thread), wake_on(thread, "deployed"))) };
    let (parent_wake, aide_wake, beside_wake) = (wake(&mut w, &parent), wake(&mut w, &aide), wake(&mut w, &beside));
    w.ok(World::agent(&aide), command("thing.report", json!({ "thing": row, "event": "deployed" })));
    assert_eq!(wake_row(&w, &aide_wake).state, WakeState::Fired, "a helper wakes itself");
    assert_eq!(wake_row(&w, &parent_wake).state, WakeState::Fired, "a helper wakes the thread it helps");
    assert_eq!(wake_row(&w, &beside_wake).state, WakeState::Pending, "a helper of another project woke its parent's neighbour");
    let aide_wake = wake(&mut w, &aide);
    w.ok(World::agent(&parent), command("thing.report", json!({ "thing": row, "event": "deployed" })));
    assert_eq!(wake_row(&w, &aide_wake).state, WakeState::Fired, "a thread wakes a helper under it");
    assert_eq!(wake_row(&w, &beside_wake).state, WakeState::Fired, "a thread wakes its own project's thread");
}

// ------------------------------------------------ proofs and routines by wall

/// The actor an item's proof names.
fn proved_by(w: &World, item: &ItemId) -> Option<Actor> {
    w.item(item).proof.map(|p| p.by)
}

/// `itm_01M9GX07CGGAR7M88WTC6VH4Z3` (#6030 N4, Review 1 N2): what a report
/// closes and reopens is on the thing's wall alone, and the proof names
/// the reporter whose sight and side were weighed. A sealed thread's
/// report (an event, at a version), and a sealed project's Check routine's
/// passed check, close only their own wall's items, so neither one's id
/// ever lands in an open item's `proof.by`; the open side's reports close
/// and reopen only the open items, leaving the sealed proofs as they were.
/// A workspace routine stands on the open wall: the sealed row reads as
/// one that is not there to it, and its report closes the open item only.
#[test]
fn a_proof_names_its_reporter_and_never_crosses_a_wall() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let inside = w.thread(Some(&client_a), "Client A release");
    let outside = w.thread(Some(&launch), "Poster release");
    let merged = ClosesOn::Event { pattern: "merged".into() };
    let sealed_tag = item_in(&mut w, &client_a, "Tag the vault release", KEY, merged.clone());
    let open_tag = item_in(&mut w, &launch, "Tag the poster release", KEY, merged);
    let (sealed, open) = (links(&w, &sealed_tag)[0].clone(), links(&w, &open_tag)[0].clone());
    assert_ne!(sealed, open, "the premise: a row per wall");
    let report = |row: &ThingId, more: Value| {
        let mut args = json!({ "thing": row });
        for (field, value) in more.as_object().cloned().unwrap_or_default() {
            args[field] = value;
        }
        command("thing.report", args)
    };

    // The sealed side's event closes its own item, by its own name.
    w.ok(World::agent(&inside), report(&sealed, json!({ "event": "merged", "version": "1" })));
    assert_eq!(w.item(&sealed_tag).state, ItemState::Closed);
    assert_eq!(proved_by(&w, &sealed_tag), Some(World::agent(&inside)));
    assert_eq!((w.item(&open_tag).state, proved_by(&w, &open_tag)), (ItemState::Open, None), "a sealed report closed an open item");

    // The open side's closes its own, and the sealed proof stands.
    w.ok(World::agent(&outside), report(&open, json!({ "event": "merged", "version": "1" })));
    assert_eq!(proved_by(&w, &open_tag), Some(World::agent(&outside)));
    assert_eq!(proved_by(&w, &sealed_tag), Some(World::agent(&inside)), "an open report rewrote a sealed proof");

    // A new version reopens its own wall's item only, either way.
    let sealed_before = item_json(&w, &sealed_tag);
    w.ok(World::agent(&outside), report(&open, json!({ "version": "2" })));
    assert_eq!(w.item(&open_tag).state, ItemState::Open, "the open side's own new version reopens its item");
    assert_eq!(item_json(&w, &sealed_tag), sealed_before, "an open version reopened a sealed item");
    let open_before = item_json(&w, &open_tag);
    w.ok(World::agent(&inside), report(&sealed, json!({ "version": "2" })));
    assert_eq!(w.item(&sealed_tag).state, ItemState::Open, "the sealed side's own new version reopens its item");
    assert_eq!(item_json(&w, &open_tag), open_before, "a sealed version touched an open item");

    // A passed check: a sealed project's Check routine closes its own
    // wall's item, by the routine's name.
    let ci_key = "git.example/vault/pull/8";
    let sealed_ci = item_in(&mut w, &client_a, "Pass the vault check", ci_key, check("ci"));
    let open_ci = item_in(&mut w, &launch, "Pass the poster check", ci_key, check("ci"));
    let (sealed_row, open_row) = (links(&w, &sealed_ci)[0].clone(), links(&w, &open_ci)[0].clone());
    let passed = json!({ "check": { "name": "ci", "passed": true } });
    let own = running_check(&mut w, json!({ "kind": "project", "project": client_a }));
    w.ok(own.clone(), report(&sealed_row, passed.clone()));
    assert_eq!(w.item(&sealed_ci).state, ItemState::Closed);
    assert_eq!(proved_by(&w, &sealed_ci), Some(own.clone()));
    assert_eq!((w.item(&open_ci).state, proved_by(&w, &open_ci)), (ItemState::Open, None), "a sealed routine closed an open item");

    // A workspace routine stands on the open wall: the sealed row is not
    // there to it, and its report closes the open item alone.
    let workspace = running_check(&mut w, json!({ "kind": "workspace" }));
    let no_thing: ThingId = ghost("thg");
    let refused = w.refused(workspace.clone(), report(&sealed_row, passed.clone()));
    let missing = w.refused(workspace.clone(), report(&no_thing, passed.clone()));
    read_alike(RowKind::Thing, &refused, sealed_row.as_str(), &missing, no_thing.as_str(), "a workspace routine on a sealed row");
    w.ok(workspace.clone(), report(&open_row, passed));
    assert_eq!(proved_by(&w, &open_ci), Some(workspace));
    assert_eq!(proved_by(&w, &sealed_ci), Some(own), "a workspace routine rewrote a sealed proof");
}

/// `itm_01M9GX07CGGAR7M88WTC6VH4Z3` (#6030 N4, Review 2 m1 and N1): a
/// sealed project's Check routine reporting an event on its own wall's row
/// wakes its own project's thread, told that row's name, and nothing open
/// or in another compartment. A workspace routine stands on the open
/// wall, as its sight (`of_work(None)`) and `event_in_reach` have it: its
/// report on the open row wakes the open thread and never the sealed
/// one, whose wake stays pending, told nothing.
#[test]
fn a_routines_event_wakes_only_its_own_wall() {
    let (mut w, Walls { client_a, client_c, launch, .. }) = world();
    let sealed = member_upsert(&mut w, KEY, json!({ "project": client_a, "title": "Rotate the vault keys" }));
    let open = member_upsert(&mut w, KEY, json!({ "title": "Print the posters" }));
    let other = member_upsert(&mut w, KEY, json!({ "project": client_c, "title": "Client C keys" }));
    assert!(sealed != open && open != other && sealed != other, "the premise: a row per wall");
    let inside = w.thread(Some(&client_a), "Client A release");
    let outside = w.thread(Some(&launch), "Poster release");
    let elsewhere = w.thread(Some(&client_c), "Client C release");
    let set = |w: &mut World, thread: &ThreadId| -> WakeId { made(&w.ok(World::agent(thread), wake_on(thread, "deployed"))) };
    let (inside_wake, outside_wake, elsewhere_wake) = (set(&mut w, &inside), set(&mut w, &outside), set(&mut w, &elsewhere));
    let deployed = |row: &ThingId| command("thing.report", json!({ "thing": row, "event": "deployed" }));

    let own = running_check(&mut w, json!({ "kind": "project", "project": client_a }));
    let applied = w.ok(own, deployed(&sealed));
    assert_eq!(wake_row(&w, &inside_wake).state, WakeState::Fired, "its own project's thread");
    assert_eq!(wake_row(&w, &outside_wake).state, WakeState::Pending, "an open thread");
    assert_eq!(wake_row(&w, &elsewhere_wake).state, WakeState::Pending, "another compartment's thread");
    let told = woken(&w, &inside);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].text, format!("Your wake {inside_wake} fired: the event `deployed` arrived on `Rotate the vault keys` ({sealed})."));
    let queued = events_of(&applied.events, EventKind::ThreadMessageQueued);
    assert!(queued.iter().all(|e| e.row.id == inside.as_str()), "{queued:?}");
    assert!(woken(&w, &outside).is_empty() && woken(&w, &elsewhere).is_empty());

    let inside_wake = set(&mut w, &inside);
    let workspace = running_check(&mut w, json!({ "kind": "workspace" }));
    w.refused(workspace.clone(), deployed(&sealed));
    w.ok(workspace, deployed(&open));
    assert_eq!(wake_row(&w, &outside_wake).state, WakeState::Fired, "the open thread");
    assert_eq!(wake_row(&w, &inside_wake).state, WakeState::Pending, "a workspace routine woke a sealed thread");
    assert_eq!(wake_row(&w, &elsewhere_wake).state, WakeState::Pending, "a workspace routine woke another compartment's thread");
    let told = woken(&w, &outside);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].text, format!("Your wake {outside_wake} fired: the event `deployed` arrived on `Print the posters` ({open})."));
    assert_eq!(woken(&w, &inside).len(), 1, "the sealed thread was told more");
    assert!(woken(&w, &inside).iter().all(|m| !m.text.contains("Print the posters") && !m.text.contains(open.as_str())));
}

// ------------------------------------------------- answer closes by wall

/// `itm_01MA3CCX92PNJFH993YQYGMDNX` (#13349 N1): an ask `thread` raises,
/// handed to its project's Hive, which is named back.
fn ask_of(w: &mut World, thread: &ThreadId) -> (AskId, ThreadId) {
    let ask: AskId = made(&w.ok(World::agent(thread), question(thread, None)));
    let hive = w.ask(&ask).for_hive.clone().expect("the premise: a worker's ask goes to its Hive");
    (ask, hive)
}

fn answer_with(ask: &AskId, text: &str) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Text { text: text.into() }, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// A filing under a new outcome of `project`, closing on `closes_on`.
fn closing_filing(w: &mut World, project: &ProjectId, title: &str, closes_on: ClosesOn) -> ItemFile {
    let outcome = w.outcome(project, "Answers");
    let mut file = item_under(&outcome, title);
    file.closes_on = closes_on;
    file
}

fn on_answer(ask: &AskId) -> ClosesOn {
    ClosesOn::Answer { ask: Some(ask.clone()) }
}

/// The member is told plainly that the ask is across the wall.
fn told_across_wall(refused: &Rejected, what: &str) {
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
    assert!(refused.to_string().contains("sealed compartment's wall"), "{what}: {refused}");
}

/// `closes_on: answer` holds to the wall `ask.answered:<ask>` reaches: an
/// item closes on an ask's answer only on the ask's own wall. The member
/// filing an open item on a sealed ask, or a sealed item on an open one, is
/// told why; a thread is refused as by an ask that is not there, word for
/// word. On one wall, the answer closes the item and its proof names the
/// answerer, a sealed Hive's id staying on the sealed side.
#[test]
fn an_item_closes_on_an_answer_only_on_the_asks_wall() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let inside = w.thread(Some(&client_a), "Client A release");
    let outside = w.thread(Some(&launch), "Poster release");
    let (sealed_ask, sealed_hive) = ask_of(&mut w, &inside);
    let (open_ask, open_hive) = ask_of(&mut w, &outside);
    let asks_before = (serde_json::to_value(w.ask(&sealed_ask)).unwrap(), serde_json::to_value(w.ask(&open_ask)).unwrap());

    // The member, across the wall either way: told, nothing filed.
    let items_before = w.store.all::<Item>().unwrap().len();
    for (project, ask, what) in [(&launch, &sealed_ask, "an open item on a sealed ask"), (&client_a, &open_ask, "a sealed item on an open ask")] {
        let file = closing_filing(&mut w, project, "Book the venue", on_answer(ask));
        let refused = w.refused(w.member(), Command::ItemFile(file));
        told_across_wall(&refused, what);
    }
    // A thread across the wall: as by no ask at all.
    let ghost_ask: AskId = ghost("ask");
    let mut own = owed_by(&outside, "Book the venue", None);
    own.closes_on = on_answer(&sealed_ask);
    let kept = w.refused(World::agent(&outside), Command::ItemFile(own.clone()));
    own.closes_on = on_answer(&ghost_ask);
    let missing = w.refused(World::agent(&outside), Command::ItemFile(own));
    read_alike(RowKind::Ask, &kept, sealed_ask.as_str(), &missing, ghost_ask.as_str(), "an open thread's item on a sealed ask");
    assert_eq!(w.store.all::<Item>().unwrap().len(), items_before, "nothing filed across the wall");
    assert_eq!((serde_json::to_value(w.ask(&sealed_ask)).unwrap(), serde_json::to_value(w.ask(&open_ask)).unwrap()), asks_before, "the asks as they were");

    // On one wall: filed, and the answer closes it by the answerer's name.
    let sealed_file = closing_filing(&mut w, &client_a, "Book the vault venue", on_answer(&sealed_ask));
    let sealed_item = w.file(w.member(), sealed_file).0;
    let open_file = closing_filing(&mut w, &launch, "Book the poster venue", on_answer(&open_ask));
    let open_item = w.file(w.member(), open_file).0;
    w.ok(World::agent(&sealed_hive), answer_with(&sealed_ask, "The vault hall."));
    assert_eq!(w.item(&sealed_item).state, ItemState::Closed);
    assert_eq!(proved_by(&w, &sealed_item), Some(World::agent(&sealed_hive)));
    assert_eq!((w.item(&open_item).state, proved_by(&w, &open_item)), (ItemState::Open, None), "a sealed answer closed an open item");
    assert_eq!(w.ask(&sealed_ask).proved, vec![sealed_item.clone()]);
    w.ok(World::agent(&open_hive), answer_with(&open_ask, "The east hall."));
    assert_eq!(proved_by(&w, &open_item), Some(World::agent(&open_hive)));
    assert_eq!(w.ask(&open_ask).proved, vec![open_item]);
    assert_eq!(proved_by(&w, &sealed_item), Some(World::agent(&sealed_hive)), "an open answer rewrote a sealed proof");
}

/// An owed item that closes on an answer never moves across the wall from
/// the ask: neither one naming its ask, nor one closing on its own ask's
/// answer (`closes_on: {"kind": "answer"}`). The member is told why and the
/// item stays as it was; a move that keeps it on the ask's wall goes on.
#[test]
fn an_item_closing_on_an_answer_never_moves_across_the_asks_wall() {
    let (mut w, Walls { client_a, client_b, launch, office, .. }) = world();
    let outside = w.thread(Some(&launch), "Poster release");
    let inside = w.thread(Some(&client_a), "Client A release");
    let (open_ask, _) = ask_of(&mut w, &outside);
    let (sealed_ask, _) = ask_of(&mut w, &inside);
    let open_file = closing_filing(&mut w, &launch, "Book the poster venue", on_answer(&open_ask));
    let named = w.file(w.member(), open_file).0;
    let sealed_file = closing_filing(&mut w, &client_a, "Book the vault venue", on_answer(&sealed_ask));
    let sealed_named = w.file(w.member(), sealed_file).0;
    // An item closing on its own ask: the open thread asks about it.
    let own_file = closing_filing(&mut w, &launch, "Pick the paper", ClosesOn::Answer { ask: None });
    let own = w.file(w.member(), own_file).0;
    let mut about = match question(&outside, None) {
        Command::AskRaise(raise) => raise,
        other => panic!("{other:?}"),
    };
    about.item = Some(own.clone());
    let own_ask: AskId = made(&w.ok(World::agent(&outside), Command::AskRaise(about)));
    let move_to = |item: &ItemId, project: &ProjectId| command("item.move", json!({ "item": item, "project": project }));

    for (item, to, what) in [(&named, &client_a, "an open item on an open ask into a sealed project"), (&own, &client_a, "an item on its own open ask into a sealed project"), (&sealed_named, &launch, "a sealed item on a sealed ask into an open project")] {
        let before = item_json(&w, item);
        let refused = w.refused(w.member(), move_to(item, to));
        told_across_wall(&refused, what);
        assert_eq!(item_json(&w, item), before, "{what}: as it was");
    }
    // On the ask's own wall, it moves.
    w.ok(w.member(), move_to(&named, &office));
    w.ok(w.member(), move_to(&sealed_named, &client_b));
    assert_eq!(w.item(&named).project, Some(office));
    assert_eq!(w.item(&sealed_named).project, Some(client_b));
    assert_eq!(w.ask(&own_ask).state, AskState::Open, "the premise: its ask is still open");
    assert_eq!(w.item(&own).project, Some(launch));
}

/// Defense in depth: rows from before `item.file` and `item.move` held an
/// answer close to the ask's wall (here made by sealing a project after the
/// filing) never let an answer close across the wall. The answer leaves
/// the item across the wall owed, with no proof, and the ask's `proved`
/// without it, either way; the member's `item.close` with that answer as
/// proof is refused. The item on the ask's own wall closes as before.
#[test]
fn an_answer_never_closes_a_legacy_item_across_the_wall() {
    let (mut w, Walls { a, launch, office, .. }) = world();
    let at_launch = w.thread(Some(&launch), "Poster release");
    let at_office = w.thread(Some(&office), "Desk plan");
    let (launch_ask, launch_hive) = ask_of(&mut w, &at_launch);
    let (office_ask, office_hive) = ask_of(&mut w, &at_office);
    // Filed while both projects are open.
    let f = closing_filing(&mut w, &launch, "Book the poster venue", on_answer(&office_ask));
    let open_on_sealed = w.file(w.member(), f).0;
    let f = closing_filing(&mut w, &office, "Order the desks", on_answer(&launch_ask));
    let sealed_on_open = w.file(w.member(), f).0;
    let f = closing_filing(&mut w, &office, "Plan the desks", on_answer(&office_ask));
    let same_wall = w.file(w.member(), f).0;
    // The office is sealed after: its ask, and the item filed there, now
    // sit across the wall from the launch's.
    w.ok(w.member(), command("project.set_compartment", json!({ "project": office, "compartment": a })));

    // The sealed Hive answers; the member's hand close of the open item
    // with that answer as proof is refused.
    w.ok(World::agent(&office_hive), answer_with(&office_ask, "Hall B."));
    let refused = w.refused(w.member(), close_on(&open_on_sealed, json!({ "kind": "answer", "ask": office_ask })));
    told_across_wall(&refused, "a hand close of an open item by a sealed ask's answer");

    // The sealed Hive's answer closed its own wall's item alone.
    assert_eq!(w.item(&same_wall).state, ItemState::Closed);
    assert_eq!(proved_by(&w, &same_wall), Some(World::agent(&office_hive)));
    assert_eq!((w.item(&open_on_sealed).state, proved_by(&w, &open_on_sealed)), (ItemState::Open, None), "a sealed answer closed an open item");
    assert_eq!(w.ask(&office_ask).proved, vec![same_wall.clone()], "an open item in a sealed ask's proved");

    // The open Hive's answer leaves the sealed item owed, and its ask
    // proves nothing.
    w.ok(World::agent(&launch_hive), answer_with(&launch_ask, "The east hall."));
    assert_eq!((w.item(&sealed_on_open).state, proved_by(&w, &sealed_on_open)), (ItemState::Open, None), "an open answer closed a sealed item");
    assert!(w.ask(&launch_ask).proved.is_empty(), "a sealed item in an open ask's proved: {:?}", w.ask(&launch_ask).proved);
}

// ------------------------ answer closes by sight (#13349 Step 4: P2-1, P2-2)

fn move_to(item: &ItemId, project: &ProjectId) -> Command {
    command("item.move", json!({ "item": item, "project": project }))
}

/// The member files `file` closing on `ask` across a wall: told, nothing filed.
fn member_told_at_file(w: &mut World, mut file: ItemFile, ask: &AskId, what: &str) {
    let before = w.store.all::<Item>().unwrap().len();
    file.closes_on = on_answer(ask);
    let refused = w.refused(w.member(), Command::ItemFile(file));
    told_across_wall(&refused, what);
    assert_eq!(w.store.all::<Item>().unwrap().len(), before, "{what}: nothing filed");
}

/// The member's move of `item` to `to` is refused, told why, and the item
/// is as it was.
fn member_told_at_move(w: &mut World, item: &ItemId, to: &ProjectId, what: &str) {
    let before = item_json(w, item);
    let refused = w.refused(w.member(), move_to(item, to));
    told_across_wall(&refused, what);
    assert_eq!(item_json(w, item), before, "{what}: as it was");
}

/// The item is still owed with no proof, and the ask's `proved` leaves it out.
fn left_owed(w: &World, item: &ItemId, ask: &AskId, what: &str) {
    assert_eq!((w.item(item).state, proved_by(w, item)), (ItemState::Open, None), "{what}: closed across the wall");
    assert!(!w.ask(ask).proved.contains(item), "{what}: in the ask's proved: {:?}", w.ask(ask).proved);
}

/// A projectless helper straddling `open`'s root and `sealed`'s helper.
fn projectless_straddler(w: &mut World, open: &ProjectId, sealed: &ProjectId, title: &str) -> ThreadId {
    let root = w.thread(Some(open), &format!("{title}: the open root"));
    let sealed_helper = helper_of(w, &root, Some(sealed), &format!("{title}: the sealed helper"));
    helper_of(w, &sealed_helper, None, title)
}

/// An ask `thread` raises, whoever (if anyone) it is handed to.
fn raised_by(w: &mut World, thread: &ThreadId) -> AskId {
    made(&w.ok(World::agent(thread), question(thread, None)))
}

/// Sealed compartment to sealed compartment (A and C): no pairing at
/// filing, at a move, nor by an answer to a row from before (its project
/// moved from A to C after the filing).
#[test]
fn an_answer_never_pairs_two_sealed_compartments() {
    let (mut w, Walls { a, c, client_a, client_b, client_c, .. }) = world();
    let in_a = w.thread(Some(&client_a), "Client A release");
    let in_c = w.thread(Some(&client_c), "Client C release");
    let (ask_a, hive_a) = ask_of(&mut w, &in_a);
    let (ask_c, _) = ask_of(&mut w, &in_c);

    let f = closing_filing(&mut w, &client_c, "Book the C venue", ClosesOn::Manual);
    member_told_at_file(&mut w, f, &ask_a, "a C item on an A ask");
    let f = closing_filing(&mut w, &client_a, "Book the A venue", ClosesOn::Manual);
    member_told_at_file(&mut w, f, &ask_c, "an A item on a C ask");

    let f = closing_filing(&mut w, &client_a, "Book the A hall", on_answer(&ask_a));
    let on_a = w.file(w.member(), f).0;
    member_told_at_move(&mut w, &on_a, &client_c, "an A item on an A ask into C");
    w.ok(w.member(), move_to(&on_a, &client_b));

    // A row from before: filed in A, its project then moved into C.
    let annex = w.project("Client A annex");
    w.ok(w.member(), command("project.set_compartment", json!({ "project": annex, "compartment": a })));
    let f = closing_filing(&mut w, &annex, "Book the annex hall", on_answer(&ask_a));
    let legacy = w.file(w.member(), f).0;
    w.ok(w.member(), command("project.set_compartment", json!({ "project": annex, "compartment": c })));
    w.ok(World::agent(&hive_a), answer_with(&ask_a, "The A hall."));
    assert_eq!(proved_by(&w, &on_a), Some(World::agent(&hive_a)));
    left_owed(&w, &legacy, &ask_a, "a C item on an A ask");
    assert_eq!(w.ask(&ask_a).proved, vec![on_a]);
}

/// Two projectless straddlers, one with a side in A (PS_A), one in C
/// (PS_C): each is on no wall (`Wall::Straddle`), and neither sees the
/// other's ask, so an item PS_C owes never closes on PS_A's ask: refused
/// at filing, and left owed by an answer to a row from before (both open
/// then). PS_A's own item on its own ask is filed and closes. An item of
/// PS_A's moving into a project no longer sees PS_A's ask, so the move is
/// refused. An ask whose asking thread is gone (no project) pairs with
/// nothing.
#[test]
fn an_answer_never_pairs_two_straddlers() {
    let (mut w, Walls { a, c, client_a, client_c, launch, office, .. }) = world();
    let ps_a = projectless_straddler(&mut w, &launch, &client_a, "Errands for Client A");
    let ps_c = projectless_straddler(&mut w, &office, &client_c, "Errands for Client C");
    let q = raised_by(&mut w, &ps_a);
    assert_eq!(w.ask(&q).project, None, "the premise: a straddler's ask is in no project");

    member_told_at_file(&mut w, owed_by(&ps_c, "Fetch the C files", None), &q, "PS_C's item on PS_A's ask");
    let mut own = owed_by(&ps_a, "Fetch the A files", None);
    own.closes_on = on_answer(&q);
    let own = w.file(w.member(), own).0;
    member_told_at_move(&mut w, &own, &launch, "PS_A's item on its own ask into an open project");

    // An ask whose asking thread is gone, in no project: nothing pairs.
    let gone = w.thread(None, "Gone soon");
    let orphan = raised_by(&mut w, &gone);
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: gone }.into()));
    let before = w.store.all::<Item>().unwrap().len();
    let mut f = owed_by(&ps_c, "Fetch the orphan files", None);
    f.closes_on = on_answer(&orphan);
    let refused = w.refused(w.member(), Command::ItemFile(f));
    assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "a straddler's item on a gone thread's ask: {refused:?}");
    assert_eq!(w.store.all::<Item>().unwrap().len(), before, "nothing filed");

    // Rows from before: two projectless helpers, all open, then each
    // sealed under its own compartment.
    let d = w.project("Client D");
    let e = w.project("Client E");
    let ps_d = projectless_straddler(&mut w, &launch, &d, "Errands for Client D");
    let ps_e = projectless_straddler(&mut w, &office, &e, "Errands for Client E");
    let q_d = raised_by(&mut w, &ps_d);
    let mut theirs = owed_by(&ps_e, "Fetch the E files", None);
    theirs.closes_on = on_answer(&q_d);
    let theirs = w.file(w.member(), theirs).0;
    let mut mine = owed_by(&ps_d, "Fetch the D files", None);
    mine.closes_on = on_answer(&q_d);
    let mine = w.file(w.member(), mine).0;
    w.ok(w.member(), command("project.set_compartment", json!({ "project": d, "compartment": a })));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": e, "compartment": c })));
    w.ok(w.member(), answer_with(&q_d, "The D files."));
    left_owed(&w, &theirs, &q_d, "PS_E's item on PS_D's ask");
    assert_eq!(w.item(&mine).state, ItemState::Closed, "PS_D's own item on its own ask");
    assert_eq!(w.ask(&q_d).proved, vec![mine]);
}

/// The account a sign-in names, kept for `reach`, needing a sign-in again:
/// the record's sign-in, in no project, on no thread or item.
fn sign_in_kept(w: &mut World, account: &str, reach: Reach) -> AskId {
    w.account(account);
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: account.into() }, reach: Some(reach), force: true, inherit: false }));
    w.hub(Command::HubAccountLearned(AccountLearned { account: account.into(), learned: Learned::SignIn { cause: "token expired".into() } })).unwrap();
    let ask = w
        .store
        .all::<Ask>()
        .unwrap()
        .into_iter()
        .find(|ask| ask.state == AskState::Open && ask.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { account: Some(name), .. } if name == account)))
        .expect("the record's sign-in");
    assert_eq!((&ask.project, &ask.thread, &ask.item), (&None, &None, &None), "the premise: placed by its account alone");
    ask.id
}

fn signed_in(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Given { kept: None, secret: None, saved: None, fresh: false, how_kept: None, replace: false, kept_for: None }, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn only(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, ..Reach::nowhere() }
}

fn compartments(compartments: &[&CompartmentId]) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: compartments.iter().map(|c| (*c).clone()).collect() }, ..Reach::nowhere() }
}

/// A sign-in placed by an account kept for compartment A alone is A's:
/// an open or a C item is refused on it at filing and at a move, and an A
/// item is filed, moves within A and closes on its answer, while a row
/// from before (its project moved into C) is left owed.
#[test]
fn a_sign_in_kept_for_one_compartment_closes_that_compartments_items_alone() {
    let (mut w, Walls { a, c, client_a, client_b, client_c, launch, .. }) = world();
    let q = sign_in_kept(&mut w, "Client A key", compartments(&[&a]));
    let annex = w.project("Client A annex");
    w.ok(w.member(), command("project.set_compartment", json!({ "project": annex, "compartment": a })));

    for (project, what) in [(&launch, "an open item on an A sign-in"), (&client_c, "a C item on an A sign-in")] {
        let f = closing_filing(&mut w, project, "Renew the key", ClosesOn::Manual);
        member_told_at_file(&mut w, f, &q, what);
    }
    let f = closing_filing(&mut w, &client_a, "Renew the A key", on_answer(&q));
    let on_a = w.file(w.member(), f).0;
    let f = closing_filing(&mut w, &annex, "Renew the annex key", on_answer(&q));
    let legacy = w.file(w.member(), f).0;
    member_told_at_move(&mut w, &on_a, &launch, "an A item on an A sign-in into an open project");
    member_told_at_move(&mut w, &on_a, &client_c, "an A item on an A sign-in into C");
    w.ok(w.member(), move_to(&on_a, &client_b));

    w.ok(w.member(), command("project.set_compartment", json!({ "project": annex, "compartment": c })));
    w.ok(w.member(), signed_in(&q));
    assert_eq!(w.item(&on_a).state, ItemState::Closed);
    left_owed(&w, &legacy, &q, "a C item on an A sign-in");
    assert_eq!(w.ask(&q).proved, vec![on_a]);
}

/// A sign-in placed only by an account kept for work on two walls (an
/// open project and a sealed one, or two sealed compartments) is seen from
/// both, so an item on either would put its id in the ask's `proved`
/// across the wall: refused for both sides, and a row from before (the
/// account widened after the filing) is left owed. A thread that sees the
/// ask is refused as by an ask that is not there, word for word, past the
/// guard (`setting::guard` lets it by: it sees the ask).
#[test]
fn a_sign_in_kept_for_two_walls_closes_nothing() {
    let (mut w, Walls { a, c, client_a, client_c, launch, .. }) = world();
    let open_and_a = sign_in_kept(&mut w, "Launch and Client A key", only(&[&launch, &client_a]));
    let a_and_c = sign_in_kept(&mut w, "A and C key", compartments(&[&a, &c]));
    for (project, q, what) in [
        (&launch, &open_and_a, "an open item on an open-and-A sign-in"),
        (&client_a, &open_and_a, "an A item on an open-and-A sign-in"),
        (&client_a, &a_and_c, "an A item on an A-and-C sign-in"),
        (&client_c, &a_and_c, "a C item on an A-and-C sign-in"),
    ] {
        let f = closing_filing(&mut w, project, "Renew the shared key", ClosesOn::Manual);
        member_told_at_file(&mut w, f, q, what);
    }

    // A thread of A that sees the sign-in: past the guard, refused as by
    // no ask at all.
    let in_a = w.thread(Some(&client_a), "Client A release");
    let ghost_ask: AskId = ghost("ask");
    let mut own = owed_by(&in_a, "Renew the shared key", None);
    own.closes_on = on_answer(&open_and_a);
    let kept = w.refused(World::agent(&in_a), Command::ItemFile(own.clone()));
    own.closes_on = on_answer(&ghost_ask);
    let missing = w.refused(World::agent(&in_a), Command::ItemFile(own));
    read_alike(RowKind::Ask, &kept, open_and_a.as_str(), &missing, ghost_ask.as_str(), "an A thread's item on an open-and-A sign-in");

    // A row from before: the key was A's alone when the item was filed.
    let q = sign_in_kept(&mut w, "Widened key", only(&[&client_a]));
    let f = closing_filing(&mut w, &client_a, "Renew the widened key", on_answer(&q));
    let legacy = w.file(w.member(), f).0;
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: "Widened key".into() }, reach: Some(only(&[&launch, &client_a])), force: true, inherit: false }));
    w.ok(w.member(), signed_in(&q));
    left_owed(&w, &legacy, &q, "an A item on a sign-in widened to open work");
    assert!(w.ask(&q).proved.is_empty());
}

/// An item closes on no ask raised in a conversation the assistant holds
/// from its work (`assistant::holds_from`): the owner's assistant's ask
/// pairs with no item of a project's work, at filing nor at a move.
#[test]
fn an_answer_never_closes_work_on_a_held_conversations_ask() {
    let (mut w, Walls { launch, .. }) = world();
    let assistant = owners_assistant(&mut w);
    let q = raised_by(&mut w, &assistant);
    let f = closing_filing(&mut w, &launch, "Book the dinner", ClosesOn::Manual);
    member_told_at_file(&mut w, f, &q, "a project's item on the assistant's ask");
    // A work thread does not see the ask at all: refused as nothing.
    let worker = w.thread(Some(&launch), "Poster release");
    let mut own = owed_by(&worker, "Book the dinner", None);
    own.closes_on = on_answer(&q);
    let refused = w.refused(World::agent(&worker), Command::ItemFile(own));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask), "{refused:?}");
    // The assistant's own item on its own ask is filed, and never moves
    // into a project's work.
    let mut his = owed_by(&assistant, "Book the dinner", None);
    his.closes_on = on_answer(&q);
    let his = w.file(w.member(), his).0;
    member_told_at_move(&mut w, &his, &launch, "the assistant's item on his ask into a project");
}

const SENDBLUE: &str = "dev.pill.sendblue";
const LINE: &str = "imessage";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The member's own iMessage line with his assistant on it, and the
/// assistant's thread it opens (as `item_sight_unified.rs`).
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: LINE.into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text(LINE, at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// `closes_on: {"kind": "answer"}` (no ask named: its own ask's answer)
/// from a row from before: an open thread asked about an item whose
/// project was sealed after. The answer leaves it owed, and the ask's
/// `proved` without it.
#[test]
fn an_answer_never_closes_a_legacy_own_ask_item_across_the_wall() {
    let (mut w, Walls { a, launch, office, .. }) = world();
    let outside = w.thread(Some(&launch), "Poster release");
    let f = closing_filing(&mut w, &office, "Pick the desks", ClosesOn::Answer { ask: None });
    let own = w.file(w.member(), f).0;
    let mut about = match question(&outside, None) {
        Command::AskRaise(raise) => raise,
        other => panic!("{other:?}"),
    };
    about.item = Some(own.clone());
    let q: AskId = made(&w.ok(World::agent(&outside), Command::AskRaise(about)));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": office, "compartment": a })));
    w.ok(w.member(), answer_with(&q, "The oak desks."));
    left_owed(&w, &own, &q, "an office item on its own ask, raised from the open launch");
}

/// A draft's `then` item closes once the draft is sent (`hub.answer_used`)
/// only while the answer still reaches it: one moved across the wall from
/// the ask after the answer stays owed, and the ask proves nothing. One
/// still on the ask's side closes.
#[test]
fn a_sent_drafts_then_item_closes_only_on_the_asks_wall() {
    let (mut w, Walls { client_a, office, .. }) = world();
    // Its role may write text that goes outside.
    let drafting = w.role("drafting", |role| role.drafts_outward = true);
    let writer = w.thread_in(&office, &drafting, "Supplier letters");
    let draft = |w: &mut World, recipient: &str, then: &ItemId| -> AskId {
        let part = NewPart {
            id: Some("reply".into()),
            spec: PartSpec::Draft { recipient: recipient.into(), text: "We accept clause 9.".into(), quoted: String::new(), then: Some(then.clone()), messages: Vec::new() },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        };
        made(&w.ok(
            World::agent(&writer),
            Command::AskRaise(AskRaise {
                deliverables: Vec::new(),
                retention_sources: Default::default(),
                kept_media: Vec::new(),
                project: None,
                id: None,
                item: None,
                thread: Some(writer.clone()),
                to: None,
                title: format!("Send this to {recipient}?"),
                attachments: Vec::new(),
                blocking: false,
                gate: None,
                gates: Vec::new(),
                parts: vec![part],
                together: false,
                brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
                blocks: Vec::new(),
            }),
        ))
    };
    let yes = |ask: &AskId| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "reply".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None });
    let sent = |ask: &AskId, recipient: &str| Command::HubAnswerUsed(AnswerUse { ask: ask.clone(), part: "reply".into(), draft: Some(DraftSent { recipient: recipient.into(), text: "We accept clause 9.".into() }), spend: None, last_message: None, unapplied: None });

    let f = closing_filing(&mut w, &office, "Answer the supplier", ClosesOn::Manual);
    let stays = w.file(w.member(), f).0;
    let f = closing_filing(&mut w, &office, "Answer the other supplier", ClosesOn::Manual);
    let moved = w.file(w.member(), f).0;
    let to_stays = draft(&mut w, "Dana Reyes", &stays);
    let to_moved = draft(&mut w, "Sam Ortiz", &moved);
    w.ok(w.member(), yes(&to_stays));
    w.ok(w.member(), yes(&to_moved));
    w.ok(w.member(), move_to(&moved, &client_a));

    w.hub(sent(&to_moved, "Sam Ortiz")).unwrap();
    left_owed(&w, &moved, &to_moved, "a draft's then item moved into A");
    assert!(w.ask(&to_moved).proved.is_empty());
    w.hub(sent(&to_stays, "Dana Reyes")).unwrap();
    assert_eq!(w.item(&stays).state, ItemState::Closed);
    assert_eq!(w.ask(&to_stays).proved, vec![stays]);
}

/// `item.move` (m1): an open ask about the item that no thread asked (the
/// member's) follows it across the wall, as the hub places it again in the
/// same change; a named ask that was withdrawn holds nothing back; one a
/// thread asked about it still refuses (`an_item_closing_on_an_answer_never_moves_across_the_asks_wall`).
#[test]
fn a_move_follows_the_asks_that_go_with_the_item() {
    let (mut w, Walls { client_a, launch, .. }) = world();
    let f = closing_filing(&mut w, &launch, "Pick the paper", ClosesOn::Answer { ask: None });
    let own = w.file(w.member(), f).0;
    let mut about = match question(&w.thread(Some(&launch), "Poster release"), None) {
        Command::AskRaise(raise) => raise,
        other => panic!("{other:?}"),
    };
    about.thread = None;
    about.item = Some(own.clone());
    let members: AskId = made(&w.ok(w.member(), Command::AskRaise(about)));
    assert_eq!(w.ask(&members).project.as_ref(), Some(&launch), "the premise: placed with its item");
    w.ok(w.member(), move_to(&own, &client_a));
    assert_eq!(w.item(&own).project.as_ref(), Some(&client_a));
    assert_eq!(w.ask(&members).project.as_ref(), Some(&client_a), "the ask followed its item");

    let outside = w.thread(Some(&launch), "Flyer release");
    let (named, _) = ask_of(&mut w, &outside);
    let f = closing_filing(&mut w, &launch, "Book the poster venue", on_answer(&named));
    let item = w.file(w.member(), f).0;
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: named.clone(), note: String::new() }));
    w.ok(w.member(), move_to(&item, &client_a));
    assert_eq!(w.item(&item).project.as_ref(), Some(&client_a));
}

/// Review 2 P2-1: a move weighs only the asks that reached the item where
/// it was. The owner's assistant's ask about a launch item (`closes_on:
/// {"kind": "answer"}`) never reached it (held from work), so it neither
/// holds back a move by a launch thread, to another outcome of launch or
/// into the office, nor is named to that thread; its answer still leaves
/// the item owed.
#[test]
fn a_move_never_weighs_an_ask_that_never_reached_the_item() {
    let (mut w, Walls { launch, office, .. }) = world();
    let assistant = owners_assistant(&mut w);
    let worker = w.thread(Some(&launch), "Poster release");
    let f = closing_filing(&mut w, &launch, "Pick the paper", ClosesOn::Answer { ask: None });
    let item = w.file(w.member(), f).0;
    let mut about = match question(&assistant, None) {
        Command::AskRaise(raise) => raise,
        other => panic!("{other:?}"),
    };
    about.item = Some(item.clone());
    let held: AskId = made(&w.ok(World::agent(&assistant), Command::AskRaise(about)));
    assert_eq!(w.ask(&held).item.as_ref(), Some(&item), "the premise: the assistant asks about the work item");

    let other = w.outcome(&launch, "Paper picked");
    w.ok(World::agent(&worker), command("item.move", json!({ "item": item, "outcome": other })));
    assert_eq!(w.item(&item).outcome.as_ref(), Some(&other));
    w.ok(World::agent(&worker), move_to(&item, &office));
    assert_eq!(w.item(&item).project.as_ref(), Some(&office));

    w.ok(w.member(), answer_with(&held, "The cream stock."));
    left_owed(&w, &item, &held, "a work item on the assistant's ask");
    assert!(w.ask(&held).proved.is_empty());
}

/// D1: an item on a sign-in kept for Client A alone (`only [client_a]`, no
/// threads outside projects, no lines) never moves to Client B, though it
/// stays inside compartment A: Client B's work is not told of the key, so
/// the answer would no longer reach it. The member is told why.
#[test]
fn an_item_on_a_key_kept_for_one_project_never_moves_within_its_compartment() {
    let (mut w, Walls { client_a, client_b, .. }) = world();
    let q = sign_in_kept(&mut w, "Client A's own key", only(&[&client_a]));
    let f = closing_filing(&mut w, &client_a, "Renew Client A's key", on_answer(&q));
    let item = w.file(w.member(), f).0;
    member_told_at_move(&mut w, &item, &client_b, "an item on a Client A key into Client B");
    let refused = w.refused(w.member(), move_to(&item, &client_b));
    assert!(refused.to_string().contains("or its key or connection is kept for other work"), "the member is told the key is kept for other work: {refused}");
    w.ok(w.member(), signed_in(&q));
    assert_eq!(w.item(&item).state, ItemState::Closed, "on its key's own project it closes");
}

/// Review 2b N1: inside compartment A, a Client A thread whose root is in
/// Client B sees a Client A item (`closes_on: {"kind": "answer"}`) but not
/// the sign-in about it on a key kept for Client A alone (its work reaches
/// Client B too). Its move of the item into Client B is still refused, as
/// the answer would no longer reach it there, but names no ask: neither
/// as a row that is not there nor in the words. Within Client A the move
/// goes ahead, and the answer still closes the item.
#[test]
fn a_move_never_names_an_ask_the_mover_does_not_see() {
    let (mut w, Walls { client_a, client_b, .. }) = world();
    let account = "Client A's own key";
    w.account(account);
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: account.into() }, reach: Some(only(&[&client_a])), force: true, inherit: false }));
    let f = closing_filing(&mut w, &client_a, "Renew Client A's key", ClosesOn::Answer { ask: None });
    let item = w.file(w.member(), f).0;
    let part = json!({ "id": "p1", "kind": "connect", "account": account });
    let raise = Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: None,
        to: None,
        title: "Sign in to Client A's key".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: Brief { context: "The key expired: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    });
    let q: AskId = made(&w.ok(w.member(), raise));
    assert_eq!((w.ask(&q).item.as_ref(), w.ask(&q).project.as_ref()), (Some(&item), Some(&client_a)), "the premise: a sign-in about the item, placed with it");

    let root = w.thread(Some(&client_b), "Client B release");
    let mover = helper_of(&mut w, &root, Some(&client_a), "Client A errands");
    let before = item_json(&w, &item);
    let refused = w.refused(World::agent(&mover), move_to(&item, &client_b));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "refused, as no row that is not there: {refused:?}");
    assert!(!refused.to_string().contains(q.as_str()), "the ask's id is never named to the mover: {refused}");
    assert!(!format!("{refused:?}").contains(q.as_str()), "the ask's id is never named to the mover: {refused:?}");
    assert_eq!(item_json(&w, &item), before, "the item is as it was");

    let other = w.outcome(&client_a, "Keys renewed");
    w.ok(World::agent(&mover), command("item.move", json!({ "item": item, "outcome": other })));
    assert_eq!(w.item(&item).outcome.as_ref(), Some(&other));
    w.ok(w.member(), signed_in(&q));
    assert_eq!(w.item(&item).state, ItemState::Closed, "on its key's own project it closes");
}
