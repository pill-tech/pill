//! Every command that names an item by its id, and every row an item is
//! filed or moved under, is refused alike for one that is not there and
//! one kept from the caller (`setting::guard`'s `items_and_placement_seen`,
//! `routine::may_act` for a routine's run): across a sealed compartment
//! either way, owed by a removed sealed helper (fails closed), or owed by a
//! conversation the assistant holds from the caller. The refusal reads word
//! for word as the one for a ghost id, names the row given, and leaves the
//! item as it was. `thing.unlink` is left to its own answer, which reads
//! the same for both already.
//!
//! An item is named by its id in more than `item.*`: a wake set on it, a
//! party to an agent-to-agent message, the task a routine turns in, and the
//! item an `item.close` proves, and the item a draft closes once it is
//! sent (`ask.raise`'s `Draft.then`); an ask is named by the proof that
//! closes an item; a thread by the claim a routine's filing makes. Each is checked
//! the same way. A straddler sees no project's work, its own project's
//! included, only an item it alone owes outside projects.
//!
//! A sign-in ask (`ask.raise`'s `Connect` part) names a connection or an
//! account: one kept for a sealed compartment the thread is outside reads
//! as a ghost one, so no ask is raised that its own asker is then kept
//! from, and no answer to it tells the two apart.
//!
//! `itm_01M9H24XZ6KTW1KTGK6EG45A3V` (`#6089` L1/L2/L3),
//! `itm_01M9R6TEN3HPTC39TD184FYFHH` (`#10667` P2-3).
//!
//! Run with `cargo test -p pill-record --test sealed_things sealed_item_commands_guard::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";
const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";
const GHOST_PROJECT: &str = "prj_01JD0000000000000000000000";
const GHOST_OUTCOME: &str = "out_01JD0000000000000000000000";
const GHOST_ROLE: &str = "rol_01JD0000000000000000000000";
const GHOST_PLACE: &str = "plc_01JD0000000000000000000000";
const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const GHOST_ROUTINE: &str = "rtn_01JD0000000000000000000000";
const HOUR: Millis = 3_600_000;

fn ghost<T: std::str::FromStr>(id: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    id.parse().unwrap()
}

fn seal(w: &mut World, projects: &[&ProjectId], name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
}

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The refusal reads as no row of `kind`, naming the id it was given, and
/// word for word as the one for a ghost id.
fn read_alike(kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, kind: RowKind, what: &str) {
    for (refused, id) in [(kept, kept_id), (missing, missing_id)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, kind, "{what}: {refused:?}");
                assert_eq!(row.id, id, "{what}: the refusal names another row than the one given");
            }
            other => panic!("{what}: refused as {other:?}, not as no {kind:?}"),
        }
    }
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(missing_id, "<id>"),
        "{what}: a kept row and a missing one read apart"
    );
}

/// A helper of `root`, started by the member, in `project` or outside any.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// An item owed by a thread, filed by the member.
fn owed_by(w: &mut World, thread: &ThreadId, title: &str) -> ItemId {
    let mut file = item_under(&ghost(GHOST_OUTCOME), title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    w.file(w.member(), file).0
}

fn snapshot(w: &World, item: &ItemId) -> serde_json::Value {
    let mut row = serde_json::to_value(w.item(item)).unwrap();
    row["rev"] = json!(null);
    row
}

fn raise_on(item: &ItemId, title: &str) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: if title.is_empty() {
            Vec::new()
        } else {
            vec![NewPart {
                id: None,
                spec: PartSpec::Text { question: "What should it say?".into(), multiline: false, initial: String::new(), placeholder: String::new() },
                required: true,
                recommended: None,
                on: None,
                blocks: Vec::new(),
                when: None,
            }]
        },
        together: false,
        brief: pill_proto::ask::Brief { context: "Client A's contract review needs the clause numbered before it is sent back.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// A `To send` ask on no item whose one draft, to `recipient`, closes
/// `item` once it is sent (`Draft.then`).
fn draft_then_to(recipient: &str, item: &ItemId, title: &str) -> Command {
    let Command::AskRaise(mut raise) = raise_on(item, title) else { unreachable!() };
    raise.item = None;
    raise.parts = vec![NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: recipient.into(), text: "Hi".into(), quoted: String::new(), then: Some(item.clone()), messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }];
    Command::AskRaise(raise)
}

fn raise_draft_then(item: &ItemId, title: &str) -> Command {
    draft_then_to("alex@example.com", item, title)
}

/// Every command that names `target`, valid and not, as `me` (in `own`)
/// would send it.
fn commands(target: &ItemId, me: &ThreadId, own: Option<&ProjectId>, mine: &ItemId, thing: &ThingId) -> Vec<(String, Command)> {
    let t = target;
    let mut out: Vec<(&str, Command)> = vec![
        ("item.drop", command("item.drop", json!({ "item": t, "note": "Not needed." }))),
        ("item.drop, empty note", command("item.drop", json!({ "item": t, "note": "" }))),
        ("item.reopen", command("item.reopen", json!({ "item": t, "note": "Again." }))),
        ("item.reopen, empty note", command("item.reopen", json!({ "item": t, "note": "" }))),
        ("item.hold", command("item.hold", json!({ "item": t, "holder": { "kind": "none" } }))),
        ("item.hold, stale epoch", command("item.hold", json!({ "item": t, "holder": { "kind": "agent" }, "epoch": 99 }))),
        ("item.wait", command("item.wait", json!({ "item": t, "on": [{ "on": { "kind": "time", "at": 9_999_999_999_999i64 } }] }))),
        ("item.wait, on nothing", command("item.wait", json!({ "item": t, "on": [] }))),
        ("item.park", command("item.park", json!({ "item": t, "until": 9_999_999_999_999i64 }))),
        ("item.park, with nothing", command("item.park", json!({ "item": t }))),
        ("item.resume", command("item.resume", json!({ "item": t }))),
        ("item.rank", command("item.rank", json!({ "item": t, "rank": "000100" }))),
        ("item.claim", command("item.claim", json!({ "item": t, "lease": HOUR }))),
        ("item.claim, bad lease", command("item.claim", json!({ "item": t, "lease": 0 }))),
        ("item.renew", command("item.renew", json!({ "item": t, "lease": HOUR }))),
        ("item.renew, bad lease", command("item.renew", json!({ "item": t, "lease": -5 }))),
        ("item.release", command("item.release", json!({ "item": t }))),
        ("item.close", command("item.close", json!({ "item": t, "proof": { "kind": "manual", "note": "Done." } }))),
        ("item.close, empty note", command("item.close", json!({ "item": t, "proof": { "kind": "manual", "note": "" } }))),
        ("item.stuck", command("item.stuck", json!({ "item": t, "reason": "Blocked." }))),
        ("item.stuck, empty reason", command("item.stuck", json!({ "item": t, "reason": "" }))),
        ("item.update", command("item.update", json!({ "item": t, "title": "Retitled", "body": "A spec." }))),
        ("item.update, empty title", command("item.update", json!({ "item": t, "title": "" }))),
        ("item.update, no field", command("item.update", json!({ "item": t }))),
        ("item.move, nowhere", command("item.move", json!({ "item": t }))),
        ("item.file, waiting on it", command("item.file", json!({ "thread": me, "title": "After that", "waits_on": [{ "on": { "kind": "item", "item": t } }] }))),
        ("item.file, empty title", command("item.file", json!({ "thread": me, "title": "", "waits_on": [{ "on": { "kind": "item", "item": t } }] }))),
        ("wait.add, as waiter", command("wait.add", json!({ "waiter": { "kind": "item", "item": t }, "on": { "kind": "time", "at": 9_999_999_999_999i64 } }))),
        ("wait.add, as waited on", command("wait.add", json!({ "waiter": { "kind": "item", "item": mine }, "on": { "kind": "item", "item": t } }))),
        ("wait.remove", command("wait.remove", json!({ "waiter": { "kind": "item", "item": t }, "on": { "kind": "time", "at": 1 } }))),
        ("wait.remove, as waited on", command("wait.remove", json!({ "waiter": { "kind": "item", "item": mine }, "on": { "kind": "item", "item": t } }))),
        ("hold.set, held", command("hold.set", json!({ "reason": "Later.", "releases": { "kind": "go" }, "items": [t] }))),
        ("hold.set, released by it", command("hold.set", json!({ "reason": "Later.", "releases": { "kind": "item", "item": t }, "items": [mine] }))),
        ("hold.set, empty reason", command("hold.set", json!({ "reason": "", "releases": { "kind": "go" }, "items": [t] }))),
        ("thing.link", command("thing.link", json!({ "item": t, "thing": thing }))),
        ("ask.raise", raise_on(t, "Which clause?")),
        ("ask.raise, no parts", raise_on(t, "")),
        ("ask.raise, draft then", raise_draft_then(t, "Send update?")),
        ("ask.raise, draft then, empty title", raise_draft_then(t, "")),
        ("pr.link", command("pr.link", json!({ "repo": "acme/site", "number": 7, "item": t }))),
        ("pr.link, bad repo", command("pr.link", json!({ "repo": "", "number": 0, "item": t }))),
    ];
    if let Some(own) = own {
        out.push(("item.move, into its own project", command("item.move", json!({ "item": t, "project": own }))));
    }
    let mut create = new_thread(own, "Worker");
    create.claim_item = Some(t.clone());
    out.push(("thread.create, claiming it", Command::ThreadCreate(create.clone())));
    create.title = String::new();
    out.push(("thread.create, claiming it, no title", Command::ThreadCreate(create)));
    out.into_iter().map(|(what, c)| (what.to_owned(), c)).collect()
}

/// What a placement names, kept and ghost, the kept id, the ghost id and
/// the kind of row the refusal names.
type Case = (&'static str, serde_json::Value, serde_json::Value, String, &'static str, RowKind);

/// The caller reaches the item: whatever its command's own rules answer,
/// never that the row is not there.
fn reaches(w: &mut World, by: Actor, command: Command, what: &str) {
    let sent = w.send(by, command);
    assert!(!matches!(sent, Err(Rejected::NotFound { .. })), "{what}: {sent:?}");
}

struct Walls {
    client_a: ProjectId,
    client_b: ProjectId,
    rival: ProjectId,
    launch: ProjectId,
    autumn: ProjectId,
}

/// Client A and Client B share one sealed compartment; Rival sits in
/// another sealed one; Spring launch and Autumn are open.
fn walls(w: &mut World) -> Walls {
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    seal(w, &[&client_a, &client_b], "Clients");
    let rival = w.project("Rival");
    seal(w, &[&rival], "Rival");
    let launch = w.project("Spring launch");
    let autumn = w.project("Autumn");
    Walls { client_a, client_b, rival, launch, autumn }
}

/// A caller: who, its thread, its project, and an item of its own it sees
/// (none: one is filed, owed by it).
type Caller<'a> = (&'a str, &'a ThreadId, Option<&'a ProjectId>, Option<&'a ItemId>);

/// Each caller's every item command on each kept item reads word for word
/// as on a ghost id, and the item is left as it was.
fn all_read_alike(w: &mut World, callers: &[Caller], kept: &[(&str, &ItemId)], thing: &ThingId) {
    let gone: ItemId = ghost(GHOST_ITEM);
    for (who, by, own, given) in callers {
        // An item of its own, to wait on and hold with.
        let mine = match given {
            Some(mine) => (*mine).clone(),
            None => owed_by(w, by, &format!("{who}'s own")),
        };
        for (whose, item) in kept {
            let before = snapshot(w, item);
            let items_before = w.store.all::<Item>().unwrap().len();
            let kept_cmds = commands(item, by, *own, &mine, thing);
            let gone_cmds = commands(&gone, by, *own, &mine, thing);
            for ((what, kept_cmd), (_, gone_cmd)) in kept_cmds.into_iter().zip(gone_cmds) {
                let label = format!("{who} → {whose}: {what}");
                let refused = w.refused(World::agent(by), kept_cmd);
                let missing = w.refused(World::agent(by), gone_cmd);
                read_alike(&refused, item.as_str(), &missing, GHOST_ITEM, RowKind::Item, &label);
            }
            assert_eq!(snapshot(w, item), before, "{who} → {whose}: the item is as it was");
            assert_eq!(w.store.all::<Item>().unwrap().len(), items_before, "{who} → {whose}: nothing was filed");
        }
    }
}

fn thing(w: &mut World) -> ThingId {
    made(&w.ok(w.member(), Command::ThingUpsert(ThingUpsert { id: None, key: "github:acme/site#7".into(), kind: "pr".into(), source: "github".into(), title: None, url: None, state: None, version: None, project: None })))
}

/// A straddler with an item only it owes: a sealed helper outside
/// projects, owing an item in none, that the member then moves into an
/// open project, so its sides are that open project and a sealed root.
fn straddler_of(w: &mut World, root: &ThreadId, project: &ProjectId) -> (ThreadId, ItemId) {
    let thread = helper_of(w, root, None, "Autumn notes");
    let mine = owed_by(w, &thread, "Autumn notes' own");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) }));
    assert_eq!(w.item(&mine).project, None, "its own item stays outside projects");
    (thread, mine)
}

/// Open callers (Home, an open project's worker and Hive) never reach a
/// sealed project's item, a sealed helper's, or one a removed sealed
/// helper owed (it fails closed); sealed callers never reach an open
/// project's item, another compartment's, or that orphan; a straddler (an
/// open project's helper under a sealed root) reaches neither side, nor
/// its own project's items.
#[test]
fn every_item_command_reads_a_kept_item_as_a_missing_one() {
    let mut w = World::new();
    let Walls { client_a, rival, launch, autumn, .. } = walls(&mut w);
    let thing = thing(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let sealed_root = w.thread(Some(&client_a), "Clause review");
    let sealed_helper = helper_of(&mut w, &sealed_root, None, "Clause notes");
    let helper_item = owed_by(&mut w, &sealed_helper, "Draft the note");
    let goner = helper_of(&mut w, &sealed_root, None, "Scratch");
    let orphan = owed_by(&mut w, &goner, "Scratch work");
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: goner.clone() }.into()));
    assert!(w.store.find::<Item>(orphan.as_str()).unwrap().is_some(), "the orphan is still in the record");
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let rival_out = w.outcome(&rival, "Bids");
    let rival_item = w.file(w.member(), item_under(&rival_out, "Bid")).0;

    let home = w.thread(None, "Setting up");
    let worker = w.thread(Some(&launch), "Print run");
    let hive = w.hive(&launch);
    let sealed = w.thread(Some(&client_a), "Clause 10");
    let other_vault = w.thread(Some(&rival), "Rival notes");
    w.hive(&autumn);
    let harvest = w.outcome(&autumn, "Harvest");
    let autumn_item = w.file(w.member(), item_under(&harvest, "Pick apples")).0;
    let (straddler, straddlers_own) = straddler_of(&mut w, &sealed_root, &autumn);

    all_read_alike(
        &mut w,
        &[("home", &home, None, None), ("worker", &worker, Some(&launch), None), ("hive", &hive, Some(&launch), None)],
        &[("sealed item", &secret), ("sealed helper's item", &helper_item), ("orphan", &orphan)],
        &thing,
    );
    all_read_alike(
        &mut w,
        &[("sealed thread", &sealed, Some(&client_a), None), ("sealed helper", &sealed_helper, None, None)],
        &[("open item", &open_item), ("rival item", &rival_item), ("orphan", &orphan)],
        &thing,
    );
    all_read_alike(&mut w, &[("another vault", &other_vault, Some(&rival), None)], &[("sealed item", &secret), ("open item", &open_item)], &thing);
    all_read_alike(
        &mut w,
        &[("straddler", &straddler, Some(&autumn), Some(&straddlers_own))],
        &[("sealed item", &secret), ("open item", &open_item), ("its own project's item", &autumn_item)],
        &thing,
    );
}

