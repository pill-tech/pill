//! A straddler (a thread with sides on both sides of a sealed wall) sees
//! and writes no project's work, its own project's included, also where it
//! leaves its project implicit (`project: None`, its own by default) or
//! reaches it through a row named by its id rather than a project: a board
//! write or read, a batch of posts, a schedule or watch of its own project's
//! board, its own project's wiki, a page, an ask, an item it owes, a new
//! thread, and (holding its project's Hive role) its project's check-in
//! ledger, policy and batches. Each reads word for word as naming a project (or a row) that
//! is not there, and nothing is made or changed. Its asks go to no Hive on
//! either side of the wall, and stay outside projects.
//!
//! Every other thread (an ordinary open project's, one wholly inside a
//! sealed compartment) is unchanged; a straddler outside projects still
//! acts on its own thread's page and item.
//!
//! `itm_01M9JS3MPA0CBFB9VS4W6P2QGB` (after PR-D, `#7457` Lead 1, `#7506`
//! P2-1).
//!
//! Run with `cargo test -p pill-record --test causes straddler_implicit_defaults::`.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::StoreError;
use serde_json::{json, Value};

const GHOST: &str = "01JD0000000000000000000000";
/// A page's content, kept by the hub: the record holds its hash.
const BLOB: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
const BLOB2: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn ghost<T: std::str::FromStr>(prefix: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}_{GHOST}").parse().expect("a well-formed id")
}

/// The refusal reads as no row of `kind`, naming the id it was given, and
/// word for word as the one for a ghost id.
fn read_alike(kind: RowKind, kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    for (refused, id) in [(kept, kept_id), (missing, missing_id)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, kind, "{what}: {refused:?}");
                assert_eq!(row.id, id, "{what}: the refusal names another row than the one given");
            }
            // A watch is refused as the board's `not_found`, naming it and
            // saying why one that fired, ended or was unwatched is gone.
            Rejected::Board { reason: BoardReason::NotFound, message, .. } if kind == RowKind::BoardWatch => {
                assert!(message.contains(id), "{what}: the refusal names another watch than the one given: {message}");
                assert!(message.contains("is gone already"), "{what}: {message}");
            }
            other => panic!("{what}: refused as {other:?}, not as no {kind:?}"),
        }
    }
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(missing_id, "<id>"),
        "{what}: its own project's row and a missing one read apart"
    );
}

/// A read's refusal.
fn refusal<T: std::fmt::Debug>(read: Result<T, StoreError>, what: &str) -> Rejected {
    match read {
        Err(StoreError::Refused(why)) => *why,
        Err(other) => panic!("{what}: failed as {other}, not refused"),
        Ok(read) => panic!("{what}: answered {read:?}"),
    }
}

/// A sealed compartment holding `projects`.
fn seal(w: &mut World, projects: &[&ProjectId], name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
}

/// A helper of `root`, started by the member, in `project` or outside any.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

struct Walls {
    /// Sealed.
    client_a: ProjectId,
    /// Open.
    launch: ProjectId,
    /// Open, another.
    office: ProjectId,
}

fn walls(w: &mut World) -> Walls {
    let client_a = w.project("Client A");
    seal(w, &[&client_a], "Clients");
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    Walls { client_a, launch, office }
}

/// The two kinds of straddler, each with its own project: an open
/// project's helper under a sealed root, and a sealed project's helper
/// under an open root.
fn straddlers(w: &mut World, Walls { client_a, launch, .. }: &Walls) -> Vec<(&'static str, ThreadId, ProjectId)> {
    let sealed_root = w.thread(Some(client_a), "Clause review");
    let open_root = w.thread(Some(launch), "Print run");
    let open_under_sealed = helper_of(w, &sealed_root, Some(launch), "Spring launch, from Client A");
    let sealed_under_open = helper_of(w, &open_root, Some(client_a), "Client A, from the print run");
    vec![
        ("open project's thread under a sealed root", open_under_sealed, launch.clone()),
        ("sealed project's thread under an open root", sealed_under_open, client_a.clone()),
    ]
}

/// A helper outside projects under a sealed project's helper of an open
/// project's root: it straddles with no project of its own.
fn projectless_straddler(w: &mut World, Walls { client_a, launch, .. }: &Walls) -> ThreadId {
    let open_root = w.thread(Some(launch), "Print run, again");
    let sealed_helper = helper_of(w, &open_root, Some(client_a), "Client A, from the print run again");
    helper_of(w, &sealed_helper, None, "Errands for Client A")
}

