//! `assistant.a2a.send` across a sealed wall, both ways: a thread sends on
//! behalf of no job or task with a side in a sealed compartment (a
//! straddler's in its own project included), told word for word as one
//! that is not there; a thread with a side in a sealed compartment sends
//! to nobody (the owner, its own compartment, a rival one, open work, or a
//! thread that is not there), each refused alike; and an open thread's
//! message lands in no owner's assistant thread moved behind a wall.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_a2a_send_guard::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MISSING_THREAD: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const MISSING_ITEM: &str = "itm_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const MISSING_JOB: &str = "job_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const SEALED_SENDER: &str = "that thread is in a sealed compartment: nothing of it reaches the owner's assistant";
const ELSEWHERE: &str = "a thread sends on behalf of its own project's tasks, jobs and discussions only";

/// A workspace with the owner's iMessage line, and his assistant thread
/// made by his first message on it.
fn with_owners_assistant() -> (World, ThreadId) {
    with_owners_assistant_in(World::new())
}

fn with_owners_assistant_in(mut w: World) -> (World, ThreadId) {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::Groups,
            addresses: ["phone", "email", "group_id"].iter().map(|k| (*k).to_owned()).collect(),
            voices: false,
            ..PluginOffers::default()
        },
    }))
    .unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "hi", 1)));
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    (w, mine)
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} wall"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

/// The member moves `thread` into the sealed `project` as a record from
/// before such a move was refused (`#8067` P2-1) left it: its compartment
/// opened on disk for the move, then sealed again.
fn moved_behind_on_disk(w: &mut World, path: &std::path::Path, thread: &ThreadId, project: &ProjectId) {
    let compartment = w.store.find::<Project>(project.as_str()).unwrap().unwrap().compartment.expect("a sealed project's compartment");
    let seal = |sealed: bool| {
        let raw = rusqlite::Connection::open(path).unwrap();
        let changed = raw
            .execute("UPDATE r_compartment SET body = json_set(body, '$.sealed', json(?1)) WHERE id = ?2", rusqlite::params![sealed.to_string(), compartment.as_str()])
            .unwrap();
        assert_eq!(changed, 1, "{compartment} rewritten");
    };
    seal(false);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) }));
    seal(true);
}

/// A helper of `parent`, in `project` (none: outside projects).
fn helper_of(w: &mut World, parent: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn job_on(w: &mut World, thread: &ThreadId) -> JobId {
    made(&w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })))
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn queued(w: &World, thread: &ThreadId) -> usize {
    row_of(w, thread).queued.len()
}

fn messages(w: &World) -> usize {
    w.store.all::<A2aMessage>().unwrap().len()
}

fn send(to: Option<A2aParty>, on_behalf: Option<A2aParty>, text: &str) -> Command {
    Command::AssistantA2aSend(A2aSend { id: None, to, on_behalf, kind: A2aKind::Alert, text: text.into(), urgent: false, spend: None })
}

/// A refusal as its caller is given it, every form of it, with the id it
/// named put in as one.
fn told_as(refused: &Rejected, id: &str) -> String {
    format!("{refused} {refused:?} {}", serde_json::to_string(refused).unwrap()).replace(id, "ID")
}