/// The pull: an open Hive, worker or Home thread moving a sealed item into
/// its own open project or outcome. The push: a sealed thread moving its
/// own sealed item out into an open project or outcome, and an open thread
/// moving an open item in behind the wall (a sealed outcome, a sealed
/// project, or a sealed outcome named with an open project). Each reads
/// word for word as for a missing row, and the item stays where it was.
#[test]
fn item_move_neither_pulls_a_sealed_item_out_nor_pushes_one_out() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let shelf = w.outcome(&launch, "Print");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let before = snapshot(&w, &secret);

    for (who, by) in [("hive", &hive), ("worker", &worker), ("home", &home)] {
        for (where_, args) in [("project", json!({ "project": launch })), ("outcome", json!({ "outcome": shelf }))] {
            let mut kept = args.clone();
            kept["item"] = json!(secret);
            let mut gone = args;
            gone["item"] = json!(GHOST_ITEM);
            let refused = w.refused(World::agent(by), command("item.move", kept));
            let missing = w.refused(World::agent(by), command("item.move", gone));
            read_alike(&refused, secret.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who} pulls into its {where_}"));
        }
    }
    assert_eq!(snapshot(&w, &secret), before, "the sealed item was not pulled");

    // The push in: an open item moved behind the wall, by its outcome
    // alone (its project read from it), by project, or by a sealed outcome
    // named with an open project.
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let open_before = snapshot(&w, &open_item);
    let move_ = |args: serde_json::Value| {
        let mut args = args;
        args["item"] = json!(open_item);
        command("item.move", args)
    };
    for (who, by) in [("hive", &hive), ("worker", &worker), ("home", &home)] {
        for (where_, kept, gone, kept_id, gone_id, kind) in [
            ("a sealed outcome", json!({ "outcome": vault }), json!({ "outcome": GHOST_OUTCOME }), vault.to_string(), GHOST_OUTCOME, RowKind::Outcome),
            ("a sealed project", json!({ "project": client_a }), json!({ "project": GHOST_PROJECT }), client_a.to_string(), GHOST_PROJECT, RowKind::Project),
            (
                "a sealed outcome under its open project",
                json!({ "outcome": vault, "project": launch }),
                json!({ "outcome": GHOST_OUTCOME, "project": launch }),
                vault.to_string(),
                GHOST_OUTCOME,
                RowKind::Outcome,
            ),
        ] {
            let refused = w.refused(World::agent(by), move_(kept));
            let missing = w.refused(World::agent(by), move_(gone));
            read_alike(&refused, &kept_id, &missing, gone_id, kind, &format!("{who} pushes an open item into {where_}"));
        }
    }
    assert_eq!(snapshot(&w, &open_item), open_before, "the open item was not pushed in");

    let sealed = w.thread(Some(&client_a), "Clause 10");
    let sealed_hive = w.hive(&client_a);
    for (who, by) in [("sealed worker", &sealed), ("sealed hive", &sealed_hive)] {
        let refused = w.refused(World::agent(by), command("item.move", json!({ "item": secret, "project": launch })));
        let missing = w.refused(World::agent(by), command("item.move", json!({ "item": secret, "project": GHOST_PROJECT })));
        read_alike(&refused, launch.as_str(), &missing, GHOST_PROJECT, RowKind::Project, &format!("{who} pushes into an open project"));
        let refused = w.refused(World::agent(by), command("item.move", json!({ "item": secret, "outcome": shelf })));
        let missing = w.refused(World::agent(by), command("item.move", json!({ "item": secret, "outcome": GHOST_OUTCOME })));
        read_alike(&refused, shelf.as_str(), &missing, GHOST_OUTCOME, RowKind::Outcome, &format!("{who} pushes into an open outcome"));
    }
    assert_eq!(snapshot(&w, &secret), before, "the sealed item was not pushed out");
}

/// Filing places an item only where the caller sees: an open or Home
/// thread never files under a sealed outcome, onto a sealed thread or
/// sealed helper, into a sealed project, for a sealed project's role, at a
/// place kept for one, or closing on its ask; a sealed thread or helper
/// never files into an open project, outcome or thread, nor another
/// compartment. Each reads word for word as for a missing row, and nothing
/// is filed.
#[test]
fn item_file_never_places_an_item_across_a_sealed_wall() {
    let mut w = World::new();
    let Walls { client_a, rival, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_helper = helper_of(&mut w, &sealed, None, "Clause notes");
    let sealed_role = w.project_role(&client_a, ProjectRole::Workhorse);
    let reach = Reach { projects: ProjectReach::Only { projects: vec![client_a.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    let vault_place: PlaceId = made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd { region: None, reach: Some(reach), kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Vault box".into(), location: Where::Here, at_once: 1, when_full: WhenFull::Queue }),
    ));
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let sealed_ask: AskId = made(&w.ok(World::agent(&sealed), raise_on(&secret, "Which clause?")));
    let shelf = w.outcome(&launch, "Print");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let rival_out = w.outcome(&rival, "Bids");

    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    let filing = |place: serde_json::Value| {
        let mut args = json!({ "title": "Peek" });
        for (k, v) in place.as_object().unwrap() {
            args[k] = v.clone();
        }
        command("item.file", args)
    };
    let open_cases = |me: &ThreadId| -> Vec<Case> {
        vec![
            ("sealed outcome", json!({ "outcome": vault }), json!({ "outcome": GHOST_OUTCOME }), vault.to_string(), GHOST_OUTCOME, RowKind::Outcome),
            ("sealed thread", json!({ "thread": sealed }), json!({ "thread": GHOST_THREAD }), sealed.to_string(), GHOST_THREAD, RowKind::Thread),
            ("sealed helper", json!({ "thread": sealed_helper }), json!({ "thread": GHOST_THREAD }), sealed_helper.to_string(), GHOST_THREAD, RowKind::Thread),
            ("sealed project", json!({ "project": client_a }), json!({ "project": GHOST_PROJECT }), client_a.to_string(), GHOST_PROJECT, RowKind::Project),
            ("sealed role", json!({ "thread": me, "holder": { "kind": "agent", "role": sealed_role } }), json!({ "thread": me, "holder": { "kind": "agent", "role": GHOST_ROLE } }), sealed_role.to_string(), GHOST_ROLE, RowKind::Role),
            ("sealed place", json!({ "thread": me, "place": vault_place }), json!({ "thread": me, "place": GHOST_PLACE }), vault_place.to_string(), GHOST_PLACE, RowKind::Place),
            ("sealed ask", json!({ "thread": me, "closes_on": { "kind": "answer", "ask": sealed_ask } }), json!({ "thread": me, "closes_on": { "kind": "answer", "ask": GHOST_ASK } }), sealed_ask.to_string(), GHOST_ASK, RowKind::Ask),
        ]
    };
    for (who, by) in [("home", &home), ("worker", &worker)] {
        for (what, kept, gone, kept_id, gone_id, kind) in open_cases(by) {
            let refused = w.refused(World::agent(by), filing(kept));
            let missing = w.refused(World::agent(by), filing(gone));
            read_alike(&refused, &kept_id, &missing, gone_id, kind, &format!("{who} files onto a {what}"));
            assert!(!refused.to_string().contains("Workhorse") && !refused.to_string().contains("Vault box"), "{who}, {what}: {refused}");
        }
    }
    let sealed_cases: Vec<Case> = vec![
        ("open project", json!({ "project": launch }), json!({ "project": GHOST_PROJECT }), launch.to_string(), GHOST_PROJECT, RowKind::Project),
        ("open outcome", json!({ "outcome": shelf }), json!({ "outcome": GHOST_OUTCOME }), shelf.to_string(), GHOST_OUTCOME, RowKind::Outcome),
        ("open thread", json!({ "thread": worker }), json!({ "thread": GHOST_THREAD }), worker.to_string(), GHOST_THREAD, RowKind::Thread),
        ("home thread", json!({ "thread": home }), json!({ "thread": GHOST_THREAD }), home.to_string(), GHOST_THREAD, RowKind::Thread),
        ("other vault's outcome", json!({ "outcome": rival_out }), json!({ "outcome": GHOST_OUTCOME }), rival_out.to_string(), GHOST_OUTCOME, RowKind::Outcome),
        ("other vault", json!({ "project": rival }), json!({ "project": GHOST_PROJECT }), rival.to_string(), GHOST_PROJECT, RowKind::Project),
    ];
    for (who, by) in [("sealed thread", &sealed), ("sealed helper", &sealed_helper)] {
        for (what, kept, gone, kept_id, gone_id, kind) in sealed_cases.clone() {
            let refused = w.refused(World::agent(by), filing(kept));
            let missing = w.refused(World::agent(by), filing(gone));
            read_alike(&refused, &kept_id, &missing, gone_id, kind, &format!("{who} files into an {what}"));
        }
    }
    assert_eq!(count(&w), before, "nothing was filed");
}

/// `item.hold` naming a sealed project's role on an open item reads as no
/// role, and never says the role's name back.
#[test]
fn item_hold_never_tells_a_sealed_roles_name() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let sealed_role = w.project_role(&client_a, ProjectRole::Workhorse);
    let shelf = w.outcome(&launch, "Print");
    let item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let worker = w.thread(Some(&launch), "Print run");
    let hold = |role: &str| command("item.hold", json!({ "item": item, "holder": { "kind": "agent", "role": role } }));
    let refused = w.refused(World::agent(&worker), hold(sealed_role.as_str()));
    let missing = w.refused(World::agent(&worker), hold(GHOST_ROLE));
    read_alike(&refused, sealed_role.as_str(), &missing, GHOST_ROLE, RowKind::Role, "a sealed holder role");
    let name = w.store.find::<Role>(sealed_role.as_str()).unwrap().unwrap().name;
    assert!(!format!("{refused} {refused:?}").contains(&name), "{refused}");
}

// The channel setup the assistant tests use: the built-in iMessage line,
// the member's own, with his assistant on it.

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn imessage(w: &mut World) {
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
            name: "iMessage".into(),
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
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
}

fn owners_assistant(w: &World) -> ThreadId {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// An item the owner's assistant owes is held from threads of work: a Home
/// thread and an open project's worker get the same answer for it, and for
/// filing onto the assistant's thread, as for ghost ids. The assistant
/// itself and its own helper still reach it.
#[test]
fn an_item_the_owners_assistant_owes_is_held_from_threads_of_work() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let thing = thing(&mut w);
    let owed = owed_by(&mut w, &assistant, "Book the dentist");
    let launch = w.project("Spring launch");
    let home = w.thread(None, "Setting up");
    let worker = w.thread(Some(&launch), "Print run");

    all_read_alike(&mut w, &[("home", &home, None, None), ("worker", &worker, Some(&launch), None)], &[("assistant's item", &owed)], &thing);
    for (who, by) in [("home", &home), ("worker", &worker)] {
        let refused = w.refused(World::agent(by), command("item.file", json!({ "thread": assistant, "title": "Peek" })));
        let missing = w.refused(World::agent(by), command("item.file", json!({ "thread": GHOST_THREAD, "title": "Peek" })));
        read_alike(&refused, assistant.as_str(), &missing, GHOST_THREAD, RowKind::Thread, &format!("{who} files onto the assistant"));
    }

    let helper = helper_of(&mut w, &assistant, None, "Look up hours");
    for (who, by) in [("assistant", &assistant), ("its helper", &helper)] {
        reaches(&mut w, World::agent(by), command("item.stuck", json!({ "item": owed, "reason": "The office is shut." })), &format!("{who} on the assistant's item"));
        reaches(&mut w, World::agent(by), command("item.file", json!({ "thread": assistant, "title": format!("{who}'s follow-up") })), &format!("{who} files onto the assistant"));
    }
}

/// `#80981` Minor 1: a helper that does not see the thread it helps (the
/// owner's assistant, helped from a project) is still told its id when it
/// renews the claim it works under without naming it, `thread` left out or
/// naming itself (`#82858` Minor 2), as its own claim of the item is told: naming it is the one way that renews it. A worker that
/// does not help the assistant is told only that a thread holds it.
#[test]
fn a_helper_renewing_its_unseen_parents_claim_is_told_which_thread_to_name() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let launch = w.project("Spring launch");
    let shelf = w.outcome(&launch, "Print");
    let mut quotes = item_under(&shelf, "Print quotes");
    quotes.holder = Some(Holder::Agent { role: None });
    let (item, _) = w.file(w.member(), quotes);
    let helper = helper_of(&mut w, &assistant, Some(&launch), "Launch errands");
    let worker = w.thread(Some(&launch), "Print run");
    let claims = Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR });
    let renews = |thread: Option<&ThreadId>| Command::ItemRenew(ItemClaim { item: item.clone(), thread: thread.cloned(), lease: 2 * HOUR });
    w.ok(World::agent(&assistant), claims.clone());
    let held = w.item(&item).claim.expect("claimed");
    assert_eq!(held.thread, assistant);

    for as_itself in [None, Some(&helper)] {
        let refused = w.refused(World::agent(&helper), renews(as_itself));
        assert!(matches!(&refused, Rejected::Conflict { reason } if *reason == format!("{assistant} holds the claim; a helper renews it by naming it in `thread`")), "{as_itself:?}: {refused:?}");
    }
    let refused = w.refused(World::agent(&helper), claims.clone());
    assert!(refused.to_string().contains(&format!("naming `thread: {assistant}`")), "its own claim tells it too: {refused}");

    // The premise: work in the project does not see the assistant's thread.
    for command in [renews(None), renews(Some(&worker)), claims] {
        let refused = w.refused(World::agent(&worker), command);
        assert!(!format!("{refused} {refused:?}").contains(assistant.as_str()), "{refused:?}");
    }
    assert_eq!(w.item(&item).claim, Some(held.clone()), "nothing was renewed yet");

    // Named as it was told, it renews its parent's claim.
    w.ok(World::agent(&helper), renews(Some(&assistant)));
    let renewed = w.item(&item).claim.expect("still claimed");
    assert_eq!((renewed.thread, renewed.epoch, renewed.lease_until), (assistant, held.epoch, w.now + 2 * HOUR));
}