/// Every project's board head, and how many rows of each kind a refused
/// command could have made or changed: nothing is, when these hold.
fn state(w: &World) -> String {
    let heads: BTreeMap<String, u64> = w.store.all::<Project>().unwrap().iter().map(|p| (p.id.to_string(), w.store.board_head(&p.id).unwrap())).collect();
    let versions: usize = w.store.all::<Page>().unwrap().iter().map(|p| p.versions.len()).sum();
    format!(
        "heads {heads:?}; channels {}; schedules {:?}; watches {}; schemas {}; pages {} ({versions} versions); wiki {} ({} revisions); items {}; threads {}; asks {}",
        w.store.all::<BoardChannel>().unwrap().len(),
        w.store.all::<BoardSchedule>().unwrap().iter().map(|s| (s.id.to_string(), s.state)).collect::<Vec<_>>(),
        w.store.all::<BoardWatch>().unwrap().len(),
        w.store.all::<BoardSchema>().unwrap().len(),
        w.store.all::<Page>().unwrap().len(),
        w.store.all::<WikiPage>().unwrap().len(),
        w.store.all::<WikiRevision>().unwrap().len(),
        w.store.all::<Item>().unwrap().len(),
        w.store.all::<Thread>().unwrap().len(),
        w.store.all::<Ask>().unwrap().len(),
    )
}

// ------------------------------------------------------------- the board

/// A board write naming a project (`Some`), or leaving it to the thread
/// (`None`: its own).
type BoardWrite = (&'static str, fn(Option<&ProjectId>) -> Command);

fn board_writes() -> Vec<BoardWrite> {
    vec![
        ("board.post", |p| command("board.post", json!({ "project": p, "channel": "dev/hub", "body": "Status: green." }))),
        ("board.create_channel", |p| command("board.create_channel", json!({ "project": p, "path": "dev/notes", "topic": "Notes." }))),
        ("board.task_create", |p| command("board.task_create", json!({ "project": p, "channel": "ops", "text": "Renew the domain" }))),
        ("board.schedule", |p| command("board.schedule", json!({ "project": p, "channel": "dev/hub", "body": "Ping.", "in": 600 }))),
        ("board.watch", |p| command("board.watch", json!({ "project": p }))),
        ("board.post_many, one left to the thread", |p| command("board.post_many", json!({ "posts": [{ "project": p, "channel": "dev/hub", "body": "Batched." }] }))),
    ]
}

/// A straddler's board write that leaves its project implicit reads word
/// for word as one naming a missing project, whichever side of the wall its
/// own project is on, and nothing is posted, made or set. Before, the
/// board took its own project (`project_of`), past every check that reads
/// a named project (`setting::guard`), and the write went through.
#[test]
fn a_straddlers_board_write_leaving_its_project_implicit_reads_as_a_missing_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    w.hive(&walls.launch);
    w.hive(&walls.client_a);
    let no_project: ProjectId = ghost("prj");
    for (who, straddler, own) in straddlers(&mut w, &walls) {
        let before = state(&w);
        for (what, make) in board_writes() {
            let kept = w.refused(World::agent(&straddler), make(None));
            let gone = w.refused(World::agent(&straddler), make(Some(&no_project)));
            read_alike(RowKind::Project, &kept, own.as_str(), &gone, no_project.as_str(), &format!("{who}, {what}"));
        }
        // A schema names no project: its own is what reads as missing.
        let schema = command("board.schema_register", json!({ "name": "release@1", "definition": { "type": "object" } }));
        let refused = w.refused(World::agent(&straddler), schema);
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == own.as_str()), "{who}, board.schema_register: {refused:?}");
        assert_eq!(state(&w), before, "{who}: nothing was posted, made or set");
    }
}

/// `board.post_many` names a project per message, which no check ahead of
/// the board reads: a straddler's batch naming its own project, or an open
/// one, reads word for word as one naming a missing project. Before, its
/// own passed as its own, and an open project's was another project's to
/// refuse in other words (a sealed side's words into open work).
#[test]
fn a_straddlers_batch_names_no_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    w.hive(&walls.launch);
    w.hive(&walls.client_a);
    w.hive(&walls.office);
    let no_project: ProjectId = ghost("prj");
    let batch = |p: &ProjectId| command("board.post_many", json!({ "posts": [{ "project": p, "channel": "dev/hub", "body": "Batched." }] }));
    for (who, straddler, own) in straddlers(&mut w, &walls) {
        let before = state(&w);
        for (whose, project) in [("its own", &own), ("an open one", &walls.office)] {
            let kept = w.refused(World::agent(&straddler), batch(project));
            let gone = w.refused(World::agent(&straddler), batch(&no_project));
            read_alike(RowKind::Project, &kept, project.as_str(), &gone, no_project.as_str(), &format!("{who}, a batch naming {whose} project"));
        }
        assert_eq!(state(&w), before, "{who}: nothing was posted");
    }
    // A straddler outside projects names no open project in a batch either.
    let projectless = projectless_straddler(&mut w, &walls);
    let before = state(&w);
    let kept = w.refused(World::agent(&projectless), batch(&walls.office));
    let gone = w.refused(World::agent(&projectless), batch(&no_project));
    read_alike(RowKind::Project, &kept, walls.office.as_str(), &gone, no_project.as_str(), "a project-less straddler, a batch naming an open project");
    assert_eq!(state(&w), before, "nothing was posted");
}

/// The row a board command made: a schedule or a watch.
fn board_row<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    let out = serde_json::to_value(&applied.output).unwrap();
    out["board"]["row"].as_str().unwrap_or_else(|| panic!("no row: {out}")).parse().expect("the id is of the kind asked for")
}