/// A thread of an open project sends on behalf of no job or task with a
/// side in a sealed compartment: one of a thread in the sealed project, of
/// a helper outside projects under a sealed root, of a straddler in its own
/// open project, and of another open project are each told word for word
/// what one that is not there is told. Nothing is made and nothing reaches
/// the owner's assistant. Its own, and its open project's, still send.
#[test]
fn on_behalf_straddler_job_and_item_match_missing() {
    let (mut w, mine) = with_owners_assistant();
    let launch = w.project("Launch");
    let vault = sealed_project(&mut w, "Vault");
    let other = w.project("Other");
    let worker = w.thread(Some(&launch), "print quotes");
    let peer = w.thread(Some(&launch), "bind quotes");
    let secret = w.thread(Some(&vault), "audit");
    let helper = helper_of(&mut w, &secret, None, "the numbers");
    let straddler = helper_of(&mut w, &secret, Some(&launch), "Spring launch, from the vault");
    let others = w.thread(Some(&other), "their quotes");

    let own_job = job_on(&mut w, &worker);
    let peer_job = job_on(&mut w, &peer);
    let sealed_job = job_on(&mut w, &secret);
    let helper_job = job_on(&mut w, &helper);
    let straddler_job = job_on(&mut w, &straddler);
    let other_job = job_on(&mut w, &others);
    let missing_job = JobId::parse(MISSING_JOB).unwrap();

    let launch_outcome = w.outcome(&launch, "Print run");
    let vault_outcome = w.outcome(&vault, "Their numbers");
    let member = w.member();
    let open_item = w.file(member.clone(), item_under(&launch_outcome, "Print the quotes")).0;
    let sealed_item = w.file(member.clone(), item_under(&vault_outcome, "Their secret numbers")).0;
    let helper_item = w.file(member.clone(), ItemFile { outcome: None, thread: Some(helper.clone()), ..item_under(&launch_outcome, "Count the numbers") }).0;
    let straddler_item = w.file(member, ItemFile { outcome: None, project: Some(launch.clone()), thread: Some(straddler.clone()), ..item_under(&launch_outcome, "Spring quotes, from the vault") }).0;
    let missing_item = ItemId::parse(MISSING_ITEM).unwrap();

    // The premises.
    assert!(row_of(&w, &helper).project.is_none(), "the helper is outside projects");
    assert_eq!(row_of(&w, &straddler).project.as_ref(), Some(&launch), "the straddler's own project is the worker's");
    assert_eq!(row_of(&w, &straddler).parent.as_ref().map(|p| &p.thread), Some(&secret), "the straddler is handed down from the sealed thread");
    let owed = w.item(&straddler_item);
    assert!(owed.project.as_ref() == Some(&launch) && owed.thread.as_ref() == Some(&straddler), "the straddler's task is in the worker's project: {owed:?}");
    let owed = w.item(&helper_item);
    assert!(owed.project.is_none() && owed.thread.as_ref() == Some(&helper), "the helper's task is in no project: {owed:?}");
    assert!(w.store.find::<Job>(MISSING_JOB).unwrap().is_none(), "no such job");
    assert!(w.store.find::<Item>(MISSING_ITEM).unwrap().is_none(), "no such task");

    let before = queued(&w, &mine);
    let told = |w: &mut World, party: A2aParty| -> Rejected { w.refused(World::agent(&worker), send(None, Some(party), "Done on our side")) };

    // Jobs: missing, sealed, a sealed-root helper's, a straddler's in Launch
    // itself, another open project's, each the one refusal.
    let jobs = [("missing", &missing_job), ("sealed", &sealed_job), ("helper", &helper_job), ("straddler", &straddler_job), ("other", &other_job)];
    let said: Vec<(&str, String)> = jobs
        .iter()
        .map(|(what, job)| {
            let refused = told(&mut w, A2aParty::Job { job: (*job).clone() });
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what} job: {refused:?}");
            assert!(refused.to_string().contains(ELSEWHERE), "{what} job: {refused}");
            (*what, told_as(&refused, job.as_str()))
        })
        .collect();
    for (what, words) in &said[1..] {
        assert_eq!(words, &said[0].1, "a {what} job is told as a missing one");
    }

    // Tasks: missing, sealed, a sealed-root helper's, a straddler's in Launch
    // itself, each the one refusal: that task not being there.
    let items = [("missing", &missing_item), ("sealed", &sealed_item), ("helper", &helper_item), ("straddler", &straddler_item)];
    let said: Vec<(&str, String)> = items
        .iter()
        .map(|(what, item)| {
            let refused = told(&mut w, A2aParty::Item { item: (*item).clone() });
            assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Item && row.id == item.as_str()), "{what} task: {refused:?}");
            (*what, told_as(&refused, item.as_str()))
        })
        .collect();
    for (what, words) in &said[1..] {
        assert_eq!(words, &said[0].1, "a {what} task is told as a missing one");
    }

    assert_eq!(messages(&w), 0, "no message was made");
    assert_eq!(queued(&w, &mine), before, "nothing reached the owner's assistant");

    // Its own job, an open peer's job in its project, and an open task in
    // its project still send, and reach the owner's assistant.
    for party in [A2aParty::Job { job: own_job }, A2aParty::Job { job: peer_job }, A2aParty::Item { item: open_item }] {
        let _: A2aId = made(&w.ok(World::agent(&worker), send(None, Some(party), "Done on our side")));
    }
    assert_eq!(messages(&w), 3, "each open one was made");
    assert_eq!(queued(&w, &mine), before + 3, "each open one reached the owner's assistant");
}