fn routine_in(w: &mut World, scope: serde_json::Value, name: &str) -> RoutineId {
    let create = json!({ "name": "routine.create", "args": {
        "scope": scope, "name": name, "when": { "kind": "manual" },
        "does": { "kind": "turn", "text": "Sum up" },
    } });
    let routine: RoutineId = made(&w.ok(w.member(), serde_json::from_value(create).unwrap()));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// A routine's run files and reopens only in work its scope sees: a
/// workspace routine and an open project's routine get the same answer
/// for a sealed project, outcome, thread, waited-on item or item to reopen
/// as for ghost ids. A project's routine never files onto a thread outside
/// its project. Each files and reopens in its own work.
#[test]
fn a_routine_never_files_or_reopens_across_a_sealed_wall() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    w.close(&secret, "Signed.");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    w.close(&open_item, "Printed.");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");

    let everywhere = routine_in(&mut w, json!({ "kind": "workspace" }), "Sweep");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    let cases: Vec<Case> = vec![
        ("sealed project", json!({ "project": client_a }), json!({ "project": GHOST_PROJECT }), client_a.to_string(), GHOST_PROJECT, RowKind::Project),
        ("sealed outcome", json!({ "outcome": vault }), json!({ "outcome": GHOST_OUTCOME }), vault.to_string(), GHOST_OUTCOME, RowKind::Outcome),
        ("sealed thread", json!({ "thread": sealed }), json!({ "thread": GHOST_THREAD }), sealed.to_string(), GHOST_THREAD, RowKind::Thread),
        (
            "sealed item waited on",
            json!({ "outcome": shelf, "waits_on": [{ "on": { "kind": "item", "item": secret } }] }),
            json!({ "outcome": shelf, "waits_on": [{ "on": { "kind": "item", "item": GHOST_ITEM } }] }),
            secret.to_string(),
            GHOST_ITEM,
            RowKind::Item,
        ),
    ];
    for (who, routine) in [("workspace routine", &everywhere), ("project routine", &launch_routine)] {
        let by = Actor::Routine { routine: routine.clone() };
        for (what, kept, gone, kept_id, gone_id, kind) in cases.clone() {
            let file = |place: serde_json::Value| {
                let mut args = place;
                args["title"] = json!("Peek");
                command("item.file", args)
            };
            let refused = w.refused(by.clone(), file(kept));
            let missing = w.refused(by.clone(), file(gone));
            read_alike(&refused, &kept_id, &missing, gone_id, kind, &format!("{who} files onto a {what}"));
        }
        let reopen = |item: &str| command("item.reopen", json!({ "item": item, "note": "Again." }));
        let refused = w.refused(by.clone(), reopen(secret.as_str()));
        let missing = w.refused(by.clone(), reopen(GHOST_ITEM));
        read_alike(&refused, secret.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who} reopens a sealed item"));
    }
    assert_eq!(count(&w), before, "nothing was filed");
    assert_eq!(w.item(&secret).state, ItemState::Closed, "the sealed item stays closed");

    // A project's routine files onto a thread of its own project only.
    let by = Actor::Routine { routine: launch_routine.clone() };
    let refused = w.refused(by.clone(), command("item.file", json!({ "thread": home, "title": "Peek" })));
    assert!(refused.to_string().contains("a routine acts inside its own project"), "{refused:?}");
    w.ok(by.clone(), command("item.file", json!({ "thread": worker, "title": "Follow up" })));
    w.ok(by, command("item.reopen", json!({ "item": open_item, "note": "Again." })));
    // The workspace routine files in open work.
    w.ok(Actor::Routine { routine: everywhere }, command("item.file", json!({ "outcome": shelf, "title": "Check the proofs" })));
}

/// Same-compartment, open-to-open and the member still act: Client A's and
/// Client B's threads, a sealed helper on its root's item, an open Hive on
/// its project's item, a Home thread on its own item, and the member on
/// anything.
#[test]
fn callers_that_see_the_item_still_act_on_it() {
    let mut w = World::new();
    let Walls { client_a, client_b, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let b_out = w.outcome(&client_b, "Notes");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sibling = w.thread(Some(&client_b), "Client B notes");
    let sealed_helper = helper_of(&mut w, &sealed, None, "Clause notes");
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let hive = w.hive(&launch);
    let home = w.thread(None, "Setting up");
    let homes = owed_by(&mut w, &home, "Tidy up");

    let rank = |item: &ItemId| command("item.rank", json!({ "item": item, "rank": "000100" }));
    let stuck = |item: &ItemId| command("item.stuck", json!({ "item": item, "reason": "Waiting." }));
    let update = |item: &ItemId| command("item.update", json!({ "item": item, "body": "Waiting on the clause." }));
    for (who, by, item) in [
        ("sealed thread", &sealed, &secret),
        ("same compartment", &sibling, &secret),
        ("sealed helper", &sealed_helper, &secret),
        ("open hive", &hive, &open_item),
        ("home, its own", &home, &homes),
    ] {
        reaches(&mut w, World::agent(by), rank(item), &format!("{who} ranks"));
        reaches(&mut w, World::agent(by), stuck(item), &format!("{who} says stuck"));
        reaches(&mut w, World::agent(by), update(item), &format!("{who} updates"));
    }
    w.ok(w.member(), rank(&secret));
    w.ok(w.member(), rank(&open_item));
    // Within the compartment, filing and moving still reach their rows.
    reaches(&mut w, World::agent(&sibling), command("item.file", json!({ "outcome": vault, "title": "Clause 11" })), "same compartment files");
    reaches(&mut w, World::agent(&sealed_helper), command("item.file", json!({ "project": client_a, "title": "Clause 12" })), "sealed helper files");
    reaches(&mut w, World::agent(&sibling), command("item.move", json!({ "item": secret, "outcome": b_out })), "same compartment moves");
    w.ok(World::agent(&hive), command("item.file", json!({ "outcome": shelf, "title": "Proofs" })));
    w.ok(World::agent(&home), command("item.file", json!({ "thread": home, "title": "Later" })));
    w.ok(w.member(), command("item.file", json!({ "outcome": vault, "title": "Clause 13" })));
}

/// Each case's kept and ghost forms, sent by `by`, read word for word
/// alike, as no row of the case's kind.
fn cases_read_alike(w: &mut World, by: &Actor, who: &str, make: impl Fn(serde_json::Value) -> Command, cases: Vec<Case>) {
    for (what, kept, gone, kept_id, gone_id, kind) in cases {
        let refused = w.refused(by.clone(), make(kept));
        let missing = w.refused(by.clone(), make(gone));
        read_alike(&refused, &kept_id, &missing, gone_id, kind, &format!("{who}: {what}"));
    }
}

/// `item.file` with `extra` laid over a title.
fn filing(extra: serde_json::Value) -> Command {
    let mut args = json!({ "title": "Peek" });
    for (k, v) in extra.as_object().unwrap() {
        args[k] = v.clone();
    }
    command("item.file", args)
}

/// A place kept for one project alone.
fn place_of(w: &mut World, project: &ProjectId, name: &str) -> PlaceId {
    let reach = Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd { region: None, reach: Some(reach), kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: name.into(), location: Where::Here, at_once: 1, when_full: WhenFull::Queue }),
    ))
}

/// A straddler sees no work of its own open project: filing into it or
/// under its outcome reads as filing into a missing one, and nothing is
/// filed. An item it alone owes, outside projects, it still acts on.
#[test]
fn a_straddler_files_nothing_into_its_own_project_but_acts_on_its_own_item() {
    let mut w = World::new();
    let Walls { client_a, autumn, .. } = walls(&mut w);
    let sealed_root = w.thread(Some(&client_a), "Clause review");
    w.hive(&autumn);
    let harvest = w.outcome(&autumn, "Harvest");
    let (straddler, mine) = straddler_of(&mut w, &sealed_root, &autumn);
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    cases_read_alike(
        &mut w,
        &World::agent(&straddler),
        "straddler files",
        filing,
        vec![
            ("into its own project", json!({ "project": autumn }), json!({ "project": GHOST_PROJECT }), autumn.to_string(), GHOST_PROJECT, RowKind::Project),
            ("under its own project's outcome", json!({ "outcome": harvest }), json!({ "outcome": GHOST_OUTCOME }), harvest.to_string(), GHOST_OUTCOME, RowKind::Outcome),
        ],
    );
    assert_eq!(count(&w), before, "nothing was filed");
    for (what, cmd) in [
        ("ranks", command("item.rank", json!({ "item": mine, "rank": "000100" }))),
        ("says stuck", command("item.stuck", json!({ "item": mine, "reason": "Waiting." }))),
        ("updates", command("item.update", json!({ "item": mine, "body": "Its spec." }))),
    ] {
        reaches(&mut w, World::agent(&straddler), cmd, &format!("the straddler {what} its own item"));
    }
}

/// `wake.set` on an item: an open thread, Home, a workspace routine and an
/// open project's routine get the same answer for a sealed item as for a
/// ghost; a sealed thread and a sealed project's routine the same for an
/// open item. No wake is set. Each still wakes an item it sees.
#[test]
fn a_wake_is_never_set_on_a_kept_item() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let everywhere = routine_in(&mut w, json!({ "kind": "workspace" }), "Sweep");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let vault_routine = routine_in(&mut w, json!({ "kind": "project", "project": client_a }), "Vault sweep");
    let wake = |item: &str| command("wake.set", json!({ "target": { "kind": "item", "item": item }, "due_at": 9_999_999_999_999i64 }));
    let wakes = |w: &World| w.store.all::<Wake>().unwrap().len();
    let before = wakes(&w);

    for (who, by, kept) in [
        ("home", World::agent(&home), &secret),
        ("worker", World::agent(&worker), &secret),
        ("workspace routine", Actor::Routine { routine: everywhere.clone() }, &secret),
        ("project routine", Actor::Routine { routine: launch_routine.clone() }, &secret),
        ("sealed thread", World::agent(&sealed), &open_item),
        ("sealed routine", Actor::Routine { routine: vault_routine.clone() }, &open_item),
    ] {
        let refused = w.refused(by.clone(), wake(kept.as_str()));
        let missing = w.refused(by, wake(GHOST_ITEM));
        read_alike(&refused, kept.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who} wakes a kept item"));
    }
    assert_eq!(wakes(&w), before, "no wake was set");

    for (who, by, item) in [
        ("worker", World::agent(&worker), &open_item),
        ("project routine", Actor::Routine { routine: launch_routine }, &open_item),
        ("sealed thread", World::agent(&sealed), &secret),
        ("sealed routine", Actor::Routine { routine: vault_routine }, &secret),
    ] {
        reaches(&mut w, by, wake(item.as_str()), &format!("{who} wakes an item it sees"));
    }
}

/// `assistant.a2a.send` naming an item, on whose behalf or to whom: a
/// sealed item reads as a missing one to an open worker and to the owner's
/// assistant, and an open item to a sealed thread. Nothing is sent.
#[test]
fn an_agent_to_agent_message_never_names_a_kept_item() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let worker = w.thread(Some(&launch), "Print run");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let send = |field: &str, item: &str| {
        let mut args = json!({ "text": "Could you check this with the printer?" });
        args[field] = json!({ "kind": "item", "item": item });
        command("assistant.a2a.send", args)
    };
    let sent = |w: &World| w.store.all::<A2aMessage>().unwrap().len();
    let before = sent(&w);

    for (who, by, field, kept) in [
        ("worker", &worker, "on_behalf", &secret),
        ("worker", &worker, "to", &secret),
        ("owner's assistant", &assistant, "to", &secret),
        ("sealed thread", &sealed, "on_behalf", &open_item),
    ] {
        let refused = w.refused(World::agent(by), send(field, kept.as_str()));
        let missing = w.refused(World::agent(by), send(field, GHOST_ITEM));
        read_alike(&refused, kept.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who}, {field}: a kept item"));
    }
    assert_eq!(sent(&w), before, "nothing was sent");

    reaches(&mut w, World::agent(&worker), send("on_behalf", open_item.as_str()), "worker on behalf of its project's item");
    reaches(&mut w, World::agent(&assistant), send("to", open_item.as_str()), "owner's assistant to an open item");
}

/// A routine a thread makes or changes that turns in a named task: a
/// sealed task reads as a missing one to an open worker, and an open task
/// to a sealed thread, before the routine's own checks. No routine is
/// made or changed.
#[test]
fn a_routine_never_turns_in_a_kept_task() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let worker = w.thread(Some(&launch), "Print run");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let vault_routine = routine_in(&mut w, json!({ "kind": "project", "project": client_a }), "Vault sweep");
    let does = |item: &str| json!({ "kind": "turn", "text": "Sum up", "to": { "kind": "task", "item": item } });
    let create = |project: &ProjectId, item: &str| {
        command("routine.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Daily", "when": { "kind": "manual" }, "does": does(item) }))
    };
    let update = |routine: &RoutineId, item: &str| command("routine.update", json!({ "routine": routine, "does": does(item) }));
    let propose = |project: &ProjectId, item: &str| {
        command("routine.propose", json!({ "scope": { "kind": "project", "project": project }, "name": "Daily", "when": { "kind": "manual" }, "does": does(item) }))
    };
    let hive = w.hive(&launch);
    let routines = |w: &World| serde_json::to_value(w.store.all::<Routine>().unwrap()).unwrap();
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();
    let before = routines(&w);
    let asked = asks(&w);

    for (who, by, kept, sent_cmd) in [
        ("worker creates", &worker, &secret, create(&launch, secret.as_str())),
        ("worker updates", &worker, &secret, update(&launch_routine, secret.as_str())),
        ("sealed thread creates", &sealed, &open_item, create(&client_a, open_item.as_str())),
        ("sealed thread updates", &sealed, &open_item, update(&vault_routine, open_item.as_str())),
        ("hive proposes", &hive, &secret, propose(&launch, secret.as_str())),
    ] {
        let scoped = |scope: &Scope| match scope {
            Scope::Project { project } => project.clone(),
            Scope::Workspace => unreachable!(),
        };
        let ghostly = match &sent_cmd {
            Command::RoutineCreate(a) => create(&scoped(&a.scope), GHOST_ITEM),
            Command::RoutinePropose(a) => propose(&scoped(&a.scope), GHOST_ITEM),
            Command::RoutineUpdate(a) => update(&a.routine, GHOST_ITEM),
            _ => unreachable!(),
        };
        let refused = w.refused(World::agent(by), sent_cmd);
        let missing = w.refused(World::agent(by), ghostly);
        read_alike(&refused, kept.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who} a routine on a kept task"));
    }
    assert_eq!(routines(&w), before, "no routine was made or changed");
    assert_eq!(asks(&w), asked, "nothing was proposed");

    reaches(&mut w, World::agent(&worker), create(&launch, open_item.as_str()), "worker on its project's task");
    reaches(&mut w, World::agent(&hive), propose(&launch, open_item.as_str()), "hive proposes on its project's task");
}