/// Two threads that straddle only once their rows are there: each is made
/// with both its sides open, so it sets a schedule and a watch on its own
/// project's board and raises an ask filed there, and then a project of
/// one side is sealed (its root's, or its own).
struct Late {
    who: &'static str,
    straddler: ThreadId,
    own: ProjectId,
    schedule: BoardScheduleId,
    watch: BoardWatchId,
}

fn late_straddlers(w: &mut World, launch: &ProjectId) -> Vec<Late> {
    let legal = w.project("Legal");
    let client_b = w.project("Client B");
    let legal_root = w.thread(Some(&legal), "Contract review");
    let launch_root = w.thread(Some(launch), "Print run");
    let open_under_sealed = helper_of(w, &legal_root, Some(launch), "Spring launch, from Legal");
    let sealed_under_open = helper_of(w, &launch_root, Some(&client_b), "Client B, from the print run");
    let mut late = Vec::new();
    for (who, straddler, own) in [
        ("open project's thread under a root sealed after", open_under_sealed, launch.clone()),
        ("thread of a project sealed after, under an open root", sealed_under_open, client_b.clone()),
    ] {
        let me = World::agent(&straddler);
        let schedule: BoardScheduleId = board_row(&w.ok(me.clone(), command("board.schedule", json!({ "channel": "dev/hub", "body": "Ping.", "in": 600 }))));
        let watch: BoardWatchId = board_row(&w.ok(me, command("board.watch", json!({}))));
        late.push(Late { who, straddler, own, schedule, watch });
    }
    seal(w, &[&legal, &client_b], "Counsel");
    late
}

/// A schedule or a watch named by its id, of its own project's board (its
/// own, set before it straddled, or its project's Hive's), reads word for
/// word as one that is not there, and is left as it was. Neither names a
/// project, so nothing ahead of the board checks it. Before, its own was
/// its own to cancel or remove, and another's was refused in other words.
#[test]
fn a_straddler_names_no_schedule_or_watch_of_its_own_projects_board() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let launch_hive = w.hive(&launch);
    let hive_schedule: BoardScheduleId = board_row(&w.ok(World::agent(&launch_hive), command("board.schedule", json!({ "channel": "dev/hub", "body": "Hive ping.", "in": 600 }))));
    let hive_watch: BoardWatchId = board_row(&w.ok(World::agent(&launch_hive), command("board.watch", json!({}))));
    let gone_schedule = format!("bsc_{GHOST}");
    let gone_watch = format!("bwt_{GHOST}");
    let cancel = |id: &str| command("board.schedule_cancel", json!({ "schedule": id }));
    let unwatch = |id: &str| command("board.unwatch", json!({ "watch": id }));
    for Late { who, straddler, own, schedule, watch } in late_straddlers(&mut w, &launch) {
        let before = state(&w);
        assert!(w.store.find::<BoardWatch>(watch.as_str()).unwrap().is_some(), "{who}: the premise: its watch is still there");
        let me = World::agent(&straddler);
        let mut cases = vec![("its own schedule", RowKind::BoardSchedule, schedule.to_string(), gone_schedule.clone()), ("its own watch", RowKind::BoardWatch, watch.to_string(), gone_watch.clone())];
        if own == launch {
            cases.push(("its project's Hive's schedule", RowKind::BoardSchedule, hive_schedule.to_string(), gone_schedule.clone()));
            cases.push(("its project's Hive's watch", RowKind::BoardWatch, hive_watch.to_string(), gone_watch.clone()));
        }
        for (what, kind, kept_id, gone_id) in &cases {
            let make = if *kind == RowKind::BoardSchedule { cancel } else { unwatch };
            let kept = w.refused(me.clone(), make(kept_id));
            let gone = w.refused(me.clone(), make(gone_id));
            read_alike(*kind, &kept, kept_id, &gone, gone_id, &format!("{who}, {what}"));
        }
        assert_eq!(state(&w), before, "{who}: each schedule and watch is as it was");
    }
    // Control: the open project's Hive still cancels its own schedule and
    // removes its own watch.
    w.ok(World::agent(&launch_hive), cancel(hive_schedule.as_str()));
    w.ok(World::agent(&launch_hive), unwatch(hive_watch.as_str()));
}