/// A thread with a side in a sealed compartment sends to nobody: to the
/// owner, to a thread of its own compartment, of a rival sealed one, of
/// open work, or to one that is not there, each refused word for word
/// alike as a sealed sender, so nothing tells one target from another.
/// A straddler is held the same. Nothing is made and nothing lands
/// anywhere. An open thread still reaches the owner's assistant.
#[test]
fn sealed_to_sealed_and_cross_wall_sends_refused_alike() {
    let (mut w, mine) = with_owners_assistant();
    let launch = w.project("Launch");
    let vault_a = sealed_project(&mut w, "VaultA");
    let vault_b = sealed_project(&mut w, "VaultB");
    let a1 = w.thread(Some(&vault_a), "audit A");
    let a2 = w.thread(Some(&vault_a), "ledger A");
    let b1 = w.thread(Some(&vault_b), "audit B");
    let open_worker = w.thread(Some(&launch), "print quotes");
    let straddler = helper_of(&mut w, &a1, Some(&launch), "Spring launch, from vault A");
    assert_eq!(row_of(&w, &straddler).project.as_ref(), Some(&launch), "the premise: the straddler's own project is open");
    assert!(w.store.find::<Thread>(MISSING_THREAD).unwrap().is_none(), "the premise: no such thread");
    let missing_thread = ThreadId::parse(MISSING_THREAD).unwrap();

    let landed = |w: &World| [&a1, &a2, &b1, &open_worker, &mine, &straddler].map(|t| queued(w, t));
    let before = landed(&w);

    let to_thread = |t: &ThreadId| Some(A2aParty::Thread { thread: t.clone() });
    let cases: Vec<(&str, &ThreadId, Option<A2aParty>, String)> = vec![
        ("a1 -> the owner", &a1, None, String::new()),
        ("a1 -> a2, its own compartment", &a1, to_thread(&a2), a2.to_string()),
        ("a1 -> b1, a rival compartment", &a1, to_thread(&b1), b1.to_string()),
        ("a1 -> open work", &a1, to_thread(&open_worker), open_worker.to_string()),
        ("a1 -> a missing thread", &a1, to_thread(&missing_thread), missing_thread.to_string()),
        ("straddler -> the owner", &straddler, None, String::new()),
        ("straddler -> a2", &straddler, to_thread(&a2), a2.to_string()),
    ];
    let mut said: Vec<(&str, String)> = Vec::new();
    for (what, from, to, id) in cases {
        let refused = w.refused(World::agent(from), send(to, None, &format!("leak: {what}")));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
        assert!(refused.to_string().contains(SEALED_SENDER), "{what}: {refused}");
        let words = if id.is_empty() { told_as(&refused, "\u{0}") } else { told_as(&refused, &id) };
        said.push((what, words));
    }
    for (what, words) in &said[1..] {
        assert_eq!(words, &said[0].1, "{what} is refused as a1 -> the owner is");
    }
    assert_eq!(messages(&w), 0, "no message was made");
    assert_eq!(landed(&w), before, "nothing landed anywhere");

    // An open thread still reaches the owner's assistant.
    let _: A2aId = made(&w.ok(World::agent(&open_worker), send(None, None, "We ran out of credits on XYZ")));
    assert_eq!(queued(&w, &mine), before[4] + 1, "it landed with the owner's assistant");
    assert!(row_of(&w, &mine).queued.last().unwrap().text.contains("ran out of credits"));
    for (i, t) in [&a1, &a2, &b1, &open_worker].into_iter().enumerate() {
        assert_eq!(queued(&w, t), before[i], "nothing landed in {t}");
    }
}