/// A routine's filing claims an item only for a thread it sees: a sealed
/// thread, a contact's conversation and the owner's assistant (for a
/// routine not his assistant's) read as a missing thread. A sealed
/// project's routine never files, claims, holds or reopens out in open
/// work, and an open one names no sealed holder's role or place. Nothing
/// is filed; a work thread is still claimed for.
#[test]
fn a_routines_filing_claims_and_places_only_where_it_sees() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let dana: ContactId = made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Dana".into(),
            addresses: vec![Address { channel: "iMessage".into(), address: "+1 555 0123".into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    ));
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", "+1 555 0123"), "Hi, it's Dana", 2))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(conversation.as_str()).unwrap().unwrap().contact_conversation(), "{dana}'s own conversation");
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_role = w.project_role(&client_a, ProjectRole::Workhorse);
    let vault_place = place_of(&mut w, &client_a, "Vault box");
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    w.close(&open_item, "Printed.");
    let worker = w.thread(Some(&launch), "Print run");
    let launch_role = w.project_role(&launch, ProjectRole::Workhorse);

    let everywhere = routine_in(&mut w, json!({ "kind": "workspace" }), "Sweep");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let vault_routine = routine_in(&mut w, json!({ "kind": "project", "project": client_a }), "Vault sweep");
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    let claim = |thread: &str| json!({ "outcome": shelf, "claim": { "thread": thread, "lease": HOUR } });
    for (who, routine) in [("workspace routine", &everywhere), ("project routine", &launch_routine)] {
        let by = Actor::Routine { routine: routine.clone() };
        let mut cases: Vec<Case> = vec![
            ("claims for a sealed thread", claim(sealed.as_str()), claim(GHOST_THREAD), sealed.to_string(), GHOST_THREAD, RowKind::Thread),
            ("claims for a contact's conversation", claim(conversation.as_str()), claim(GHOST_THREAD), conversation.to_string(), GHOST_THREAD, RowKind::Thread),
            ("claims for the owner's assistant", claim(assistant.as_str()), claim(GHOST_THREAD), assistant.to_string(), GHOST_THREAD, RowKind::Thread),
            (
                "holds for a sealed role",
                json!({ "outcome": shelf, "holder": { "kind": "agent", "role": sealed_role } }),
                json!({ "outcome": shelf, "holder": { "kind": "agent", "role": GHOST_ROLE } }),
                sealed_role.to_string(),
                GHOST_ROLE,
                RowKind::Role,
            ),
            ("places at a sealed place", json!({ "outcome": shelf, "place": vault_place }), json!({ "outcome": shelf, "place": GHOST_PLACE }), vault_place.to_string(), GHOST_PLACE, RowKind::Place),
        ];
        if routine == &everywhere {
            cases.push(("files onto a contact's conversation", json!({ "thread": conversation }), json!({ "thread": GHOST_THREAD }), conversation.to_string(), GHOST_THREAD, RowKind::Thread));
            cases.push(("files onto the owner's assistant", json!({ "thread": assistant }), json!({ "thread": GHOST_THREAD }), assistant.to_string(), GHOST_THREAD, RowKind::Thread));
        }
        cases_read_alike(&mut w, &by, who, filing, cases);
    }

    // A sealed project's routine never files, claims, holds or reopens out
    // in open work.
    let by = Actor::Routine { routine: vault_routine.clone() };
    cases_read_alike(
        &mut w,
        &by,
        "sealed routine",
        filing,
        vec![
            ("files into an open project", json!({ "project": launch }), json!({ "project": GHOST_PROJECT }), launch.to_string(), GHOST_PROJECT, RowKind::Project),
            ("files under an open outcome", json!({ "outcome": shelf }), json!({ "outcome": GHOST_OUTCOME }), shelf.to_string(), GHOST_OUTCOME, RowKind::Outcome),
            ("files onto an open thread", json!({ "thread": worker }), json!({ "thread": GHOST_THREAD }), worker.to_string(), GHOST_THREAD, RowKind::Thread),
            ("claims for an open thread", json!({ "outcome": vault, "claim": { "thread": worker, "lease": HOUR } }), json!({ "outcome": vault, "claim": { "thread": GHOST_THREAD, "lease": HOUR } }), worker.to_string(), GHOST_THREAD, RowKind::Thread),
            (
                "holds for an open role",
                json!({ "outcome": vault, "holder": { "kind": "agent", "role": launch_role } }),
                json!({ "outcome": vault, "holder": { "kind": "agent", "role": GHOST_ROLE } }),
                launch_role.to_string(),
                GHOST_ROLE,
                RowKind::Role,
            ),
        ],
    );
    let reopen = |item: &str| command("item.reopen", json!({ "item": item, "note": "Again." }));
    let refused = w.refused(by.clone(), reopen(open_item.as_str()));
    let missing = w.refused(by.clone(), reopen(GHOST_ITEM));
    read_alike(&refused, open_item.as_str(), &missing, GHOST_ITEM, RowKind::Item, "sealed routine reopens an open item");
    assert_eq!(count(&w), before, "nothing was filed");
    assert_eq!(w.item(&open_item).state, ItemState::Closed, "the open item stays closed");

    // A work thread it sees is still claimed for.
    reaches(&mut w, Actor::Routine { routine: launch_routine }, filing(claim(worker.as_str())), "project routine claims for its worker");
    reaches(&mut w, by, filing(json!({ "outcome": vault, "claim": { "thread": sealed, "lease": HOUR } })), "sealed routine claims for its own thread");
}

/// `item.close` proved by an ask's answer: an ask across a sealed wall
/// reads as a missing one, and the item stays open.
#[test]
fn an_item_is_never_closed_on_a_kept_ask() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_ask: AskId = made(&w.ok(World::agent(&sealed), raise_on(&secret, "Which clause?")));
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let homes = owed_by(&mut w, &home, "Tidy up");
    let close = |item: &ItemId, ask: &str| command("item.close", json!({ "item": item, "proof": { "kind": "answer", "ask": ask } }));
    for (who, by, item) in [("worker", &worker, &open_item), ("home", &home, &homes)] {
        let before = snapshot(&w, item);
        let refused = w.refused(World::agent(by), close(item, sealed_ask.as_str()));
        let missing = w.refused(World::agent(by), close(item, GHOST_ASK));
        read_alike(&refused, sealed_ask.as_str(), &missing, GHOST_ASK, RowKind::Ask, &format!("{who} closes on a sealed ask"));
        assert_eq!(snapshot(&w, item), before, "{who}: the item is as it was");
    }
}

/// An item a contact's conversation owes is held from threads of work: a
/// Home thread and an open project's worker get the same answer for it,
/// and for filing onto the conversation, as for ghost ids.
#[test]
fn an_item_a_contacts_conversation_owes_is_held_from_threads_of_work() {
    let mut w = World::new();
    imessage(&mut w);
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Dana".into(),
            addresses: vec![Address { channel: "iMessage".into(), address: "+1 555 0123".into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", "+1 555 0123"), "Hi, it's Dana", 2))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(conversation.as_str()).unwrap().unwrap().contact_conversation(), "Dana's own conversation");
    let thing = thing(&mut w);
    let owed = owed_by(&mut w, &conversation, "Send Dana the menu");
    let launch = w.project("Spring launch");
    let home = w.thread(None, "Setting up");
    let worker = w.thread(Some(&launch), "Print run");

    all_read_alike(&mut w, &[("home", &home, None, None), ("worker", &worker, Some(&launch), None)], &[("Dana's item", &owed)], &thing);
    for (who, by) in [("home", &home), ("worker", &worker)] {
        let refused = w.refused(World::agent(by), command("item.file", json!({ "thread": conversation, "title": "Peek" })));
        let missing = w.refused(World::agent(by), command("item.file", json!({ "thread": GHOST_THREAD, "title": "Peek" })));
        read_alike(&refused, conversation.as_str(), &missing, GHOST_THREAD, RowKind::Thread, &format!("{who} files onto Dana's conversation"));
    }
    w.ok(w.member(), command("item.rank", json!({ "item": owed, "rank": "000100" })));
}

const DANA_PHONE: &str = "+1 555 0123";

/// Dana, a contact on the iMessage line (running at `place` when given),
/// and her own conversation, opened by her first message.
fn dana(w: &mut World, place: Option<PlaceId>) -> (ContactId, ThreadId) {
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Dana".into(),
            addresses: vec![Address { channel: "iMessage".into(), address: DANA_PHONE.into(), kind: Some("phone".into()) }],
            place,
            projects: Vec::new(),
        }),
    ));
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", DANA_PHONE), "Hi, it's Dana", 2))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(conversation.as_str()).unwrap().unwrap().contact_conversation(), "Dana's own conversation");
    (contact, conversation)
}

/// A Trusted contact's conversation (agent-to-agent and run tools on) gets
/// the same answer for an open item of the owner's as for a ghost id:
/// `assistant.a2a.send` on behalf of it is sent alike (a contact's agent
/// always sends as the contact), to it is refused alike (agent-to-agent
/// goes through the owner's assistant), and `wake.set` on it is refused
/// alike (a contact's thread wakes only its own threads). Neither reducer
/// reads the item, so nothing ahead of them may either.
#[test]
fn a_contacts_conversation_never_tells_an_open_item_from_a_ghost() {
    let mut w = World::new();
    imessage(&mut w);
    let (contact, conversation) = dana(&mut w, None);
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: contact.clone(), access: AccessChoice::preset(Tier::Trusted) }));
    let caps = w.store.find::<Contact>(contact.as_str()).unwrap().unwrap().caps();
    assert!(caps.a2a_enabled && caps.run_tools, "Dana is Trusted: {caps:?}");
    let launch = w.project("Spring launch");
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let by = World::agent(&conversation);

    let send = |field: &str, item: &str| {
        let mut args = json!({ "text": "Could you check this with the printer?" });
        args[field] = json!({ "kind": "item", "item": item });
        command("assistant.a2a.send", args)
    };
    // On behalf of an item: sent alike, as Dana.
    let open = w.ok(by.clone(), send("on_behalf", open_item.as_str()));
    let ghostly = w.ok(by.clone(), send("on_behalf", GHOST_ITEM));
    assert_eq!(std::mem::discriminant(&open.output), std::mem::discriminant(&ghostly.output), "on_behalf: {:?} vs {:?}", open.output, ghostly.output);

    // To an item, and a wake on one: refused alike, word for word.
    let wake = |item: &str| command("wake.set", json!({ "target": { "kind": "item", "item": item }, "due_at": 9_999_999_999_999i64 }));
    for (what, open, ghostly) in [
        ("a2a to an item", send("to", open_item.as_str()), send("to", GHOST_ITEM)),
        ("wake on an item", wake(open_item.as_str()), wake(GHOST_ITEM)),
    ] {
        let refused = w.refused(by.clone(), open);
        let missing = w.refused(by.clone(), ghostly);
        assert!(!matches!(refused, Rejected::NotFound { .. }), "{what}: the item is never looked up: {refused:?}");
        assert_eq!(refused.to_string(), missing.to_string(), "{what}: an open item and a ghost read alike");
        assert_eq!(format!("{refused:?}"), format!("{missing:?}"), "{what}: an open item and a ghost read alike");
    }
}