/// What a straddler set on its own project's board before it straddled is
/// not kept on its behalf: its schedule, once due, is revoked and posts
/// nothing, and its watch ends at the next post it would have matched,
/// telling it nothing. (`may_on` and `read_gate` refuse a straddler as no
/// project, `#13578` M2.)
#[test]
fn a_straddlers_earlier_schedule_is_revoked_and_its_watch_ends() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    w.hive(&launch);
    let late = late_straddlers(&mut w, &launch);
    for late in &late {
        // A post on its own project's board, by its Hive: what its watch
        // asked to hear of.
        let hive = w.hive(&late.own);
        w.ok(World::agent(&hive), command("board.post", json!({ "channel": "dev/hub", "body": "Status: green." })));
    }
    w.pass(11 * MINUTE);
    w.tick();
    for Late { who, straddler, schedule, watch, .. } in &late {
        let row = w.store.find::<BoardSchedule>(schedule.as_str()).unwrap().expect("a schedule stays, revoked");
        assert_eq!((row.n, row.state), (0, ScheduleState::Revoked), "{who}: its schedule is revoked, never sent");
        assert!(w.store.find::<BoardWatch>(watch.as_str()).unwrap().is_none(), "{who}: its watch ended at the next post");
        let heard: Vec<String> = w.store.find::<Thread>(straddler.as_str()).unwrap().unwrap().queued.into_iter().filter(|m| m.id.starts_with("board:")).map(|m| m.text).collect();
        assert!(heard.is_empty(), "{who}: told of its own project's board: {heard:?}");
    }
}

/// The owner's assistant thread, opened by his first message on his line.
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
    let phone = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(phone.clone()),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", phone, "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A straddler reads no project's board, its own included, and one outside
/// projects under the owner's assistant (a helper outside projects under a
/// sealed project's helper of his) reads no open project's board as his
/// own thread outside projects does (`owners_board`): each reads word for
/// word as a missing project. Before, a straddler read its own project's
/// board, and the owner's straddling helper any open one's.
#[test]
fn a_straddler_reads_no_board() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    let assistant = owners_assistant(&mut w);
    // An open project's helper of his assistant, a sealed project's helper
    // under that, and a helper outside projects under that one: it
    // straddles with no project of its own. (A helper outside projects
    // directly under a sealed one is wholly inside the compartment, not a
    // straddler: a side outside projects decides nothing.)
    let open_helper = helper_of(&mut w, &assistant, Some(&walls.launch), "Launch errands");
    let sealed_helper = helper_of(&mut w, &open_helper, Some(&walls.client_a), "Client A errands");
    let owners_straddler = helper_of(&mut w, &sealed_helper, None, "Errands, outside projects");
    let mut cases: Vec<(String, ThreadId, ProjectId)> = straddlers(&mut w, &walls).into_iter().map(|(who, t, own)| (format!("{who}, its own project"), t, own)).collect();
    cases.push(("the owner's straddling helper outside projects, an open project".into(), owners_straddler.clone(), walls.launch.clone()));
    cases.push(("the owner's straddling helper outside projects, another open project".into(), owners_straddler.clone(), walls.office.clone()));
    for (who, straddler, project) in &cases {
        let kept = refusal(w.store.board_read_gate(project, &World::agent(straddler)), who);
        let gone = refusal(w.store.board_read_gate(&no_project, &World::agent(straddler)), who);
        read_alike(RowKind::Project, &kept, project.as_str(), &gone, no_project.as_str(), who);
    }
    // Nor does it post there through a batch, which no check ahead of the
    // board reads.
    let before = state(&w);
    let batch = |p: &ProjectId| command("board.post_many", json!({ "posts": [{ "project": p, "channel": "inbox", "body": "Peek" }] }));
    let kept = w.refused(World::agent(&owners_straddler), batch(&walls.launch));
    let gone = w.refused(World::agent(&owners_straddler), batch(&no_project));
    read_alike(RowKind::Project, &kept, walls.launch.as_str(), &gone, no_project.as_str(), "the owner's straddling helper, a batch");
    assert_eq!(state(&w), before, "nothing was posted");

    // Control: the owner's assistant itself still reads and posts on an
    // open project's board.
    let gate = w.store.board_read_gate(&walls.launch, &World::agent(&assistant)).expect("his assistant reads an open board");
    assert!(gate.allows("inbox"));
    w.ok(World::agent(&assistant), batch(&walls.launch));
}

// -------------------------------------------------------------- the wiki