/// The owner's assistant thread moved behind a sealed wall hears nothing
/// an open thread sends it: it lands nowhere. Before the move it landed.
#[test]
fn open_sender_does_not_land_in_sealed_owners_assistant() {
    let dir = std::env::temp_dir().join(format!("pill-sealed-a2a-owners-assistant-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let (mut w, mine) = with_owners_assistant_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let launch = w.project("Launch");
    let vault = sealed_project(&mut w, "Vault");
    let worker = w.thread(Some(&launch), "print quotes");

    // The premise: open, it lands.
    let before = queued(&w, &mine);
    let _: A2aId = made(&w.ok(World::agent(&worker), send(None, None, "first, while open")));
    assert_eq!(queued(&w, &mine), before + 1, "the premise: an open assistant thread hears it");

    moved_behind_on_disk(&mut w, &path, &mine, &vault);
    assert_eq!(row_of(&w, &mine).project.as_ref(), Some(&vault), "the premise: moved into the sealed project");
    assert_eq!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.as_ref(), Some(&mine), "the premise: still the owner's assistant thread");

    let held = queued(&w, &mine);
    let _: A2aId = made(&w.ok(World::agent(&worker), send(None, None, "second, across the wall")));
    assert_eq!(messages(&w), 2, "the send succeeds as any other does, telling nothing of the wall");
    assert_eq!(queued(&w, &mine), held, "nothing landed in the sealed assistant thread");
    assert!(row_of(&w, &mine).queued.iter().all(|q| !q.text.contains("across the wall")), "the words are nowhere in it");
}

/// A thread of work sends on behalf of no job of a thread the assistant
/// holds from it (the owner's assistant thread moved into the worker's own
/// open project), nor, outside projects, of another thread's job: each is
/// told word for word what a job that is not there is told. Nothing is
/// made and nothing reaches the owner's assistant.
#[test]
fn on_behalf_held_and_projectless_jobs_match_missing() {
    let (mut w, mine) = with_owners_assistant();
    let launch = w.project("Launch");
    let worker = w.thread(Some(&launch), "print quotes");
    let loose = w.thread(None, "loose ends");
    let other_loose = w.thread(None, "other loose ends");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: mine.clone(), project: Some(launch.clone()) }));
    let held_job = job_on(&mut w, &mine);
    let loose_job = job_on(&mut w, &other_loose);
    let missing_job = JobId::parse(MISSING_JOB).unwrap();

    // The premises.
    let owner = row_of(&w, &mine);
    assert_eq!(owner.project.as_ref(), Some(&launch), "the owner's assistant thread is in the worker's own project");
    assert!(w.store.find::<Project>(launch.as_str()).unwrap().unwrap().compartment.is_none(), "and that project is open");
    assert_eq!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.as_ref(), Some(&mine), "still the owner's assistant thread");
    assert!(row_of(&w, &loose).project.is_none() && row_of(&w, &other_loose).project.is_none(), "both loose threads are outside projects");
    assert!(w.store.find::<Job>(MISSING_JOB).unwrap().is_none(), "no such job");

    let before = queued(&w, &mine);
    let told = |w: &mut World, from: &ThreadId, job: &JobId| -> String {
        let refused = w.refused(World::agent(from), send(None, Some(A2aParty::Job { job: job.clone() }), "Done on our side"));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{job}: {refused:?}");
        assert!(refused.to_string().contains(ELSEWHERE), "{job}: {refused}");
        told_as(&refused, job.as_str())
    };
    let missing = told(&mut w, &worker, &missing_job);
    assert_eq!(told(&mut w, &worker, &held_job), missing, "a held conversation's job is told as a missing one");
    assert_eq!(told(&mut w, &loose, &missing_job), missing, "outside projects, a missing job is told as in one");
    assert_eq!(told(&mut w, &loose, &loose_job), missing, "outside projects, another thread's job is told as a missing one");
    assert_eq!(messages(&w), 0, "no message was made");
    assert_eq!(queued(&w, &mine), before, "nothing reached the owner's assistant");
}