/// An assistant routine of the owner's own reaches his conversations: its
/// run files onto his assistant thread, and so does a routine proposed in
/// that thread and accepted. A routine whose contact was removed is still
/// not his (`Owners::step` sorts its runs as the contact's): it fails
/// closed in `routine::may_act` before any row is read, so filing onto his
/// assistant reads word for word as filing onto a ghost thread, and nothing
/// is filed (`#7097` n3).
#[test]
fn only_the_owners_own_routine_reaches_his_conversations() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let place = w.place("Guests", 4);
    let (contact, _) = dana(&mut w, Some(place));
    let upsert = |owner: Option<ContactId>, name: &str| {
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner,
            line: "iMessage".into(),
            when: RoutineWhen::Manual,
            text: "Check in".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        })
    };
    let run = |w: &mut World, routine: &RoutineId| {
        w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    };
    let onto = |thread: &str, title: &str| command("item.file", json!({ "thread": thread, "title": title }));

    // His own assistant routine.
    let his: RoutineId = made(&w.ok(w.member(), upsert(None, "Pay the bill")));
    run(&mut w, &his);
    w.ok(Actor::Routine { routine: his }, onto(assistant.as_str(), "Pay the bill"));

    // One proposed in his assistant thread, and accepted.
    let proposal = w.ok(
        World::agent(&assistant),
        command("routine.propose", json!({ "scope": { "kind": "workspace" }, "name": "Water the plants", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Remind him" } })),
    );
    let Output::Raised { ask } = &proposal.output else { panic!("proposing gave {:?}", proposal.output) };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let proposed = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Water the plants").expect("accepted");
    assert_eq!(proposed.proposed_in.as_ref(), Some(&assistant));
    run(&mut w, &proposed.id);
    w.ok(Actor::Routine { routine: proposed.id }, onto(assistant.as_str(), "Water the plants"));

    // Dana's routine, its run open, and then Dana removed.
    let danas: RoutineId = made(&w.ok(w.member(), upsert(Some(contact.clone()), "Dana's plan")));
    run(&mut w, &danas);
    w.ok(w.member(), Command::ContactRemove(OnContact { contact }));
    let kept = w.store.find::<Routine>(danas.as_str()).unwrap().unwrap();
    assert!(kept.assistant.as_ref().is_some_and(|o| o.contact.is_some()), "her routine is kept, still hers");
    assert_eq!(kept.state, RoutineState::Off, "and turned off with her");
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    let by = Actor::Routine { routine: danas };
    let refused = w.refused(by.clone(), onto(assistant.as_str(), "Peek"));
    let missing = w.refused(by, onto(GHOST_THREAD, "Peek"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "a removed contact's routine acts nowhere: {refused:?}");
    assert_eq!(format!("{refused} | {refused:?}"), format!("{missing} | {missing:?}"), "his assistant and a ghost thread read alike");
    assert_eq!(count(&w), before, "nothing was filed");
}

/// An ask raised by `by` on no item.
fn raise_free(w: &mut World, by: &ThreadId, title: &str) -> AskId {
    let Command::AskRaise(mut raise) = raise_on(&ghost(GHOST_ITEM), title) else { unreachable!() };
    raise.item = None;
    made(&w.ok(World::agent(by), Command::AskRaise(raise)))
}

/// `item.file` closing on `ask`, with `extra` laid over it.
fn closing_on(ask: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut args = extra;
    args["closes_on"] = json!({ "kind": "answer", "ask": ask });
    args
}

/// A routine's filing closes only on an ask its scope sees: a workspace
/// routine and an open project's routine get the same answer for a sealed
/// project's ask as for a ghost one, and a sealed project's routine the
/// same for an open project's ask. Each still closes on an ask of its own
/// work, and nothing is filed by the refused ones (`#6815` PR-B, M3).
#[test]
fn a_routines_filing_never_closes_on_a_kept_ask() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_ask = raise_free(&mut w, &sealed, "Which clause?");
    let shelf = w.outcome(&launch, "Print");
    let worker = w.thread(Some(&launch), "Print run");
    let open_ask = raise_free(&mut w, &worker, "Which printer?");

    let everywhere = routine_in(&mut w, json!({ "kind": "workspace" }), "Sweep");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let vault_routine = routine_in(&mut w, json!({ "kind": "project", "project": client_a }), "Vault sweep");
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    for (who, routine) in [("workspace routine", &everywhere), ("project routine", &launch_routine)] {
        let by = Actor::Routine { routine: routine.clone() };
        let at = json!({ "outcome": shelf });
        let cases: Vec<Case> = vec![(
            "closes on a sealed ask",
            closing_on(sealed_ask.as_str(), at.clone()),
            closing_on(GHOST_ASK, at),
            sealed_ask.to_string(),
            GHOST_ASK,
            RowKind::Ask,
        )];
        cases_read_alike(&mut w, &by, who, filing, cases);
    }
    let by = Actor::Routine { routine: vault_routine.clone() };
    let at = json!({ "outcome": vault });
    let cases: Vec<Case> = vec![(
        "closes on an open ask",
        closing_on(open_ask.as_str(), at.clone()),
        closing_on(GHOST_ASK, at),
        open_ask.to_string(),
        GHOST_ASK,
        RowKind::Ask,
    )];
    cases_read_alike(&mut w, &by, "sealed routine", filing, cases);
    assert_eq!(count(&w), before, "nothing was filed");

    // An ask of its own work it still closes on.
    reaches(&mut w, Actor::Routine { routine: launch_routine }, filing(closing_on(open_ask.as_str(), json!({ "outcome": shelf }))), "project routine closes on its worker's ask");
    reaches(&mut w, Actor::Routine { routine: everywhere }, filing(closing_on(open_ask.as_str(), json!({ "outcome": shelf }))), "workspace routine closes on an open ask");
    reaches(&mut w, by, filing(closing_on(sealed_ask.as_str(), json!({ "outcome": vault }))), "sealed routine closes on its own project's ask");
}

/// An ask the owner's assistant raised is held from threads of work, as
/// its conversation is (`#6737` m3): an open project's worker and a Home
/// thread get the same answer for it as for a ghost ask, filing an item
/// that closes on it and closing an item of their own on its answer, and
/// nothing changes. The assistant itself still names it, and the worker
/// still names its own ask both ways.
#[test]
fn an_ask_the_owners_assistant_raised_is_held_from_threads_of_work() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let held = raise_free(&mut w, &assistant, "Which dentist?");
    let launch = w.project("Spring launch");
    let shelf = w.outcome(&launch, "Print");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let close = |item: &ItemId, ask: &str| command("item.close", json!({ "item": item, "proof": { "kind": "answer", "ask": ask } }));
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    for (who, by, at) in [("worker", &worker, json!({ "outcome": shelf })), ("home", &home, json!({ "thread": home }))] {
        let before = count(&w);
        cases_read_alike(
            &mut w,
            &World::agent(by),
            who,
            filing,
            vec![("closes on the assistant's ask", closing_on(held.as_str(), at.clone()), closing_on(GHOST_ASK, at), held.to_string(), GHOST_ASK, RowKind::Ask)],
        );
        assert_eq!(count(&w), before, "{who}: nothing was filed");
        let mine = owed_by(&mut w, by, &format!("{who}'s own"));
        let item_before = snapshot(&w, &mine);
        let refused = w.refused(World::agent(by), close(&mine, held.as_str()));
        let missing = w.refused(World::agent(by), close(&mine, GHOST_ASK));
        read_alike(&refused, held.as_str(), &missing, GHOST_ASK, RowKind::Ask, &format!("{who} closes on the assistant's ask"));
        assert_eq!(snapshot(&w, &mine), item_before, "{who}: the item is as it was");
    }

    // The assistant names its own ask; the worker its own.
    let assistants = owed_by(&mut w, &assistant, "Book the dentist");
    reaches(&mut w, World::agent(&assistant), filing(closing_on(held.as_str(), json!({ "thread": assistant }))), "the assistant files on its own ask");
    reaches(&mut w, World::agent(&assistant), close(&assistants, held.as_str()), "the assistant closes on its own ask");
    let own_ask = raise_free(&mut w, &worker, "Which printer?");
    let workers = owed_by(&mut w, &worker, "Print the proofs");
    reaches(&mut w, World::agent(&worker), filing(closing_on(own_ask.as_str(), json!({ "outcome": shelf }))), "the worker files on its own ask");
    reaches(&mut w, World::agent(&worker), close(&workers, own_ask.as_str()), "the worker closes on its own ask");
}

/// `wait.add` and `wait.remove` name their waiter under `waiter`: a
/// routine there that is sealed from the caller, or the owner's
/// assistant's, reads as a ghost routine, word for word, and its waits
/// are left as they were; a sealed item there reads as a ghost item. An
/// open thread still names its own project's routine and its own item,
/// and a sealed thread its own project's routine (`#6815` PR-B, M5).
#[test]
fn a_wait_never_names_a_kept_routine_as_its_waiter() {
    let mut w = World::new();
    imessage(&mut w);
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let sealed = w.thread(Some(&client_a), "Clause review");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let vault_routine = routine_in(&mut w, json!({ "kind": "project", "project": client_a }), "Vault sweep");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let his: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: "Pay the bill".into(),
            owner: None,
            line: "iMessage".into(),
            when: RoutineWhen::Manual,
            text: "Remind him".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    let on = json!({ "kind": "time", "at": 9_999_999_999_999i64 });
    let wait = |name: &str, waiter: serde_json::Value| {
        let mut args = json!({ "waiter": waiter, "on": on });
        if name == "wait.add" {
            args["why"] = json!("Later.");
        }
        command(name, args)
    };
    let routine = |id: &str| json!({ "kind": "routine", "routine": id });
    let waits = |w: &World, id: &RoutineId| serde_json::to_value(&w.store.find::<Routine>(id.as_str()).unwrap().unwrap().waits_on).unwrap();
    for name in ["wait.add", "wait.remove"] {
        for (who, by) in [("worker", &worker), ("home", &home)] {
            for (whose, kept) in [("a sealed routine", &vault_routine), ("the owner's assistant's routine", &his)] {
                let before = waits(&w, kept);
                let refused = w.refused(World::agent(by), wait(name, routine(kept.as_str())));
                let missing = w.refused(World::agent(by), wait(name, routine(GHOST_ROUTINE)));
                read_alike(&refused, kept.as_str(), &missing, GHOST_ROUTINE, RowKind::Routine, &format!("{who}: {name} on {whose}"));
                assert_eq!(waits(&w, kept), before, "{who}: {name} left {whose} as it was");
            }
            let item = |id: &str| json!({ "kind": "item", "item": id });
            let before = snapshot(&w, &secret);
            let refused = w.refused(World::agent(by), wait(name, item(secret.as_str())));
            let missing = w.refused(World::agent(by), wait(name, item(GHOST_ITEM)));
            read_alike(&refused, secret.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who}: {name} on a sealed item"));
            assert_eq!(snapshot(&w, &secret), before, "{who}: {name} left the sealed item as it was");
        }
        // The open project's routine for its worker, the sealed one for its
        // own thread, and the worker's own item: each reaches its command.
        reaches(&mut w, World::agent(&worker), wait(name, routine(launch_routine.as_str())), &format!("worker: {name} on its project's routine"));
        reaches(&mut w, World::agent(&sealed), wait(name, routine(vault_routine.as_str())), &format!("sealed thread: {name} on its project's routine"));
        let workers = owed_by(&mut w, &worker, &format!("Print run's own, {name}"));
        reaches(&mut w, World::agent(&worker), wait(name, json!({ "kind": "item", "item": workers })), &format!("worker: {name} on its own item"));
    }
}

/// The owner's own assistant routine, made by the member.
fn his_routine(w: &mut World, name: &str) -> RoutineId {
    made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner: None,
            line: "iMessage".into(),
            when: RoutineWhen::Manual,
            text: "Remind him".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ))
}

/// A workspace routine the member makes, turning in `thread` each run. It
/// is never run, so its `last_thread` stays empty.
fn turning_in(w: &mut World, thread: &ThreadId, name: &str) -> RoutineId {
    let create = json!({ "name": "routine.create", "args": {
        "scope": { "kind": "workspace" }, "name": name, "when": { "kind": "manual" },
        "does": { "kind": "turn", "text": "Sum up", "to": { "kind": "thread", "thread": thread } },
    } });
    let routine: RoutineId = made(&w.ok(w.member(), serde_json::from_value(create).unwrap()));
    let row = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
    assert_eq!(row.does.named_thread().as_ref(), Some(thread), "{name} turns in the thread it names");
    assert_eq!(row.last_thread, None, "{name} has never run");
    routine
}

/// A routine proposed in the owner's assistant thread and accepted: a
/// workspace routine of no assistant, held only by `proposed_in`.
fn proposed_in_his(w: &mut World, assistant: &ThreadId, name: &str) -> RoutineId {
    let proposal = w.ok(
        World::agent(assistant),
        command("routine.propose", json!({ "scope": { "kind": "workspace" }, "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Remind him" } })),
    );
    let Output::Raised { ask } = &proposal.output else { panic!("proposing gave {:?}", proposal.output) };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let row = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == name).expect("accepted");
    assert_eq!(row.proposed_in.as_ref(), Some(assistant), "{name} was proposed in his assistant");
    assert!(row.assistant.is_none() && row.last_thread.is_none() && row.does.named_thread().is_none(), "only `proposed_in` holds {name}");
    row.id
}

/// A standing wait on a place.
fn needs_place(place: &PlaceId) -> serde_json::Value {
    json!({ "kind": "needs", "of": { "kind": "place", "place": place } })
}

/// A far-off time: never a routine's wait (`wait.add` is invalid for it,
/// `wait.remove` skipped), so it tells only whether the routine is named.
fn far_off() -> serde_json::Value {
    json!({ "kind": "time", "at": 9_999_999_999_999i64 })
}

/// `wait.add` or `wait.remove` with a routine as the waiter.
fn routine_wait(name: &str, routine: &str, on: &serde_json::Value) -> Command {
    let mut args = json!({ "waiter": { "kind": "routine", "routine": routine }, "on": on });
    if name == "wait.add" {
        args["why"] = json!("Later.");
    }
    command(name, args)
}

/// A routine's row as the record keeps it: its waits, its held run and
/// everything else.
fn routine_row(w: &World, routine: &RoutineId) -> serde_json::Value {
    let mut row = serde_json::to_value(w.store.find::<Routine>(routine.as_str()).unwrap().unwrap()).unwrap();
    row["rev"] = json!(null);
    row
}

/// The member gives `routine` a standing wait on `place`; it is kept.
fn stands_on(w: &mut World, routine: &RoutineId, place: &PlaceId) {
    let applied = w.ok(w.member(), routine_wait("wait.add", routine.as_str(), &needs_place(place)));
    assert!(matches!(applied.output, Output::Done), "{routine} stands on {place}: {:?}", applied.output);
    let kept = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
    assert!(kept.waits_on.iter().any(|wait| serde_json::to_value(&wait.on).unwrap() == needs_place(place)), "{routine} waits on {place}");
}

/// Each wait `by` puts on or takes off `kept` reads word for word as on a
/// ghost routine, and the routine (its waits and held run) is as it was.
fn waits_read_alike(w: &mut World, by: &ThreadId, who: &str, whose: &str, kept: &RoutineId, probes: &[(&str, serde_json::Value)]) {
    for (name, on) in probes {
        let before = routine_row(w, kept);
        let refused = w.refused(World::agent(by), routine_wait(name, kept.as_str(), on));
        let missing = w.refused(World::agent(by), routine_wait(name, GHOST_ROUTINE, on));
        read_alike(&refused, kept.as_str(), &missing, GHOST_ROUTINE, RowKind::Routine, &format!("{who}: {name} {on} on {whose}"));
        let after = routine_row(w, kept);
        assert_eq!(after["waits_on"], before["waits_on"], "{who}: {name} {on} left {whose}'s waits as they were");
        assert_eq!(after["held"], before["held"], "{who}: {name} {on} left {whose}'s held run as it was");
        assert_eq!(after, before, "{who}: {name} {on} left {whose} as it was");
    }
}

/// The probes on a routine standing on `standing`: take that very wait
/// off, put a second standing wait on, and the time waits that only tell
/// whether it is named.
fn probes(standing: &PlaceId, second: &PlaceId) -> Vec<(&'static str, serde_json::Value)> {
    vec![("wait.remove", needs_place(standing)), ("wait.add", needs_place(second)), ("wait.add", far_off()), ("wait.remove", far_off())]
}

/// `wait.add` and `wait.remove` never write a kept routine's standing
/// waits (`#7465` P2-1, P2-2): a sealed project's routine, the owner's
/// assistant routine, one proposed in his assistant thread, a workspace
/// routine turning in his assistant thread and one turning in a sealed
/// root's helper outside projects (both never run) each stand on a place
/// the member gave them. From an open worker and a Home thread, taking
/// that very wait off and putting a second standing wait on read word for
/// word as for a ghost routine, and the routine's waits and held run are
/// as they were. His assistant still reaches his routine and the one
/// turning in it, both ways; Home a plain workspace routine; the sealed
/// project's own thread its routine.
#[test]
fn a_wait_never_writes_a_kept_routines_standing_waits() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let Walls { client_a, launch, .. } = walls(&mut w);
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_helper = helper_of(&mut w, &sealed, None, "Look up the clause");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");

    let vault_routine = routine_in(&mut w, json!({ "kind": "project", "project": client_a }), "Vault sweep");
    let his = his_routine(&mut w, "Pay the bill");
    let proposed = proposed_in_his(&mut w, &assistant, "Water the plants");
    let in_his = turning_in(&mut w, &assistant, "Nudge him");
    let in_helper = turning_in(&mut w, &sealed_helper, "Nudge the clause");
    let everywhere = routine_in(&mut w, json!({ "kind": "workspace" }), "Sweep");

    let vault_box = place_of(&mut w, &client_a, "Vault box");
    let vault_spare = place_of(&mut w, &client_a, "Vault spare");
    let shared = w.place("Shared box", 1);
    let spare = w.place("Spare box", 1);
    let kept: Vec<(&str, &RoutineId, &PlaceId, &PlaceId)> = vec![
        ("a sealed routine", &vault_routine, &vault_box, &vault_spare),
        ("the owner's assistant's routine", &his, &shared, &spare),
        ("a routine proposed in his assistant", &proposed, &shared, &spare),
        ("a routine turning in his assistant", &in_his, &shared, &spare),
        ("a routine turning in a sealed root's helper", &in_helper, &shared, &spare),
    ];
    for (_, routine, standing, _) in &kept {
        stands_on(&mut w, routine, standing);
    }
    stands_on(&mut w, &everywhere, &shared);

    for (who, by) in [("worker", &worker), ("home", &home)] {
        for (whose, routine, standing, second) in &kept {
            waits_read_alike(&mut w, by, who, whose, routine, &probes(standing, second));
        }
    }
    // The sealed root itself sees no workspace routine, its helper's
    // included: only the member does, as the hub has it.
    waits_read_alike(&mut w, &sealed, "sealed root", "a routine turning in its helper", &in_helper, &probes(&shared, &spare));

    // His assistant reaches his routine and the one turning in it, both
    // ways; Home a plain workspace routine; the sealed thread its own
    // project's routine.
    for (who, by, routine, standing, second) in [
        ("his assistant", &assistant, &his, &shared, &spare),
        ("his assistant", &assistant, &in_his, &shared, &spare),
        ("home", &home, &everywhere, &shared, &spare),
        ("sealed thread", &sealed, &vault_routine, &vault_box, &vault_spare),
    ] {
        for (name, on) in [("wait.add", needs_place(second)), ("wait.remove", needs_place(standing))] {
            reaches(&mut w, World::agent(by), routine_wait(name, routine.as_str(), &on), &format!("{who}: {name} {on} on {routine}"));
        }
    }
    let member = w.member();
    reaches(&mut w, member, routine_wait("wait.add", in_helper.as_str(), &needs_place(&spare)), "the member on the routine turning in the sealed helper");
}