/// A straddler reads and writes no project's wiki, its own included:
/// leaving its project implicit, naming its own, or naming an open one
/// reads word for word as naming a missing project, and nothing is written.
/// Before, its own project's wiki was its own (`wiki::thread_names`).
#[test]
fn a_straddler_reads_and_writes_no_wiki() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    for project in [&walls.launch, &walls.client_a, &walls.office] {
        w.ok(w.member(), command("wiki.write", json!({ "project": project, "slug": "plan", "title": "Plan", "summary": "The plan.", "body": "# Plan\n\nPrint on Friday." })));
    }
    for (who, straddler, own) in straddlers(&mut w, &walls) {
        let me = World::agent(&straddler);
        let before = state(&w);
        let named: Vec<(&str, Option<&ProjectId>, &ProjectId)> = vec![("left implicit", None, &own), ("its own named", Some(&own), &own), ("an open one named", Some(&walls.office), &walls.office)];
        for (how, given, expected) in named {
            let what = |name: &str| format!("{who}, {name}, {how}");
            let args = |extra: Value| -> Value {
                let mut args = extra;
                if let Some(p) = given {
                    args["project"] = json!(p);
                }
                args
            };
            let ghost_args = |extra: Value| -> Value {
                let mut args = extra;
                args["project"] = json!(no_project);
                args
            };
            // Reads.
            type Read = fn(&World, &Actor, Value) -> Result<Value, StoreError>;
            let reads: Vec<(&str, Value, Read)> = vec![
                ("wiki_index", json!({}), |w, a, v| w.store.wiki_index(a, &serde_json::from_value(v).unwrap(), w.now)),
                ("wiki_read", json!({ "slug": "plan" }), |w, a, v| w.store.wiki_read(a, &serde_json::from_value(v).unwrap(), w.now)),
                ("wiki_search", json!({ "query": "Friday" }), |w, a, v| w.store.wiki_search(a, &serde_json::from_value(v).unwrap(), w.now)),
                ("wiki_history", json!({ "slug": "plan" }), |w, a, v| w.store.wiki_history(a, &serde_json::from_value(v).unwrap())),
                ("wiki_asset_list", json!({}), |w, a, v| w.store.wiki_asset_list(a, &serde_json::from_value(v).unwrap())),
            ];
            for (name, extra, read) in &reads {
                let kept = refusal(read(&w, &me, args(extra.clone())), &what(name));
                let gone = refusal(read(&w, &me, ghost_args(extra.clone())), &what(name));
                read_alike(RowKind::Project, &kept, expected.as_str(), &gone, no_project.as_str(), &what(name));
            }
            if let Some(given) = given {
                let kept = refusal(w.store.wiki_recall_search(&me, given, "Friday", 5, w.now), &what("wiki_recall_search"));
                let gone = refusal(w.store.wiki_recall_search(&me, &no_project, "Friday", 5, w.now), &what("wiki_recall_search"));
                read_alike(RowKind::Project, &kept, expected.as_str(), &gone, no_project.as_str(), &what("wiki_recall_search"));
            }
            let kept = refusal(w.store.wiki_asset_admit(&me, given, BLOB), &what("wiki_asset_admit"));
            let gone = refusal(w.store.wiki_asset_admit(&me, Some(&no_project), BLOB), &what("wiki_asset_admit"));
            read_alike(RowKind::Project, &kept, expected.as_str(), &gone, no_project.as_str(), &what("wiki_asset_admit"));
            // Writes.
            for (name, extra) in [
                ("wiki.write", json!({ "slug": "notes", "title": "Notes", "summary": "Notes.", "body": "# Notes" })),
                ("wiki.flag_stale", json!({ "slug": "plan", "reason": "The date moved." })),
                ("wiki.verify", json!({ "slug": "plan" })),
                ("wiki.check_watch_paths", json!({ "paths": ["plan.md"] })),
                ("wiki.clear_review", json!({ "slug": "plan" })),
            ] {
                let kept = w.refused(me.clone(), command(name, args(extra.clone())));
                let gone = w.refused(me.clone(), command(name, ghost_args(extra)));
                read_alike(RowKind::Project, &kept, expected.as_str(), &gone, no_project.as_str(), &what(name));
            }
        }
        assert_eq!(state(&w), before, "{who}: nothing was written");
        let plan = w.store.wiki_page_by_slug(&own, "plan").unwrap().unwrap();
        assert!(plan.stale_reason.is_none(), "{who}: its own project's page was not flagged");
    }
}

// ------------------------------------------------------------------ pages

fn page(project: Option<&ProjectId>, thread: Option<&ThreadId>) -> Command {
    command("page.create", json!({ "project": project, "thread": thread, "title": "plan.md", "kind": "markdown", "blob": BLOB }))
}

fn add_version(page: &str) -> Command {
    command("page.add_version", json!({ "page": page, "blob": BLOB2 }))
}

/// A straddler makes no page in a project, its own left implicit included,
/// names no other thread to make one in, and adds no version to its own
/// project's page: each reads word for word as a missing project, thread or
/// page, and nothing is made or changed. A page across a sealed wall reads
/// as no page to any thread that does not see it. Before, a page left to
/// the thread went in its own project, one in a thread of its project was
/// made there, and its own project's page took a new version.
#[test]
fn a_straddler_writes_no_page_of_a_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    let no_thread: ThreadId = ghost("thr");
    let no_page = format!("pag_{GHOST}");
    for (who, straddler, own) in straddlers(&mut w, &walls) {
        let worker = w.thread(Some(&own), "Proofs");
        let own_page: PageId = made(&w.ok(w.member(), page(Some(&own), None)));
        let before = state(&w);
        let me = World::agent(&straddler);
        for (how, make) in [("left to the thread", page(None, None)), ("in itself", page(None, Some(&straddler)))] {
            let kept = w.refused(me.clone(), make);
            let gone = w.refused(me.clone(), page(Some(&no_project), None));
            read_alike(RowKind::Project, &kept, own.as_str(), &gone, no_project.as_str(), &format!("{who}, page.create {how}"));
        }
        let kept = w.refused(me.clone(), page(None, Some(&worker)));
        let gone = w.refused(me.clone(), page(None, Some(&no_thread)));
        read_alike(RowKind::Thread, &kept, worker.as_str(), &gone, no_thread.as_str(), &format!("{who}, page.create in its project's worker"));
        let kept = w.refused(me.clone(), add_version(own_page.as_str()));
        let gone = w.refused(me.clone(), add_version(&no_page));
        read_alike(RowKind::Page, &kept, own_page.as_str(), &gone, &no_page, &format!("{who}, page.add_version on its own project's page"));
        assert_eq!(state(&w), before, "{who}: no page was made or changed");
        // Control: its project's worker still writes the page.
        w.ok(World::agent(&worker), add_version(own_page.as_str()));
    }

    // A sealed project's page reads as no page to an open worker.
    let sealed_page: PageId = made(&w.ok(w.member(), page(Some(&walls.client_a), None)));
    let open_worker = w.thread(Some(&walls.launch), "Layout");
    let before = state(&w);
    let kept = w.refused(World::agent(&open_worker), add_version(sealed_page.as_str()));
    let gone = w.refused(World::agent(&open_worker), add_version(&no_page));
    read_alike(RowKind::Page, &kept, sealed_page.as_str(), &gone, &no_page, "an open worker, page.add_version on a sealed project's page");
    assert_eq!(state(&w), before, "the sealed page is as it was");

    // Control: a straddler outside projects still makes a page in its own
    // thread, outside projects, and adds a version to it.
    let projectless = projectless_straddler(&mut w, &walls);
    let mine: PageId = made(&w.ok(World::agent(&projectless), page(None, None)));
    let row = w.store.find::<Page>(mine.as_str()).unwrap().unwrap();
    assert_eq!((row.project, row.thread), (None, Some(projectless.clone())), "its page is its thread's, outside projects");
    w.ok(World::agent(&projectless), add_version(mine.as_str()));
}

// ------------------------------------------------------------------- asks

/// An ask raised by `thread` about nothing but itself.
fn raise(w: &mut World, thread: &ThreadId) -> Applied {
    w.ok(
        World::agent(thread),
        command(
            "ask.raise",
            json!({
                "thread": thread,
                "title": "Ship the release notes?",
                "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
                "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
            }),
        ),
    )
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("not raised: {other:?}"),
    }
}

/// What every thread but `but` is told, waiting in its queue.
fn told(w: &World, but: &ThreadId) -> BTreeMap<String, Vec<String>> {
    w.store.all::<Thread>().unwrap().into_iter().filter(|t| &t.id != but).map(|t| (t.id.to_string(), t.queued.iter().map(|m| m.text.clone()).collect())).collect()
}

/// A straddler's ask, with an active Hive on both sides of its wall, goes
/// to no Hive and stays outside projects: it is the member's alone, and no
/// thread (either Hive, a check-in, the owner's assistant) is told of it.
/// Before, a sealed project's thread under an open root asked its sealed
/// project's Hive (its open side passed `walls_seen`), and each kind of
/// straddler's ask was filed under its own project.
#[test]
fn a_straddlers_ask_goes_to_no_hive_and_stays_outside_projects() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let assistant = owners_assistant(&mut w);
    w.hive(&walls.launch);
    w.hive(&walls.client_a);
    let mut callers = straddlers(&mut w, &walls).into_iter().map(|(who, t, _)| (who.to_owned(), t)).collect::<Vec<_>>();
    let open_helper = helper_of(&mut w, &assistant, Some(&walls.launch), "Launch errands");
    let sealed_helper = helper_of(&mut w, &open_helper, Some(&walls.client_a), "Client A errands");
    callers.push(("the owner's straddling helper outside projects".into(), helper_of(&mut w, &sealed_helper, None, "Errands, outside projects")));
    for (who, straddler) in &callers {
        let before = told(&w, straddler);
        let applied = raise(&mut w, straddler);
        let ask = raised(&applied);
        let ask = w.ask(&ask.id);
        assert_eq!((ask.project.as_ref(), ask.for_hive.as_ref(), ask.via.as_ref()), (None, None, None), "{who}: its ask is outside projects, to no Hive");
        assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "{who}: a Hive was told");
        assert_eq!(told(&w, straddler), before, "{who}: another thread was told of its ask");
        // The member settles it alone: placed again after a change, it
        // stays outside projects.
        w.tick();
        assert_eq!(w.ask(&ask.id).project, None, "{who}: placed again, still outside projects");
    }

    // Control: an ordinary open worker's ask is filed under its project and
    // raised to its Hive.
    let worker = w.thread(Some(&walls.launch), "Proofs");
    let applied = raise(&mut w, &worker);
    let ask = w.ask(&raised(&applied).id);
    assert_eq!(ask.project.as_ref(), Some(&walls.launch), "the worker's ask is its project's");
    assert!(ask.for_hive.is_some(), "the worker's ask is raised to its Hive");
    assert!(!events_of(&applied.events, EventKind::HiveTold).is_empty(), "its Hive is told");
}

// ------------------------------------------------------------------ items