/// A routine closes on the owner's assistant's ask only when it is his
/// assistant's own: a workspace routine that is not his reads it word for
/// word as a ghost ask, and nothing is filed; his assistant routine
/// reaches it (`#7465` P2-2 (d)).
#[test]
fn only_the_owners_own_routine_closes_on_his_assistants_ask() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let held = raise_free(&mut w, &assistant, "Which dentist?");
    let launch = w.project("Spring launch");
    let shelf = w.outcome(&launch, "Print");
    let everywhere = routine_in(&mut w, json!({ "kind": "workspace" }), "Sweep");
    let his = his_routine(&mut w, "Book the dentist");
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: his.clone(), asked: true, cause: None })).unwrap();
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    let at = json!({ "outcome": shelf });
    cases_read_alike(
        &mut w,
        &Actor::Routine { routine: everywhere.clone() },
        "workspace routine",
        filing,
        vec![("closes on his assistant's ask", closing_on(held.as_str(), at.clone()), closing_on(GHOST_ASK, at), held.to_string(), GHOST_ASK, RowKind::Ask)],
    );
    assert_eq!(count(&w), before, "nothing was filed");
    reaches(&mut w, Actor::Routine { routine: his }, filing(closing_on(held.as_str(), json!({ "thread": assistant }))), "his routine closes on his assistant's ask");
    reaches(&mut w, Actor::Routine { routine: everywhere }, filing(json!({ "outcome": shelf })), "the workspace routine still files in open work");
}

/// A routine named by a thread's `routine.run_now`, `routine.test` or
/// `assistant.routine.toggle` is seen as a wait's waiter is (`#7465` L1):
/// from an open worker and a Home thread, the owner's assistant routine,
/// one proposed in his assistant thread and one turning in it read word
/// for word as a ghost routine, ahead of each command's who-may refusal,
/// and none is run or changed. His assistant still reaches his routine,
/// and an open project's Hive its own project's routine.
#[test]
fn a_held_routine_is_never_run_tested_or_toggled_by_a_thread_of_work() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let his = his_routine(&mut w, "Pay the bill");
    let proposed = proposed_in_his(&mut w, &assistant, "Water the plants");
    let in_his = turning_in(&mut w, &assistant, "Nudge him");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let names = |routine: &str| -> Vec<(&'static str, Command)> {
        vec![
            ("routine.run_now", command("routine.run_now", json!({ "routine": routine }))),
            ("routine.test", command("routine.test", json!({ "routine": routine }))),
            ("assistant.routine.toggle", command("assistant.routine.toggle", json!({ "routine": routine, "on": false }))),
        ]
    };
    let runs = |w: &World| w.store.all::<Run>().unwrap().len();
    for (who, by) in [("worker", &worker), ("home", &home)] {
        for (whose, kept) in [("the owner's assistant's routine", &his), ("a routine proposed in his assistant", &proposed), ("a routine turning in his assistant", &in_his)] {
            let before = routine_row(&w, kept);
            let runs_before = runs(&w);
            for ((what, kept_cmd), (_, gone_cmd)) in names(kept.as_str()).into_iter().zip(names(GHOST_ROUTINE)) {
                let refused = w.refused(World::agent(by), kept_cmd);
                let missing = w.refused(World::agent(by), gone_cmd);
                read_alike(&refused, kept.as_str(), &missing, GHOST_ROUTINE, RowKind::Routine, &format!("{who}: {what} on {whose}"));
            }
            assert_eq!(routine_row(&w, kept), before, "{who}: {whose} is as it was");
            assert_eq!(runs(&w), runs_before, "{who}: nothing ran");
        }
    }
    reaches(&mut w, World::agent(&assistant), command("assistant.routine.toggle", json!({ "routine": his, "on": false })), "his assistant toggles his routine");
    reaches(&mut w, World::agent(&hive), command("routine.run_now", json!({ "routine": launch_routine })), "an open Hive runs its project's routine");
}

/// A straddler names no ask of its own project, its own included, in a
/// filing's `closes_on` or an item's `proof`: it sees no project's work,
/// as the hub's sight has it (`#7465` m1, `#6557` P2-1). Each reads word
/// for word as a ghost ask, and nothing changes.
///
/// A straddler puts no new ask in its project (`derive::ask_place`), so
/// its own project's ask is one it raised before it straddled: a helper of
/// a root outside projects, moved into Autumn, asks there; then its root
/// is moved behind the sealed wall, and the ask stays Autumn's.
#[test]
fn a_straddler_never_closes_on_its_own_projects_ask() {
    let mut w = World::new();
    let Walls { client_a, autumn, .. } = walls(&mut w);
    let root = w.thread(None, "Clause review");
    let straddler = helper_of(&mut w, &root, None, "Autumn notes");
    let mine = owed_by(&mut w, &straddler, "Autumn notes' own");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: straddler.clone(), project: Some(autumn.clone()) }));
    let own_ask = raise_free(&mut w, &straddler, "Which harvest?");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: root.clone(), project: Some(client_a.clone()) }));
    assert_eq!(w.item(&mine).project, None, "the premise: its own item stays outside projects");
    assert_eq!(w.store.find::<Ask>(own_ask.as_str()).unwrap().unwrap().project.as_ref(), Some(&autumn), "its ask is its own project's");
    let count = |w: &World| w.store.all::<Item>().unwrap().len();
    let before = count(&w);
    let at = json!({ "thread": straddler });
    cases_read_alike(
        &mut w,
        &World::agent(&straddler),
        "straddler",
        filing,
        vec![("closes on its own ask", closing_on(own_ask.as_str(), at.clone()), closing_on(GHOST_ASK, at), own_ask.to_string(), GHOST_ASK, RowKind::Ask)],
    );
    assert_eq!(count(&w), before, "nothing was filed");
    let close = |ask: &str| command("item.close", json!({ "item": mine, "proof": { "kind": "answer", "ask": ask } }));
    let item_before = snapshot(&w, &mine);
    let refused = w.refused(World::agent(&straddler), close(own_ask.as_str()));
    let missing = w.refused(World::agent(&straddler), close(GHOST_ASK));
    read_alike(&refused, own_ask.as_str(), &missing, GHOST_ASK, RowKind::Ask, "straddler closes its own item on its own ask");
    assert_eq!(snapshot(&w, &mine), item_before, "its item is as it was");
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

/// The member says yes to `ask`'s first part.
fn yes(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: None })
}

/// The hub sent `ask`'s first draft, to `recipient`, as raised.
fn draft_sent(ask: &AskId, recipient: &str) -> Command {
    Command::HubAnswerUsed(AnswerUse {
        ask: ask.clone(),
        part: "p1".into(),
        draft: Some(DraftSent { recipient: recipient.into(), text: "Hi".into() }),
        spend: None,
        last_message: None,
        unapplied: None,
    })
}

/// A thread whose role drafts outward binds a draft (`Draft.then`) only to
/// an item it sees (`#6791` N7): an open project's writer naming a sealed
/// item, another compartment's naming it, and a sealed writer naming an
/// open item each read word for word as naming a ghost item; no ask is
/// raised and the item is as it was, so no answer the hub later uses
/// closes it across the wall. A sealed writer still drafts a reply that
/// closes an item of its own compartment (Client A's writer, Client B's
/// item), and an open writer one of its own project: the member's yes and
/// the hub's send close each.
#[test]
fn an_outward_drafting_role_binds_a_draft_only_to_an_item_it_sees() {
    let mut w = World::new();
    let Walls { client_a, client_b, rival, launch, .. } = walls(&mut w);
    let press = w.role("press", |role| role.drafts_outward = true);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let b_out = w.outcome(&client_b, "Notes");
    let b_item = w.file(w.member(), item_under(&b_out, "Send Client B the summary")).0;
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Send the printer the proofs")).0;
    let writer = w.thread_in(&launch, &press, "The announcement");
    // A workspace role is open work's alone (`#7648` L4): sealed work drafts
    // outward in a press role of its own project.
    let rival_press = w.role("press", |role| {
        role.drafts_outward = true;
        role.scope = Scope::Project { project: rival.clone() };
    });
    let sealed_press = w.role("press", |role| {
        role.drafts_outward = true;
        role.scope = Scope::Project { project: client_a.clone() };
    });
    let rival_writer = w.thread_in(&rival, &rival_press, "Rival letters");
    let sealed_writer = w.thread_in(&client_a, &sealed_press, "Client letters");

    for (who, by, kept) in [("open writer", &writer, &secret), ("another vault's writer", &rival_writer, &secret), ("sealed writer", &sealed_writer, &open_item)] {
        let before = snapshot(&w, kept);
        let raised = asks(&w);
        let refused = w.refused(World::agent(by), raise_draft_then(kept, "To send"));
        let missing = w.refused(World::agent(by), raise_draft_then(&ghost(GHOST_ITEM), "To send"));
        read_alike(&refused, kept.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who} drafts a reply closing a kept item"));
        assert_eq!(snapshot(&w, kept), before, "{who}: the item is as it was");
        assert_eq!(asks(&w), raised, "{who}: no ask was raised");
    }

    for (who, by, item, recipient) in [("sealed writer, same compartment", &sealed_writer, &b_item, "Alex Moreno"), ("open writer, own project", &writer, &open_item, "Sam Okafor")] {
        let ask: AskId = made(&w.ok(World::agent(by), draft_then_to(recipient, item, "To send")));
        w.ok(w.member(), yes(&ask));
        let used = w.hub(draft_sent(&ask, recipient)).unwrap();
        assert!(matches!(used.output, Output::AnswerUsed), "{who}: {:?}", used.output);
        assert_eq!(w.item(item).state, ItemState::Closed, "{who}: the send closed the item");
        assert_eq!(w.ask(&ask).proved, vec![item.clone()], "{who}: the ask proves it");
    }
}