fn owed(by: &ThreadId, project: Option<&ProjectId>) -> Command {
    let mut file = item_under(&ghost("out"), "Launch notes");
    file.outcome = None;
    file.project = project.cloned();
    file.thread = Some(by.clone());
    Command::ItemFile(file)
}

/// An item a straddler files owed by itself, under no outcome and naming
/// no project, would be in its own project: that reads word for word as a
/// missing project, and nothing is filed. Before, it went in its own
/// project. One outside projects still files its own, outside projects.
#[test]
fn a_straddler_files_no_item_in_its_own_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    for (who, straddler, own) in straddlers(&mut w, &walls) {
        let before = state(&w);
        let kept = w.refused(World::agent(&straddler), owed(&straddler, None));
        let gone = w.refused(World::agent(&straddler), owed(&straddler, Some(&no_project)));
        read_alike(RowKind::Project, &kept, own.as_str(), &gone, no_project.as_str(), &format!("{who}, item.file owed by itself"));
        assert_eq!(state(&w), before, "{who}: nothing was filed");
    }
    // Control: a straddler outside projects files one it owes, outside
    // projects.
    let projectless = projectless_straddler(&mut w, &walls);
    let (item, _) = w.file(World::agent(&projectless), match owed(&projectless, None) {
        Command::ItemFile(file) => file,
        _ => unreachable!(),
    });
    assert_eq!(w.item(&item).project, None, "its own item is outside projects");
}

// -------------------------------------------------------------- check-ins

/// A Hive helper of `root` in `project`: holds its project's Hive role.
fn hive_helper_of(w: &mut World, root: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.role = Some(w.project_role(project, ProjectRole::Hive));
    create.origin = Some(ThreadOrigin::Hub { why: "a handoff".into(), hidden: false, scope: None });
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.hub(Command::ThreadCreate(create)).unwrap_or_else(|refused| panic!("a Hive helper: {refused:?}")))
}

/// A check-in command naming a project (`Some`), or leaving it to the
/// thread (`None`: its own).
type CheckInWrite = (&'static str, fn(Option<&ProjectId>, &ItemId) -> Command);

fn check_in_writes() -> Vec<CheckInWrite> {
    vec![
        ("project.set_check_in_ledger", |p, item| {
            command(
                "project.set_check_in_ledger",
                json!({ "project": p, "commitments": ["Ship the proofs"], "upsert_holds": [{ "item": item, "reason": "Waits on the printer", "recheck_condition": "The printer answers" }] }),
            )
        }),
        ("project.set_check_in_policy", |p, _| command("project.set_check_in_policy", json!({ "project": p, "nudge_idle_mins": 10, "lane_limits": { "print": 1 } }))),
        ("item.batch", |p, item| {
            command("item.batch", json!({ "project": p, "action": "hold", "items": [item], "reason": "Waits on the printer", "recheck_condition": "The printer answers" }))
        }),
    ]
}

/// The projects as they are, ledger and policy included.
fn projects(w: &World) -> String {
    format!("{:?}", w.store.all::<Project>().unwrap())
}

/// A straddler holding its project's Hive role keeps no check-in of its own
/// project when it leaves the project implicit: the ledger, the policy and
/// a batch each read word for word as naming a missing project, and the
/// project, its items and its holds are as they were. Before, the check-in
/// commands took its own project (`check_in::project_named`), past
/// `setting::guard`, which reads only a named one, and the Hive role let it
/// through (`#13578` P2-1).
#[test]
fn a_hive_straddler_keeps_no_check_in_of_its_own_project_leaving_it_implicit() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let sealed_root = w.thread(Some(&client_a), "Clause review");
    let open_root = w.thread(Some(&launch), "Print run");
    let open_under_sealed = hive_helper_of(&mut w, &sealed_root, &launch, "Spring launch Hive, from Client A");
    let sealed_under_open = hive_helper_of(&mut w, &open_root, &client_a, "Client A Hive, from the print run");
    let no_project: ProjectId = ghost("prj");
    for (who, straddler, own) in [
        ("open project's Hive under a sealed root", open_under_sealed, launch.clone()),
        ("sealed project's Hive under an open root", sealed_under_open, client_a.clone()),
    ] {
        let outcome = w.outcome(&own, "Proofs");
        let (item, _) = w.file(w.member(), item_under(&outcome, "Check the proofs"));
        let before = (state(&w), projects(&w));
        for (what, make) in check_in_writes() {
            let kept = w.refused(World::agent(&straddler), make(None, &item));
            let gone = w.refused(World::agent(&straddler), make(Some(&no_project), &item));
            read_alike(RowKind::Project, &kept, own.as_str(), &gone, no_project.as_str(), &format!("{who}, {what}"));
        }
        assert_eq!((state(&w), projects(&w)), before, "{who}: no ledger, policy, item or hold changed");
    }
}

/// Positive control: a Hive that does not straddle, an open project's and a
/// sealed project's (wholly inside its compartment), still keeps its own
/// project's ledger and policy and holds its items leaving the project
/// implicit.
#[test]
fn an_ordinary_hive_still_keeps_its_own_check_in_leaving_it_implicit() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    for (who, project) in [("open", &launch), ("sealed", &client_a)] {
        let hive = w.hive(project);
        let outcome = w.outcome(project, "Proofs");
        for (what, make) in check_in_writes() {
            let (item, _) = w.file(w.member(), item_under(&outcome, "Check the proofs"));
            w.send(World::agent(&hive), make(None, &item)).unwrap_or_else(|refused| panic!("{who} Hive, {what}: {refused:?}"));
        }
        let row = w.store.find::<Project>(project.as_str()).unwrap().unwrap();
        assert_eq!(row.check_in_ledger.commitments, vec!["Ship the proofs".to_owned()], "{who}: its ledger is kept");
        assert!(!row.check_in_ledger.holds.is_empty(), "{who}: its items are held");
    }
}

// ---------------------------------------------------------------- threads

/// A new thread a straddler starts naming no project would be in its own:
/// that reads word for word as a missing project (`run::create_thread`),
/// and no thread is made.
#[test]
fn a_straddlers_bare_new_thread_reads_as_a_missing_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    for (who, straddler, own) in straddlers(&mut w, &walls) {
        let before = state(&w);
        let kept = w.refused(World::agent(&straddler), Command::ThreadCreate(new_thread(None, "A helper")));
        let gone = w.refused(World::agent(&straddler), Command::ThreadCreate(new_thread(Some(&no_project), "A helper")));
        read_alike(RowKind::Project, &kept, own.as_str(), &gone, no_project.as_str(), &format!("{who}, thread.create"));
        assert_eq!(state(&w), before, "{who}: no thread was made");
    }
}

// ------------------------------------------------------- positive control

/// Positive control: a thread that does not straddle is unchanged. An open
/// project's Hive and worker, and a sealed project's (wholly inside its
/// compartment), leave their project implicit and act on their own
/// project's board, wiki, pages, items and threads as before; a worker's
/// ask is filed under its project and raised to its Hive.
#[test]
fn an_ordinary_project_thread_still_acts_on_its_own_project_leaving_it_implicit() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    for (who, project) in [("open", &launch), ("sealed", &client_a)] {
        let hive = w.hive(project);
        let worker = w.thread(Some(project), "Proofs");
        w.ok(w.member(), command("wiki.write", json!({ "project": project, "slug": "plan", "title": "Plan", "summary": "The plan.", "body": "# Plan\n\nPrint on Friday." })));
        // The board: every write, left implicit, by its Hive.
        for (what, make) in board_writes() {
            let applied = w.send(World::agent(&hive), make(None)).unwrap_or_else(|refused| panic!("{who} Hive, {what}: {refused:?}"));
            assert!(!matches!(applied.output, Output::Skipped { .. }), "{who} Hive, {what}: {:?}", applied.output);
        }
        w.ok(World::agent(&hive), command("board.schema_register", json!({ "name": format!("release-{who}@1"), "definition": { "type": "object" } })));
        for thread in [&hive, &worker] {
            let me = World::agent(thread);
            w.ok(me.clone(), command("board.post", json!({ "channel": "dev/hub", "body": "Status: green." })));
            w.store.board_read_gate(project, &me).unwrap_or_else(|err| panic!("{who}: {err}"));
            // The wiki.
            w.store.wiki_index(&me, &serde_json::from_value(json!({})).unwrap(), w.now).unwrap_or_else(|err| panic!("{who}: {err}"));
            w.store.wiki_read(&me, &serde_json::from_value(json!({ "slug": "plan" })).unwrap(), w.now).unwrap_or_else(|err| panic!("{who}: {err}"));
            w.store.wiki_recall_search(&me, project, "Friday", 5, w.now).unwrap_or_else(|err| panic!("{who}: {err}"));
            w.store.wiki_asset_admit(&me, None, BLOB).unwrap_or_else(|err| panic!("{who}: {err}"));
            w.send(me.clone(), command("wiki.flag_stale", json!({ "slug": "plan", "reason": "The date moved." }))).unwrap_or_else(|refused| panic!("{who}: {refused:?}"));
            // Pages.
            let mine: PageId = made(&w.ok(me.clone(), page(None, None)));
            assert_eq!(w.store.find::<Page>(mine.as_str()).unwrap().unwrap().project.as_ref(), Some(project), "{who}: its page is its project's");
            w.ok(me.clone(), add_version(mine.as_str()));
            // Items and threads.
            let (item, _) = w.file(me.clone(), match owed(thread, None) {
                Command::ItemFile(file) => file,
                _ => unreachable!(),
            });
            assert_eq!(w.item(&item).project.as_ref(), Some(project), "{who}: its item is its project's");
            w.ok(me.clone(), Command::ThreadCreate(new_thread(None, "A helper")));
        }
        let applied = raise(&mut w, &worker);
        let ask = w.ask(&raised(&applied).id);
        assert_eq!(ask.project.as_ref(), Some(project), "{who}: the worker's ask is its project's");
        assert!(ask.for_hive.is_some(), "{who}: the worker's ask is raised to its Hive");
    }
}