/// The workspace's own item, in no project and owed by no thread (as an
/// older record keeps one; no command files one so now), is open work's
/// alone: a sealed writer and another compartment's writer naming it in a
/// draft's `Draft.then` each read word for word as naming a ghost item, no
/// ask is raised and the item is as it was. An open writer still names it
/// (`#6791` N7).
#[test]
fn a_sealed_writer_never_binds_a_draft_to_the_workspaces_own_item() {
    let dir = std::env::temp_dir().join(format!("pill-draft-then-workspace-item-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let Walls { client_a, rival, launch, .. } = walls(&mut w);
    let press = w.role("press", |role| role.drafts_outward = true);
    let home = w.thread(None, "Setting up");
    let workspaces = owed_by(&mut w, &home, "Send the landlord the keys");
    // As an older record kept it: owed by no thread.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let changed = raw.execute("UPDATE r_item SET body = json_set(body, '$.thread', NULL), thread = NULL WHERE id = ?1", [workspaces.as_str()]).unwrap();
    assert_eq!(changed, 1, "the item is there to change");
    drop(raw);
    let item = w.item(&workspaces);
    assert_eq!((item.project, item.thread), (None, None), "the premise: the workspace's own item");
    let writer = w.thread_in(&launch, &press, "The announcement");
    // A workspace role is open work's alone (`#7648` L4): sealed work drafts
    // outward in a press role of its own project.
    let rival_press = w.role("press", |role| {
        role.drafts_outward = true;
        role.scope = Scope::Project { project: rival.clone() };
    });
    let sealed_press = w.role("press", |role| {
        role.drafts_outward = true;
        role.scope = Scope::Project { project: client_a.clone() };
    });
    let rival_writer = w.thread_in(&rival, &rival_press, "Rival letters");
    let sealed_writer = w.thread_in(&client_a, &sealed_press, "Client letters");

    for (who, by) in [("sealed writer", &sealed_writer), ("another vault's writer", &rival_writer)] {
        let before = snapshot(&w, &workspaces);
        let raised = asks(&w);
        for title in ["To send", ""] {
            let refused = w.refused(World::agent(by), raise_draft_then(&workspaces, title));
            let missing = w.refused(World::agent(by), raise_draft_then(&ghost(GHOST_ITEM), title));
            read_alike(&refused, workspaces.as_str(), &missing, GHOST_ITEM, RowKind::Item, &format!("{who} drafts a reply closing the workspace's item ({title:?})"));
        }
        assert_eq!(snapshot(&w, &workspaces), before, "{who}: the item is as it was");
        assert_eq!(asks(&w), raised, "{who}: no ask was raised");
    }
    reaches(&mut w, World::agent(&writer), raise_draft_then(&workspaces, "To send"), "open writer names the workspace's item");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An item a conversation the assistant holds owes (the owner's
/// assistant's) is never named in a draft's `Draft.then` by work or by
/// another conversation (`#6791` N7): an open project's worker and a Home
/// thread each get the same answer as for a ghost item, no row there; a
/// contact's own conversation, which raises no ask at all, the same refusal
/// word for word for both. No ask is raised. The assistant itself still
/// names it: past the guard, it is refused only as one whose role drafts
/// nothing outward (`may::draft_outward`), and raises nothing either.
#[test]
fn a_draft_never_closes_an_item_a_held_conversation_owes() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let owed = owed_by(&mut w, &assistant, "Book the dentist");
    let launch = w.project("Spring launch");
    let home = w.thread(None, "Setting up");
    let worker = w.thread(Some(&launch), "Print run");
    let (_, danas) = dana(&mut w, None);

    for (who, by) in [("worker", &worker), ("home", &home), ("Dana's conversation", &danas)] {
        let before = snapshot(&w, &owed);
        let raised = asks(&w);
        for title in ["To send", ""] {
            let what = format!("{who} drafts a reply closing the assistant's item ({title:?})");
            let refused = w.refused(World::agent(by), raise_draft_then(&owed, title));
            let missing = w.refused(World::agent(by), raise_draft_then(&ghost(GHOST_ITEM), title));
            if by == &danas {
                assert!(!matches!(refused, Rejected::NotFound { .. }), "{what}: refused before the item is looked up: {refused:?}");
                assert_eq!(format!("{refused} | {refused:?}"), format!("{missing} | {missing:?}"), "{what}: the item and a ghost read alike");
            } else {
                read_alike(&refused, owed.as_str(), &missing, GHOST_ITEM, RowKind::Item, &what);
            }
        }
        assert_eq!(snapshot(&w, &owed), before, "{who}: the item is as it was");
        assert_eq!(asks(&w), raised, "{who}: no ask was raised");
    }
    let raised = asks(&w);
    let refused = w.refused(World::agent(&assistant), raise_draft_then(&owed, "To send"));
    assert!(matches!(refused, Rejected::RoleMayNot { .. }), "the assistant names its own item, and is refused only as drafting nothing outward: {refused:?}");
    assert_eq!(asks(&w), raised, "the assistant raised nothing");
}

/// A probe of an ask: what it does, and the command naming the ask by id.
type AskProbe<'a> = (&'a str, Box<dyn Fn(&str) -> Command + 'a>);

/// From open work, withdrawing `kept`, changing it, starting a thread on
/// it and filing an item closing on it (at `at`) each read word for word as
/// for a ghost ask, and nothing is filed.
fn kept_ask_reads_as_missing(w: &mut World, who: &str, by: &ThreadId, kept: &AskId, at: serde_json::Value) {
    let withdraw = |ask: &str| command("ask.withdraw", json!({ "ask": ask, "note": "Not needed." }));
    let update = |ask: &str| command("ask.update", json!({ "ask": ask, "reason": "Clearer.", "title": "Send it" }));
    let started_on = |ask: &str| {
        let mut create = new_thread(None, "On it");
        create.ask = Some(ghost(ask));
        Command::ThreadCreate(create)
    };
    let items = |w: &World| w.store.all::<Item>().unwrap().len();
    let filed = items(w);
    let probes: Vec<AskProbe> = vec![
        ("withdraws it", Box::new(withdraw)),
        ("changes it", Box::new(update)),
        ("starts a thread on it", Box::new(started_on)),
        ("files an item closing on it", Box::new(move |ask: &str| filing(closing_on(ask, at.clone())))),
    ];
    for (what, probe) in &probes {
        let refused = w.refused(World::agent(by), probe(kept.as_str()));
        let missing = w.refused(World::agent(by), probe(GHOST_ASK));
        read_alike(&refused, kept.as_str(), &missing, GHOST_ASK, RowKind::Ask, &format!("{who} {what}"));
    }
    assert_eq!(items(w), filed, "{who}: nothing was filed");
}

/// An ask's row as the record keeps it, its revision aside.
fn ask_row(w: &World, ask: &AskId) -> serde_json::Value {
    let mut row = serde_json::to_value(w.ask(ask)).unwrap();
    row["rev"] = json!(null);
    row
}

/// A draft the member raised himself, on no item, in no thread and no
/// project, whose draft closes an item the owner's assistant owes once
/// sent (`Draft.then`), is the assistant's conversation's, not open work's
/// (`#6791` N7). It names no project, so no sealed wall holds it: the item
/// it closes does, as `Viewer::sees_ask` reads it. From an open project's
/// worker and a Home thread, withdrawing it, changing it, starting a
/// thread on it and filing an item closing on it each read word for word
/// as for a ghost ask, and the ask and its item are as they were; the
/// assistant still names it. A later draft to the same person, raised as
/// work's, is never merged into it across the held conversation
/// (`ask::draft_sides`), though a draft after that one joins it.
#[test]
fn a_members_draft_closing_an_item_a_held_conversation_owes_is_kept_from_open_work() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let owed = owed_by(&mut w, &assistant, "Book the dentist");
    let launch = w.project("Spring launch");
    let shelf = w.outcome(&launch, "Print");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let held: AskId = made(&w.ok(w.member(), draft_then_to("Dr. Bea", &owed, "To send")));
    let ask = w.ask(&held);
    assert_eq!((ask.item, ask.project, ask.thread), (None, None, None), "the member's own, on no item, in no project or thread");
    let before = ask_row(&w, &held);
    let item_before = snapshot(&w, &owed);

    for (who, by, at) in [("worker", &worker, json!({ "outcome": shelf })), ("home", &home, json!({ "thread": home }))] {
        kept_ask_reads_as_missing(&mut w, who, by, &held, at);
    }
    assert_eq!(ask_row(&w, &held), before, "the member's held draft is as it was");
    assert_eq!(snapshot(&w, &owed), item_before, "the assistant's item is as it was");
    reaches(&mut w, World::agent(&assistant), command("ask.update", json!({ "ask": held, "reason": "Clearer.", "title": "Send it" })), "the assistant names the member's draft closing its item");

    // A later draft to the same person, closing nothing, is work's: never
    // merged across the held conversation. One after it joins it.
    let Command::AskRaise(mut later) = draft_then_to("Dr. Bea", &owed, "To send") else { unreachable!() };
    later.parts[0].spec = PartSpec::Draft { recipient: "Dr. Bea".into(), text: "Hello".into(), quoted: String::new(), then: None, messages: Vec::new() };
    let after = later.clone();
    let works: AskId = made(&w.ok(w.member(), Command::AskRaise(later)));
    assert_ne!(works, held, "never merged into the member's held draft");
    assert!(w.ask(&held).merged.is_empty(), "the held draft took no draft of work");
    let joined: AskId = made(&w.ok(w.member(), Command::AskRaise(after)));
    assert_eq!(joined, works, "the premise: a draft after it, to the same person, joins it");
}

/// A draft the member raised himself, on no item, in no thread and no
/// project, whose draft closes a sealed item once sent (`Draft.then`), is
/// that sealed work's, not the workspace's open work (`#6791` N7). From an
/// open project's worker, its Hive and a Home thread, withdrawing it,
/// changing it, starting a thread on it and filing an item that closes on
/// it each read word for word as for a ghost ask, and it is as it was; an
/// open project's routine (its work, as its Hive reads an ask,
/// `setting::hive_sees_ask`) files nothing closing on it either. A later
/// draft to the same person, also in no project and raised by no thread,
/// is never merged into it across the wall (`ask::sealed_walls`). The
/// owner's assistant, the one thread of open work that may answer, edit or
/// split the member's asks, gets the same answer for each as for a ghost
/// ask, and neither the ask nor its sealed item changes. The
/// member's draft closing an open item is still open work's: seen by each,
/// and a later draft to the same person joins it.
#[test]
fn a_members_draft_closing_a_sealed_item_is_kept_from_open_work() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let Walls { client_a, launch, .. } = walls(&mut w);
    let vault = w.outcome(&client_a, "Contracts");
    let secret = w.file(w.member(), item_under(&vault, "Clause 9")).0;
    let shelf = w.outcome(&launch, "Print");
    let open_item = w.file(w.member(), item_under(&shelf, "Send the printer the proofs")).0;
    let kept: AskId = made(&w.ok(w.member(), draft_then_to("Alex Moreno", &secret, "To send")));
    let open: AskId = made(&w.ok(w.member(), draft_then_to("Sam Okafor", &open_item, "To send")));
    for id in [&kept, &open] {
        let ask = w.ask(id);
        assert_eq!((ask.item, ask.project, ask.thread), (None, None, None), "the member's own, on no item, in no project or thread");
    }
    let worker = w.thread(Some(&launch), "Print run");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Setting up");

    let update = |ask: &str| command("ask.update", json!({ "ask": ask, "reason": "Clearer.", "title": "Send it" }));
    let before = ask_row(&w, &kept);
    let secret_before = snapshot(&w, &secret);
    for (who, by, at) in [("worker", &worker, json!({ "outcome": shelf })), ("hive", &hive, json!({ "outcome": shelf })), ("home", &home, json!({ "thread": home }))] {
        kept_ask_reads_as_missing(&mut w, who, by, &kept, at);
        // The member's draft closing an open item is open work's: refused,
        // if at all, by the ask's own rules, never as no ask.
        reaches(&mut w, World::agent(by), update(open.as_str()), &format!("{who} names the member's open draft"));
    }
    // The owner's assistant, which may answer, edit and split the member's
    // asks: each reads the sealed draft as a ghost ask.
    let answer = |ask: &str| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ghost(ask), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: None });
    let edit = |ask: &str| Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: ghost(ask), part: "p1".into(), messages: vec!["Hi Alex".into()], patch: None, expect_rev: None });
    let split = |ask: &str| Command::AskSplit(AskSplit { ask: ghost(ask), part: None });
    let probes: Vec<AskProbe> = vec![("answers it", Box::new(answer)), ("edits it", Box::new(edit)), ("splits it", Box::new(split))];
    for (what, probe) in &probes {
        let refused = w.refused(World::agent(&assistant), probe(kept.as_str()));
        let missing = w.refused(World::agent(&assistant), probe(GHOST_ASK));
        read_alike(&refused, kept.as_str(), &missing, GHOST_ASK, RowKind::Ask, &format!("the owner's assistant {what}"));
    }
    reaches(&mut w, World::agent(&assistant), edit(open.as_str()), "the owner's assistant edits the member's open draft");
    let launch_routine = routine_in(&mut w, json!({ "kind": "project", "project": launch }), "Launch sweep");
    let by = Actor::Routine { routine: launch_routine };
    let at = json!({ "outcome": shelf });
    cases_read_alike(
        &mut w,
        &by,
        "open project's routine",
        filing,
        vec![("closes on the member's sealed draft", closing_on(kept.as_str(), at.clone()), closing_on(GHOST_ASK, at.clone()), kept.to_string(), GHOST_ASK, RowKind::Ask)],
    );
    reaches(&mut w, by, filing(closing_on(open.as_str(), at)), "open project's routine closes on the member's open draft");
    assert_eq!(ask_row(&w, &kept), before, "the member's sealed draft is as it was");
    assert_eq!(snapshot(&w, &secret), secret_before, "its sealed item is as it was");

    // A later draft to the same person, closing nothing: never merged
    // across the wall, yet merged into the member's open draft.
    let Command::AskRaise(mut to_alex) = draft_then_to("Alex Moreno", &open_item, "To send") else { unreachable!() };
    to_alex.parts[0].spec = PartSpec::Draft { recipient: "Alex Moreno".into(), text: "Hello".into(), quoted: String::new(), then: None, messages: Vec::new() };
    let mut to_sam = to_alex.clone();
    to_sam.parts[0].spec = PartSpec::Draft { recipient: "Sam Okafor".into(), text: "Hello".into(), quoted: String::new(), then: None, messages: Vec::new() };
    let alex: AskId = made(&w.ok(w.member(), Command::AskRaise(to_alex)));
    assert_ne!(alex, kept, "never merged into the member's sealed draft");
    assert!(w.ask(&kept).merged.is_empty(), "the sealed draft took no draft of open work");
    assert_eq!(w.ask(&alex).parts.len(), 1, "the later draft is its own ask");
    let sam: AskId = made(&w.ok(w.member(), Command::AskRaise(to_sam)));
    assert_eq!(sam, open, "a later draft joins the member's open draft to the same person");
    assert_eq!(w.ask(&open).parts.len(), 2, "both drafts to Sam, together");
}

// ---------------------------------------------------------------------------
// `ask.raise` naming a connection or an account to sign in to (`Connect`)
// (`itm_01M9R6TEN3HPTC39TD184FYFHH`, `#10667` P2-3).
// ---------------------------------------------------------------------------

const GHOST_CONNECTION: &str = "con_01JD0000000000000000000000";
const GHOST_ACCOUNT: &str = "No such key";
const SIGN_IN_CONTEXT: &str = "The nightly sync needs a fresh sign-in before tonight's run.";

/// A sign-in part naming `connection`, `account`, or both.
fn connect_part(connection: Option<&str>, account: Option<&str>) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Connect { connection: connection.map(ghost), account: account.map(Into::into), integration_id: None, integration_profile: None },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn part_of(spec: PartSpec) -> NewPart {
    NewPart { id: None, spec, required: true, recommended: None, on: None, blocks: Vec::new(), when: None }
}

fn text_part() -> NewPart {
    part_of(PartSpec::Text { question: "Which login should it use?".into(), multiline: false, initial: String::new(), placeholder: String::new() })
}

/// A question with no words: `ask::check_parts` refuses it on its own.
fn blank_text_part() -> NewPart {
    part_of(PartSpec::Text { question: String::new(), multiline: false, initial: String::new(), placeholder: String::new() })
}

/// A draft that closes `item` once it is sent (`Draft.then`).
fn draft_closing(item: &ItemId) -> NewPart {
    part_of(PartSpec::Draft { recipient: "Sam Okafor".into(), text: "Hello".into(), quoted: String::new(), then: Some(item.clone()), messages: Vec::new() })
}

/// An ask on no item, in `parts`, with `title` and `context`.
fn raise_connect(parts: Vec<NewPart>, title: &str, context: &str) -> Command {
    raise_connect_on(None, parts, title, context)
}

/// An ask on `item` (or none), in `parts`, with `title` and `context`.
fn raise_connect_on(item: Option<&ItemId>, parts: Vec<NewPart>, title: &str, context: &str) -> Command {
    let Command::AskRaise(mut raise) = raise_on(&ghost(GHOST_ITEM), "Sign in again") else { unreachable!() };
    raise.item = item.cloned();
    raise.title = title.into();
    raise.parts = parts;
    raise.brief.context = context.into();
    Command::AskRaise(raise)
}

/// A well-formed sign-in ask, and two malformed ones (no title, no
/// context) that `ask::raise` would refuse on their own: the wall answers
/// first, so neither tells a kept row from a ghost by being refused later.
const CONNECT_SHAPES: [(&str, &str, &str); 3] = [
    ("raises a sign-in", "Sign in again", SIGN_IN_CONTEXT),
    ("raises a sign-in with no title", "", SIGN_IN_CONTEXT),
    ("raises a sign-in with no context", "Sign in again", ""),
];

/// The parts an ask is raised in, naming one connection or account (by
/// the id or name given).
type Naming<'a> = Box<dyn Fn(&str) -> Vec<NewPart> + 'a>;

fn names_connection<'a>() -> Naming<'a> {
    Box::new(|c| vec![connect_part(Some(c), None)])
}

fn names_account<'a>() -> Naming<'a> {
    Box::new(|a| vec![connect_part(None, Some(a))])
}

fn ghost_of(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Connection => GHOST_CONNECTION,
        RowKind::Account => GHOST_ACCOUNT,
        other => panic!("no ghost for {other:?}"),
    }
}

/// `by` raising every shape of a sign-in naming `kept` (a row of `kind`)
/// reads word for word as naming a ghost one, and no ask is raised.
fn connect_reads_alike(w: &mut World, label: &str, by: &ThreadId, kind: RowKind, kept: &str, naming: &Naming) {
    connect_reads_alike_on(w, label, by, None, kind, kept, naming);
}

/// [`connect_reads_alike`], the ask on `item` (one `by` sees, or none).
fn connect_reads_alike_on(w: &mut World, label: &str, by: &ThreadId, item: Option<&ItemId>, kind: RowKind, kept: &str, naming: &Naming) {
    let gone = ghost_of(kind);
    let before = asks(w);
    for (shape, title, context) in CONNECT_SHAPES {
        let refused = w.refused(World::agent(by), raise_connect_on(item, naming(kept), title, context));
        let missing = w.refused(World::agent(by), raise_connect_on(item, naming(gone), title, context));
        read_alike(&refused, kept, &missing, gone, kind, &format!("{label}: {shape}"));
    }
    assert_eq!(asks(w), before, "{label}: no ask was raised");
}

/// A connection and a key account, each kept by `reach`.
struct Kept {
    connection: ConnectionId,
    account: String,
}

fn kept_by(w: &mut World, name: &str, reach: Reach) -> Kept {
    let connection: ConnectionId = made(&w.ok(
        w.member(),
        command("connection.make", json!({ "name": format!("{name} tool"), "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "a-tool" } })),
    ));
    let account = format!("{name} key");
    w.account(&account);
    for target in [ReachTarget::Connection { connection: connection.clone() }, ReachTarget::Account { account: account.clone() }] {
        w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target, reach: Some(reach.clone()), force: true }));
    }
    Kept { connection, account }
}

fn reach_only(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, ..Reach::nowhere() }
}

fn reach_compartment(compartment: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] }, ..Reach::nowhere() }
}

fn compartment_of(w: &World, project: &ProjectId) -> CompartmentId {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().compartment.expect("a sealed project's compartment")
}

/// Every caller's sign-in naming each kept connection and account reads
/// word for word as naming a ghost one.
fn every_connect_reads_alike(w: &mut World, callers: &[(&str, &ThreadId)], kept: &[(&str, &Kept)]) {
    for (who, by) in callers {
        for (whose, row) in kept {
            connect_reads_alike(w, &format!("{who} → {whose}'s connection"), by, RowKind::Connection, row.connection.as_str(), &names_connection());
            connect_reads_alike(w, &format!("{who} → {whose}'s account"), by, RowKind::Account, &row.account, &names_account());
        }
    }
}

/// Security (`#10667` P2-3): an agent's sign-in ask naming a connection or
/// an account kept for a sealed compartment it is outside is refused as
/// naming no such row, word for word as a ghost one, well formed or not,
/// and no ask is raised. Were it raised, the ask would be kept from its own
/// asker (`ask_sealed_for`), and its own `ask.withdraw` answering no ask
/// would tell the kept row from a ghost. Open callers (an open project's
/// worker, a Home thread, the owner's assistant) are kept from a resource
/// for a sealed compartment, a sealed project, another compartment, a
/// sealed thread and a sealed line; a sealed thread from another
/// compartment's, a sibling project's alone, and one for everything but
/// its own project; a straddler naming a sealed target. A contact's conversation
/// is refused before any row is read, alike for both.
#[test]
fn an_ask_never_names_a_sealed_connection_or_account() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let Walls { client_a, client_b, rival, launch, autumn } = walls(&mut w);
    let clients = compartment_of(&w, &client_a);
    let rivals = compartment_of(&w, &rival);
    let clause_review = w.thread(Some(&client_a), "Clause review");
    w.ok(w.member(), command("channel.add", json!({ "name": "Client desk", "kind": "example" })));
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Channel { channel: "Client desk".into() }, reach: Some(reach_compartment(&clients)), force: true }));

    let compartment = kept_by(&mut w, "Clients", reach_compartment(&clients));
    let project = kept_by(&mut w, "Client A", reach_only(&[&client_a]));
    let rivals_own = kept_by(&mut w, "Rival", reach_compartment(&rivals));
    let threads = kept_by(&mut w, "Clause review", Reach { threads: ThreadReach::Only { threads: vec![clause_review.clone()] }, ..Reach::nowhere() });
    let line = kept_by(&mut w, "Client desk", Reach { lines: vec!["Client desk".into()], ..Reach::nowhere() });
    let sibling = kept_by(&mut w, "Client B", reach_only(&[&client_b]));
    let all_but_a = kept_by(&mut w, "All but A", Reach { except: vec![client_a.clone()], ..Reach::everywhere() });

    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    every_connect_reads_alike(
        &mut w,
        &[("worker", &worker), ("home", &home), ("the owner's assistant", &assistant)],
        &[("the sealed compartment", &compartment), ("the sealed project", &project), ("another compartment", &rivals_own), ("a sealed thread", &threads), ("a sealed line", &line)],
    );

    let sealed = w.thread(Some(&client_a), "Clause 10");
    every_connect_reads_alike(
        &mut w,
        &[("sealed thread", &sealed)],
        &[("another compartment", &rivals_own), ("its sibling project alone", &sibling), ("everything but its own project", &all_but_a)],
    );

    let (straddler, _) = straddler_of(&mut w, &clause_review, &autumn);
    every_connect_reads_alike(
        &mut w,
        &[("straddler", &straddler)],
        &[("its root's project", &project), ("its root's compartment", &compartment), ("another compartment", &rivals_own)],
    );

    // A contact's conversation: refused before the wall, alike for both.
    let (_, conversation) = dana(&mut w, None);
    let before = asks(&w);
    for (kind, kept, naming) in [(RowKind::Connection, compartment.connection.to_string(), names_connection()), (RowKind::Account, compartment.account.clone(), names_account())] {
        let gone = ghost_of(kind);
        for (shape, title, context) in CONNECT_SHAPES {
            let refused = w.refused(World::agent(&conversation), raise_connect(naming(&kept), title, context));
            let missing = w.refused(World::agent(&conversation), raise_connect(naming(gone), title, context));
            let what = format!("a contact's conversation {shape} ({kind:?})");
            assert!(!matches!(refused, Rejected::NotFound { .. }), "{what}: refused before any row is read: {refused:?}");
            assert_eq!(refused.to_string(), missing.to_string(), "{what}: a kept row and a ghost read alike");
            assert_eq!(format!("{refused:?}"), format!("{missing:?}"), "{what}: a kept row and a ghost read alike");
        }
    }
    assert_eq!(asks(&w), before, "a contact's conversation raised no ask");
}

/// A sign-in naming both a connection and an account checks both; an ask
/// of several parts checks every sign-in in it: each kept row reads as a
/// ghost one, whatever open row stands beside it. An item the thread sees
/// (the ask's own, or one a draft of it closes) never ends the check
/// before the sign-in, and a part the ask's own rules refuse never answers
/// before the wall does. A blank account names
/// none, as `ask_sealed_for` reads it: beside an open connection the ask
/// is raised, and alone it is refused by the ask's own rules, never as no
/// account.
#[test]
fn every_row_a_sign_in_names_is_checked() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let clients = compartment_of(&w, &client_a);
    let kept = kept_by(&mut w, "Clients", reach_compartment(&clients));
    let open = kept_by(&mut w, "Launch", reach_only(&[&launch]));
    let worker = w.thread(Some(&launch), "Print run");
    let shelf = w.outcome(&launch, "Print");
    let seen = w.file(w.member(), item_under(&shelf, "Print quotes")).0;
    let (open_con, open_acct) = (open.connection.to_string(), open.account.clone());

    let cases: Vec<(&str, RowKind, String, Naming)> = vec![
        ("an open connection with a kept account", RowKind::Account, kept.account.clone(), Box::new(|a| vec![connect_part(Some(&open_con), Some(a))])),
        ("a kept connection with an open account", RowKind::Connection, kept.connection.to_string(), Box::new(|c| vec![connect_part(Some(c), Some(&open_acct))])),
        ("a question, then a kept connection", RowKind::Connection, kept.connection.to_string(), Box::new(|c| vec![text_part(), connect_part(Some(c), None)])),
        ("a question, then a kept account", RowKind::Account, kept.account.clone(), Box::new(|a| vec![text_part(), connect_part(None, Some(a))])),
        ("an open sign-in, then a kept connection", RowKind::Connection, kept.connection.to_string(), Box::new(|c| vec![connect_part(Some(&open_con), None), connect_part(Some(c), None)])),
        ("an open sign-in, then a kept account", RowKind::Account, kept.account.clone(), Box::new(|a| vec![connect_part(None, Some(&open_acct)), connect_part(None, Some(a))])),
        ("a draft closing a seen item, then a kept connection", RowKind::Connection, kept.connection.to_string(), Box::new(|c| vec![draft_closing(&seen), connect_part(Some(c), None)])),
        ("a draft closing a seen item, then a kept account", RowKind::Account, kept.account.clone(), Box::new(|a| vec![draft_closing(&seen), connect_part(None, Some(a))])),
        ("an empty question, then a kept connection", RowKind::Connection, kept.connection.to_string(), Box::new(|c| vec![blank_text_part(), connect_part(Some(c), None)])),
        ("an empty question, then a kept account", RowKind::Account, kept.account.clone(), Box::new(|a| vec![blank_text_part(), connect_part(None, Some(a))])),
    ];
    for (what, kind, kept_id, naming) in &cases {
        connect_reads_alike(&mut w, &format!("worker: {what}"), &worker, *kind, kept_id, naming);
    }
    // On an item it sees: the item passes, the sign-in is still checked.
    connect_reads_alike_on(&mut w, "worker: on a seen item, a kept connection", &worker, Some(&seen), RowKind::Connection, kept.connection.as_str(), &names_connection());
    connect_reads_alike_on(&mut w, "worker: on a seen item, a kept account", &worker, Some(&seen), RowKind::Account, &kept.account, &names_account());

    let before = asks(&w);
    let raised: AskId = made(&w.ok(World::agent(&worker), raise_connect(vec![connect_part(Some(&open_con), Some("   "))], "Sign in again", SIGN_IN_CONTEXT)));
    assert_eq!(asks(&w), before + 1, "an open connection with a blank account is raised");
    assert_eq!(w.ask(&raised).parts.len(), 1);
    let refused = w.refused(World::agent(&worker), raise_connect(vec![connect_part(None, Some("   "))], "Sign in again", SIGN_IN_CONTEXT));
    assert!(matches!(refused, Rejected::AskRefused { .. }), "a blank account alone is refused by the ask's own rules: {refused:?}");
    assert_eq!(asks(&w), before + 1, "nothing more was raised");
}

/// A thread raises a sign-in naming a connection or an account it sees,
/// and then changes and withdraws its own ask: an open project's worker
/// naming one of its project's and the workspace's, a Home thread one for
/// everywhere, a sealed thread one of its compartment's and one of its
/// own project's, and a sibling in the same compartment one of the
/// compartment's. For an open caller, one it is not covered by that names
/// nothing sealed is open, admitted alike (`target_seen`'s `!self.mine.sealed()
/// && !names_sealed`), and its ask is not kept from it (`ask_sealed_for`):
/// an open worker another open project's, and a Home thread an open
/// project's. Under the symmetric wall (`#12197` L3), a sealed thread or
/// straddler is refused any connection or account whose reach does not
/// cover it (including the workspace's and an open project's), reading
/// word for word as a missing one.
#[test]
fn a_thread_names_a_connection_or_account_it_sees() {
    let mut w = World::new();
    let Walls { client_a, client_b, launch, autumn, .. } = walls(&mut w);
    let clients = compartment_of(&w, &client_a);
    let compartment = kept_by(&mut w, "Clients", reach_compartment(&clients));
    let project = kept_by(&mut w, "Client A", reach_only(&[&client_a]));
    let own = kept_by(&mut w, "Launch", reach_only(&[&launch]));
    let shared = kept_by(&mut w, "Shared", Reach::everywhere());
    let theirs = kept_by(&mut w, "Autumn", reach_only(&[&autumn]));
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    let sealed = w.thread(Some(&client_a), "Clause 10");
    let sibling = w.thread(Some(&client_b), "Client B notes");

    for (who, by, whose, row) in [
        ("worker", &worker, "its project's", &own),
        ("worker", &worker, "the workspace's", &shared),
        ("home", &home, "the workspace's", &shared),
        ("sealed thread", &sealed, "its compartment's", &compartment),
        ("sealed thread", &sealed, "its project's", &project),
        ("sibling", &sibling, "its compartment's", &compartment),
        // Open caller, not covered, naming nothing sealed: open.
        ("worker", &worker, "another open project's", &theirs),
        ("home", &home, "an open project's", &own),
    ] {
        for (field, naming, target) in [("connection", names_connection(), row.connection.to_string()), ("account", names_account(), row.account.clone())] {
            let label = format!("{who} → {whose} {field}");
            let ask: AskId = made(&w.ok(World::agent(by), raise_connect(naming(&target), &format!("Sign in to {target}"), SIGN_IN_CONTEXT)));
            w.ok(World::agent(by), command("ask.update", json!({ "ask": ask, "reason": "Clearer.", "title": "Sign in once more" })));
            assert_eq!(w.ask(&ask).title, "Sign in once more", "{label}: its own ask is changed");
            w.ok(World::agent(by), command("ask.withdraw", json!({ "ask": ask, "note": "Not needed." })));
            assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "{label}: its own ask is withdrawn");
        }
    }

    // Symmetric wall: a sealed thread or straddler is never told of a
    // connection or account whose reach does not cover it (the workspace's
    // broad reach and an open project's do not reach into sealed work).
    let clause_review = w.thread(Some(&client_a), "Clause review");
    let (straddler, _) = straddler_of(&mut w, &clause_review, &autumn);
    every_connect_reads_alike(
        &mut w,
        &[("sealed thread", &sealed), ("straddler", &straddler)],
        &[("the workspace's", &shared), ("an open project's", &own)],
    );
}

/// The member and the hub are not held by a thread's wall: each raises a
/// sign-in naming a sealed compartment's connection or account, and so
/// does the record itself when the hub learns a sealed key was refused
/// (`hub.account_learned` → `account::raise_connect_ask`). That ask is the
/// compartment's: from an open project's worker, a Home thread and the
/// owner's assistant (the one thread of open work that may answer the
/// member's asks), withdrawing it, changing it, starting a thread on it,
/// filing an item closing on it and answering it each read word for word
/// as for a ghost ask (`ask_sealed_for`), and it is as it was. The
/// record's sign-in for an open key is open work's: the owner's assistant
/// withdraws it.
#[test]
fn the_member_and_the_hub_name_a_sealed_sign_in_kept_from_open_work() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let Walls { client_a, launch, .. } = walls(&mut w);
    let clients = compartment_of(&w, &client_a);
    let kept = kept_by(&mut w, "Clients", reach_compartment(&clients));
    let shared = kept_by(&mut w, "Shared", Reach::everywhere());
    let shelf = w.outcome(&launch, "Print");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");

    // The record's own sign-in, first: it raises one only while none is
    // open for that account.
    let learned = |w: &mut World, account: &str| -> AskId {
        w.hub(Command::HubAccountLearned(AccountLearned { account: account.into(), learned: Learned::SignIn { cause: "token expired".into() } })).unwrap();
        w.store
            .all::<Ask>()
            .unwrap()
            .into_iter()
            .find(|ask| ask.state == AskState::Open && ask.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { account: Some(name), .. } if name == account)))
            .expect("the record raised a sign-in")
            .id
    };
    let records_account = learned(&mut w, &kept.account);
    let open_sign_in = learned(&mut w, &shared.account);
    assert_ne!(records_account, open_sign_in, "one sign-in for each key");

    let members_connection: AskId = made(&w.ok(w.member(), raise_connect(names_connection()(kept.connection.as_str()), "Sign in to the client tool", SIGN_IN_CONTEXT)));
    let members_account: AskId = made(&w.ok(w.member(), raise_connect(names_account()(&kept.account), "Sign in to the client key", SIGN_IN_CONTEXT)));
    // One sign-in ask open at a time per connection: the hub's names a
    // second tool kept for Clients.
    let kept_too = kept_by(&mut w, "Clients too", reach_compartment(&clients));
    let hubs_connection: AskId = made(&w.hub(raise_connect(names_connection()(kept_too.connection.as_str()), "The client tool needs a sign-in", SIGN_IN_CONTEXT)).unwrap());
    let hubs_account: AskId = made(&w.hub(raise_connect(names_account()(&kept.account), "The client key was refused", SIGN_IN_CONTEXT)).unwrap());

    let answer = |ask: &str| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ghost(ask), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: None });
    for (whose, ask) in [
        ("the member's sign-in to a connection", &members_connection),
        ("the member's sign-in to an account", &members_account),
        ("the hub's sign-in to a connection", &hubs_connection),
        ("the hub's sign-in to an account", &hubs_account),
        ("the record's sign-in to a refused key", &records_account),
    ] {
        let before = ask_row(&w, ask);
        for (who, by, at) in [("worker", &worker, json!({ "outcome": shelf })), ("home", &home, json!({ "thread": home })), ("the owner's assistant", &assistant, json!({ "thread": assistant }))] {
            kept_ask_reads_as_missing(&mut w, &format!("{who} on {whose}:"), by, ask, at);
        }
        // The owner's assistant may answer the member's asks: this one
        // reads as a ghost ask.
        let refused = w.refused(World::agent(&assistant), answer(ask.as_str()));
        let missing = w.refused(World::agent(&assistant), answer(GHOST_ASK));
        read_alike(&refused, ask.as_str(), &missing, GHOST_ASK, RowKind::Ask, &format!("the owner's assistant answers {whose}"));
        assert_eq!(ask_row(&w, ask), before, "{whose} is as it was");
    }

    // The record's sign-in for an open key: open work's.
    w.ok(World::agent(&assistant), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: open_sign_in.clone(), note: String::new() }));
    assert_eq!(w.ask(&open_sign_in).state, AskState::Withdrawn, "the owner's assistant withdraws the open sign-in");
}
