//! Which folders threads read and write on the workspace's machines
//! (`folder_access`): the member's alone to set, asked of him whatever the
//! turn, with no thread told of a machine it does not reach; and what
//! counts as a folder he gave a thread, never one it named for itself.
//!
//! Run with `cargo test -p pill-record --test folder_access`.

mod common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use FolderAccessMode::{AllFolders, FineGrained};

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn on_workspace(mode: FolderAccessMode) -> Command {
    Command::WorkspaceSetFolderAccess(SetFolderAccess { mode })
}

fn on_node(node: &NodeId, mode: Option<FolderAccessMode>) -> Command {
    Command::NodeSetFolderAccess(NodeSetFolderAccess { node: node.clone(), mode })
}

fn on_project(project: &ProjectId, node: Option<&NodeId>, mode: Option<FolderAccessMode>) -> Command {
    Command::ProjectSetFolderAccess(ProjectSetFolderAccess { project: project.clone(), node: node.cloned(), mode })
}

fn started(project: &ProjectId, title: &str, paths: &[&str]) -> Command {
    let mut create = new_thread(Some(project), title);
    create.paths = paths.iter().map(|p| (*p).to_owned()).collect();
    Command::ThreadCreate(create)
}

fn allow(thread: &ThreadId, path: &str, node: Option<&NodeId>) -> Command {
    Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(thread.clone()), paths: vec![path.into()], node: node.cloned(), why: None })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn yes(ask: &Ask) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn settings(w: &World, project: &ProjectId) -> ProjectSettings {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().settings
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

/// The member sets each at once; one set that way already is skipped; none
/// clears a machine's and a project's; a project's machines are kept by
/// machine, each once, and one revoked since may still be cleared.
#[test]
fn the_member_sets_each_level_at_once() {
    let mut w = World::new();
    let p = w.project("Film");
    let studio = pair(&mut w, "Studio", 1);
    let laptop = pair(&mut w, "Laptop", 2);
    let workspace = |w: &World| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().folder_access;
    let node = |w: &World, id: &NodeId| w.store.find::<Node>(id.as_str()).unwrap().unwrap().folder_access;
    assert_eq!((workspace(&w), node(&w, &studio), settings(&w, &p).folder_access), (AllFolders, None, None), "every folder, unasked");
    assert!(matches!(w.ok(w.member(), on_workspace(AllFolders)).output, Output::Skipped { .. }));
    let done = w.ok(w.member(), on_workspace(FineGrained));
    assert!(done.events.iter().any(|e| e.kind == EventKind::WorkspaceFolderAccessSet && e.detail["mode"] == "fine_grained"));
    w.ok(w.member(), on_node(&studio, Some(AllFolders)));
    w.ok(w.member(), on_project(&p, None, Some(FineGrained)));
    for (machine, mode) in [(&laptop, FineGrained), (&studio, FineGrained), (&studio, AllFolders)] {
        w.ok(w.member(), on_project(&p, Some(machine), Some(mode)));
    }
    assert_eq!((workspace(&w), node(&w, &studio), settings(&w, &p).folder_access), (FineGrained, Some(AllFolders), Some(FineGrained)));
    let held = settings(&w, &p).folder_access_machines;
    let mut by_machine = vec![studio.clone(), laptop.clone()];
    by_machine.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    assert_eq!(held.iter().map(|own| own.node.clone()).collect::<Vec<_>>(), by_machine, "by machine, each once");
    assert_eq!(settings(&w, &p).folder_access_on(&studio), Some(AllFolders), "the last word");
    // Cleared.
    w.ok(w.member(), on_node(&studio, None));
    w.ok(w.member(), on_project(&p, None, None));
    assert_eq!((node(&w, &studio), settings(&w, &p).folder_access), (None, None));
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: laptop.clone() }));
    w.ok(w.member(), on_project(&p, Some(&laptop), None));
    assert_eq!(settings(&w, &p).folder_access_on(&laptop), None, "one revoked since is let go");
    w.refused(w.member(), on_project(&p, Some(&laptop), Some(AllFolders)));
    w.refused(w.member(), on_node(&laptop, Some(AllFolders)));
}

/// Only a machine of the workspace's: never a cloud sandbox's link.
#[test]
fn a_sandbox_has_no_folder_access_of_its_own() {
    let mut w = World::new();
    let p = w.project("Film");
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let boxed = pair(&mut w, "bt-9a9a", 3);
    let _ = w.hub(Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(boat), capacity: None, threads_dir: None, home: None }));
    w.refused(w.member(), on_node(&boxed, Some(FineGrained)));
    w.refused(w.member(), on_project(&p, Some(&boxed), Some(FineGrained)));
}

/// A thread's call is asked of the member at every level, whichever way it
/// goes, in plain words with no raw id; nothing holds until his yes.
#[test]
fn a_threads_change_is_always_asked_in_plain_words() {
    let mut w = World::new();
    let p = w.project("Film");
    let studio = pair(&mut w, "Studio", 1);
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &[])));
    let agent = World::agent(&thread);
    let mut had = (AllFolders, None, None, Vec::new());
    for (command, title, before, after) in [
        (on_workspace(FineGrained), "Change folder access on every machine to Fine-grained", "All folders", "Fine-grained"),
        (on_node(&studio, Some(AllFolders)), "Change folder access on Studio to All folders", "Inherited", "All folders"),
        (on_project(&p, None, Some(AllFolders)), "Change Film's folder access to All folders", "Inherited", "All folders"),
        (on_project(&p, Some(&studio), Some(AllFolders)), "Change Film's folder access on Studio to All folders", "Inherited", "All folders"),
    ] {
        assert!(hard_floor_always_asked(&command) && members_own_change(&command) && member_answers_alone(&command), "{}", command.name());
        let ask = raised(&w.ok(agent.clone(), command));
        assert_eq!(ask.title, title);
        assert!(ask.for_hive.is_none(), "the member's alone");
        let PartSpec::Change { before: was, after: will, .. } = &ask.parts[0].spec else { panic!("{:?}", ask.parts[0].spec) };
        assert_eq!((was.as_str(), will.as_str()), (before, after), "{title}");
        for words in [&ask.title, was, will] {
            assert!(!words.contains("nod_") && !words.contains("prj_") && !words.to_lowercase().contains("node"), "{words}");
        }
        let set = |w: &World| {
            let project = settings(w, &p);
            (w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().folder_access, w.store.find::<Node>(studio.as_str()).unwrap().unwrap().folder_access, project.folder_access, project.folder_access_machines)
        };
        let held = set(&w);
        assert_eq!(held, had, "{title}: nothing before his yes");
        w.refused(agent.clone(), yes(&ask));
        assert_eq!(set(&w), held, "{title}: nor by the thread's own");
        w.ok(w.member(), yes(&ask));
        had = set(&w);
        assert_ne!(had, held, "{title}: his yes sets it");
    }
    assert_eq!((settings(&w, &p).folder_access, settings(&w, &p).folder_access_on(&studio)), (Some(AllFolders), Some(AllFolders)), "his yes sets them");
}

/// A machine a sealed thread does not reach, one revoked and one never
/// there are refused alike, before anything is asked: nothing tells one
/// from another, nor names it.
#[test]
fn a_machine_a_thread_does_not_reach_reads_as_one_not_there() {
    let mut w = World::new();
    let vault = w.project("Vault");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    let studio = pair(&mut w, "Studio", 1);
    let gone = pair(&mut w, "Old laptop", 2);
    // Told apart on it before it went: still no word of it to a thread.
    w.ok(w.member(), on_project(&vault, Some(&studio), Some(FineGrained)));
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: gone.clone() }));
    let stranger: NodeId = IdGen::new().id(77);
    let sealed = World::agent(&w.thread(Some(&vault), "Plan the vault"));
    let project: Vec<String> = [&studio, &gone, &stranger].map(|node| w.refused(sealed.clone(), on_project(&vault, Some(node), Some(AllFolders))).to_string()).into();
    assert!(project[0].contains("not one of the workspace's"), "{project:?}");
    let node: Vec<String> = [&studio, &gone, &stranger].map(|node| w.refused(sealed.clone(), on_node(node, Some(AllFolders))).to_string().replace(node.as_str(), "it")).into();
    for said in [&project, &node] {
        assert!(said.iter().all(|one| one == &said[0]), "one refusal whatever the reason: {said:?}");
        assert!(!said[0].contains("Studio") && !said[0].contains("Old laptop"), "{said:?}");
    }
    assert_eq!(asks(&w), 0, "nothing asked of the member");
}

/// What the member gave a thread is told apart from what it named for
/// itself: his own naming as he starts it, and `thread.allow_paths`; a
/// thread it starts has what it had so, and never a folder of its own
/// choosing, nor an item's it filed and claimed.
#[test]
fn only_what_the_member_gave_a_thread_counts_as_granted() {
    let mut w = World::new();
    let p = w.project("Film");
    let mine: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    assert_eq!(row(&w, &mine).granted_paths, ["/srv/footage"]);
    let helper: ThreadId = made(&w.ok(World::agent(&mine), started(&p, "Helper", &["/srv/footage/day-1", "/srv/private"])));
    assert_eq!(row(&w, &helper).paths, ["/srv/footage/day-1", "/srv/private"], "it may name any folder, as before");
    assert_eq!(row(&w, &helper).granted_paths, ["/srv/footage/day-1"], "but it grants none");
    let left_out: ThreadId = made(&w.ok(World::agent(&helper), started(&p, "Its helper", &[])));
    assert_eq!(row(&w, &left_out).granted_paths, ["/srv/footage/day-1"]);

    // An item it files and claims for itself.
    let mut item = item_under(&"out_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(), "Look there");
    item.outcome = None;
    item.project = Some(p.clone());
    item.paths = vec!["/srv/secrets".into()];
    let item: ItemId = w.file(World::agent(&mine), item).0;
    w.ok(World::agent(&mine), serde_json::from_value(serde_json::json!({ "name": "item.claim", "args": { "item": item } })).unwrap());
    let now = row(&w, &mine);
    assert!(now.paths.contains(&"/srv/secrets".to_owned()), "the premise: a claim gives it the item's paths: {:?}", now.paths);
    assert_eq!(now.granted_paths, ["/srv/footage"], "which grants nothing");

    w.ok(w.member(), allow(&mine, "/srv/luts", None));
    assert_eq!(row(&w, &mine).granted_paths, ["/srv/footage", "/srv/luts"]);
}

/// Held to the folders it was allowed, a thread that named a folder for
/// itself is not told it "may read those already": the member is asked, for
/// what a yes truly lets it do. On every folder it is as it was.
#[test]
fn a_fine_grained_thread_asks_for_a_folder_it_named_for_itself() {
    let mut w = World::new();
    let p = w.project("Film");
    let studio = pair(&mut w, "Studio", 1);
    let mine: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &[])));
    let helper: ThreadId = made(&w.ok(World::agent(&mine), started(&p, "Helper", &["/srv/private"])));
    let agent = World::agent(&helper);
    for node in [None, Some(&studio)] {
        assert!(matches!(w.ok(agent.clone(), allow(&helper, "/srv/private", node)).output, Output::Skipped { .. }), "every folder: held already");
    }
    w.ok(w.member(), on_node(&studio, Some(FineGrained)));
    let ask = raised(&w.ok(agent.clone(), allow(&helper, "/srv/private", Some(&studio))));
    assert!(ask.title.contains("read and write more files"), "{}", ask.title);
    w.ok(w.member(), yes(&ask));
    assert_eq!(row(&w, &helper).node_paths, [NodePath { node: studio.clone(), path: "/srv/private".into() }]);
    assert!(matches!(w.ok(agent.clone(), allow(&helper, "/srv/private", Some(&studio))).output, Output::Skipped { .. }), "his now");
    // On every machine: asked too, and its paths name it once.
    let ask = raised(&w.ok(agent, allow(&helper, "/srv/private", None)));
    w.ok(w.member(), yes(&ask));
    assert_eq!((row(&w, &helper).paths, row(&w, &helper).granted_paths), (vec!["/srv/private".to_owned()], vec!["/srv/private".to_owned()]));
}

/// A project's folder asked for says it is read and written where threads
/// are held to such folders, and read where they reach every one.
#[test]
fn a_projects_folder_asked_for_says_what_a_yes_lets_threads_do() {
    let mut w = World::new();
    let p = w.project("Film");
    let studio = pair(&mut w, "Studio", 1);
    let laptop = pair(&mut w, "Laptop", 2);
    w.ok(w.member(), on_node(&studio, Some(FineGrained)));
    let agent = World::agent(&w.thread(Some(&p), "Cut"));
    let sent = |folder: SentFolder| Command::ProjectSetSent(ProjectSetSent { project: p.clone(), sent: Sent { folders: vec![folder], ..Sent::default() } });
    for (folder, title) in [
        (SentFolder::on_node("/srv/cuts", studio.clone()), "Let Film's threads read and write /srv/cuts on Studio"),
        (SentFolder::on_node("/srv/cuts", laptop.clone()), "Let Film's threads read /srv/cuts on Laptop"),
        (SentFolder::unbound("/srv/cuts"), "Let Film's threads read and write /srv/cuts on every machine"),
    ] {
        assert_eq!(raised(&w.ok(agent.clone(), sent(folder))).title, title);
    }
}

/// No agent moves a thread to where it would reach folders it is held from:
/// the member does. Where the move opens none, it goes as before.
#[test]
fn no_agent_moves_a_thread_to_where_it_reaches_more_folders() {
    let mut w = World::new();
    let p = w.project("Film");
    let studio = pair(&mut w, "Studio", 1);
    let home = w.thread(None, "Find the cut");
    let into = |thread: &ThreadId| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(p.clone()) });
    w.ok(w.member(), on_workspace(FineGrained));
    w.ok(w.member(), on_project(&p, Some(&studio), Some(AllFolders)));
    let why = w.refused(World::agent(&home), into(&home)).to_string();
    assert!(why.contains("more folders"), "{why}");
    assert!(row(&w, &home).project.is_none());
    w.ok(w.member(), into(&home));
    assert_eq!(row(&w, &home).project, Some(p.clone()), "the member's to do");
    let other = w.thread(None, "Another");
    w.ok(w.member(), on_project(&p, Some(&studio), None));
    w.ok(World::agent(&other), into(&other));
    assert_eq!(row(&w, &other).project, Some(p), "held the same there");
}

fn sends(project: &ProjectId, folders: Vec<SentFolder>) -> Command {
    Command::ProjectSetSent(ProjectSetSent { project: project.clone(), sent: Sent { folders, ..Sent::default() } })
}

/// Held to folders on both sides, it still may not go where the project
/// sends one it was not allowed: only where each is one it has already.
#[test]
fn no_agent_moves_a_thread_to_a_project_that_sends_folders_it_lacks() {
    let mut w = World::new();
    let studio = pair(&mut w, "Studio", 1);
    let (film, books) = (w.project("Film"), w.project("Books"));
    w.ok(w.member(), on_workspace(FineGrained));
    w.ok(w.member(), sends(&film, vec![SentFolder::unbound("/srv/film")]));
    w.ok(w.member(), sends(&books, vec![SentFolder::on_node("~/Finance", studio.clone())]));
    let into = |thread: &ThreadId, project: &ProjectId| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) });
    let home = w.thread(None, "At home");
    for (what, project) in [("from Home", &books), ("from Home, on any machine", &film)] {
        let why = w.refused(World::agent(&home), into(&home, project)).to_string();
        assert!(why.contains("more folders"), "{what}: {why}");
    }
    assert!(row(&w, &home).project.is_none());
    // One project to the other: a Home thread moves a talk there (a worker
    // never leaves its own project).
    let talk = w.discussion(&film, "Cut the trailer");
    let why = w.refused(World::agent(&home), into(&talk, &books)).to_string();
    assert!(why.contains("more folders"), "{why}");
    // Allowed that folder there already, it is given nothing.
    w.ok(w.member(), allow(&talk, "~/Finance", Some(&studio)));
    w.ok(World::agent(&home), into(&talk, &books));
    assert_eq!(row(&w, &talk).project, Some(books.clone()));
    // Every folder allowed on the machine: nothing is widened.
    w.ok(w.member(), on_workspace(AllFolders));
    w.ok(World::agent(&home), into(&home, &books));
}

/// Asked for a folder on a machine, one sealed off from the thread, one
/// revoked and one that never was are refused in the same words, with
/// nothing asked; one sealed off once he was asked, on his yes.
#[test]
fn a_folder_asked_for_on_a_machine_out_of_reach_reads_as_on_one_not_there() {
    let mut w = World::new();
    let p = w.project("Film");
    let other = w.project("Books");
    let studio = pair(&mut w, "Studio", 1);
    let gone = pair(&mut w, "Gone", 2);
    let open = pair(&mut w, "Open", 3);
    let only = |w: &mut World, node: &NodeId| {
        let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(node)).unwrap().id;
        w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![other.clone()] }, threads: ThreadReach::None, ..Reach::nowhere() }), force: true, inherit: false }));
    };
    only(&mut w, &studio);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: gone.clone() }));
    let never: NodeId = IdGen::new().id(9);
    let worker = w.thread(Some(&p), "Cut the trailer");
    let before = asks(&w);
    for node in [&studio, &gone, &never] {
        let why = w.refused(World::agent(&worker), allow(&worker, "/srv/film", Some(node)));
        assert_eq!(why, Rejected::NotFound { row: RowRef::new(RowKind::Node, node.as_str()) });
    }
    assert_eq!(asks(&w), before, "nothing is asked");
    let ask = raised(&w.ok(World::agent(&worker), allow(&worker, "/srv/film", Some(&open))));
    only(&mut w, &open);
    let _ = w.send(w.member(), yes(&ask));
    assert!(row(&w, &worker).node_paths.is_empty(), "nothing is given on a machine it no longer reaches");
}

/// A project's worker, started by its Hive to work in `folder` on `node`.
fn on_machine(w: &mut World, project: &ProjectId, title: &str, folder: Option<&str>, node: &NodeId) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.folder = folder.map(str::to_owned);
    create.place = Some(w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(node)).unwrap().id);
    create.role = Some(w.project_role(project, ProjectRole::Workhorse));
    let hive = w.hive(project);
    made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
}

/// The job of `ask` as the hub starts it on the member's own yes.
fn on_his_yes(w: &mut World, ask: &Ask) -> Job {
    w.ok(w.member(), yes(ask));
    let ask = w.ask(&ask.id);
    let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
    let Output::Created { row } = w.store.apply(&Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), w.member(), (**command).clone()), w.now).unwrap().output else { panic!("no job") };
    w.store.find::<Job>(&row.id).unwrap().unwrap()
}

/// Off a machine where the job's thread is held to folders, a sandbox job
/// takes only one of those unasked: a Hive's for its worker too. With every
/// folder allowed, any a task may name, as before.
#[test]
fn a_sandbox_job_takes_only_allowed_folders_off_a_fine_grained_machine() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let studio = pair(&mut w, "Studio", 1);
    let p = w.project("Film");
    let hive = w.hive(&p);
    w.ok(w.member(), sends(&p, vec![SentFolder::unbound("/srv/film")]));
    let worker = on_machine(&mut w, &p, "Cut the trailer", Some("/srv/cuts"), &studio);
    w.ok(w.member(), allow(&worker, "/srv/luts", Some(&studio)));
    let job = |folder: Option<&str>| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "ls".into(), place: None, sandbox: Some(JobSandbox { folder: folder.map(str::to_owned), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let asked = |w: &mut World, by: &ThreadId, folder: Option<&str>| matches!(w.ok(World::agent(by), job(folder)).output, Output::Raised { .. });
    for by in [&hive, &worker] {
        assert!(!asked(&mut w, by, Some("/srv/private")), "every folder allowed: as before");
    }
    w.ok(w.member(), on_node(&studio, Some(FineGrained)));
    for by in [&hive, &worker] {
        for folder in ["/srv/private", "/srv/filmed", "/srv/cutsX"] {
            assert!(asked(&mut w, by, Some(folder)), "{folder}");
        }
        let own = format!("~/.pill/node/threads/{worker}/out");
        for folder in [Some("/srv/film/day-1"), Some("/srv/luts"), Some("/srv/cuts"), Some(own.as_str()), None] {
            assert!(!asked(&mut w, by, folder), "{folder:?}");
        }
    }
    // Each says whose word lets its folder out, for the hub to weigh again
    // as it is packed: the thread that asked, or a member himself.
    let started = |w: &mut World, by: Actor, folder: Option<&str>| {
        let Output::Created { row } = w.ok(by, job(folder)).output else { panic!("asked") };
        w.store.find::<Job>(&row.id).unwrap().unwrap().folder_out
    };
    for (by, asker) in [(World::agent(&worker), Some(&worker)), (World::agent(&hive), Some(&hive)), (w.member(), None)] {
        for (folder, sent) in [(Some("/srv/film/day-2"), "/srv/film/day-2"), (None, "/srv/cuts")] {
            assert_eq!(started(&mut w, by.clone(), folder), Some(FolderOut { folder: sent.into(), asker: asker.cloned() }));
        }
    }
    // His word on the turn names no folder either.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Render it".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: true, move_up_only_if_queued: false }));
    assert!(row(&w, &worker).directed_by.is_some(), "the premise: his word");
    assert!(asked(&mut w, &worker, Some("/srv/private")));
    // One it applies on that word is kept as his, its folder as the thread's.
    let keeps = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "ls".into(), place: None, sandbox: Some(JobSandbox { folder: Some("/srv/luts".into()), keep: true, ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let Output::Created { row: kept } = w.ok(World::agent(&worker), keeps).output else { panic!("asked") };
    let kept = w.store.find::<Job>(&kept.id).unwrap().unwrap();
    assert_eq!((kept.by, kept.folder_out), (Some(w.member()), Some(FolderOut { folder: "/srv/luts".into(), asker: Some(worker.clone()) })));
    // Moved to a cloud sandbox, its folders are packed on the machine it
    // ran on until it runs there: held as before, by its Hive too, whether
    // the job names the folder or sends the one it works in.
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-lab".into(),
            name: Some("Lab".into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    w.hub(Command::HubTurnEnded(OnThread { thread: worker.clone() })).unwrap();
    w.ok(World::agent(&hive), Command::ThreadSetTarget(ThreadSetTarget { thread: worker.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    assert!(row(&w, &worker).place.is_some() || row(&w, &worker).node.is_some(), "the premise: still on its machine");
    for by in [&hive, &worker] {
        assert!(asked(&mut w, by, Some("/srv/private")));
        assert!(asked(&mut w, by, None), "the folder it worked in there, no longer its to use there");
        assert!(!asked(&mut w, by, Some("/srv/film/day-1")), "one its project sends");
    }
    // Nor are files brought back to the folder it worked in there unasked:
    // his own yes alone lets them, as the hub weighs it as they land.
    let back = Command::JobStart(serde_json::from_value(serde_json::json!({ "thread": worker, "command": "ls", "sandbox": { "upload": false, "pull": { "paths": ["dist"], "to": "/srv/cuts/out" } } })).unwrap());
    for by in [&hive, &worker] {
        let ask = raised(&w.ok(World::agent(by), back.clone()));
        assert_eq!(ask.for_hive, None, "{by}: never its Hive's to let in");
        let job = on_his_yes(&mut w, &ask);
        assert_eq!(job.folder_in.as_deref(), Some("/srv/cuts/out"), "{by}");
    }
    // A thread in a cloud sandbox sends from there, off no machine.
    let cloud = w.thread(Some(&p), "In the cloud");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: cloud.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    let sent = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: cloud.clone(), command: "ls".into(), place: None, sandbox: Some(JobSandbox { folder: Some("/workspace/film".into()), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false });
    assert!(!matches!(w.ok(World::agent(&cloud), sent).output, Output::Raised { .. }));
}

/// A job that brings files back says the folder they land in only where a
/// member himself let them land there, starting it or saying yes to it: the
/// hub takes no other word for one outside the folders allowed as they land.
#[test]
fn a_job_says_where_a_member_himself_let_its_files_land() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let studio = pair(&mut w, "Studio", 1);
    let p = w.project("Film");
    let hive = w.hive(&p);
    let worker = on_machine(&mut w, &p, "Cut the trailer", Some("/srv/cuts"), &studio);
    w.ok(w.member(), allow(&worker, "/srv/luts", Some(&studio)));
    let job = |sandbox: serde_json::Value| {
        let job: JobStart = serde_json::from_value(serde_json::json!({ "thread": worker, "command": "ls", "sandbox": sandbox })).unwrap();
        Command::JobStart(job)
    };
    let pull = |to: Option<&str>| job(serde_json::json!({ "upload": false, "pull": { "paths": ["dist"], "to": to } }));
    let kept = |w: &World, applied: &Applied| {
        let Output::Created { row } = &applied.output else { panic!("asked: {applied:?}") };
        w.store.find::<Job>(&row.id).unwrap().unwrap().folder_in
    };
    for mode in [AllFolders, FineGrained] {
        w.ok(w.member(), on_node(&studio, Some(mode)));
        for (command, lands) in [
            (pull(Some("/srv/private/out")), Some("/srv/private/out")),
            (pull(None), Some("/srv/cuts")),
            (job(serde_json::json!({ "folder": "/srv/luts", "pull": { "paths": ["dist"] } })), Some("/srv/luts")),
            (job(serde_json::json!({ "folder": "/srv/luts" })), None),
        ] {
            let done = w.ok(w.member(), command);
            assert_eq!(kept(&w, &done).as_deref(), lands, "{mode:?}: started by him");
        }
        // A thread's word, or its Hive's, is never his.
        for by in [&worker, &hive] {
            let done = w.ok(World::agent(by), pull(Some("/srv/cuts/out")));
            assert_eq!(kept(&w, &done), None, "{mode:?}");
        }
    }
    // Asked for, and his own yes.
    let ask = raised(&w.ok(World::agent(&worker), pull(Some("/srv/private/out"))));
    assert_eq!(on_his_yes(&mut w, &ask).folder_in.as_deref(), Some("/srv/private/out"));
}

/// The member's direct word on a turn names no folder for files to land in:
/// a job that brings them back outside where its thread may write is asked
/// still, in a folder it was allowed only to read and in any other, with
/// every folder allowed or held to folders. His own yes then lets them land
/// there, and the job says so.
#[test]
fn his_word_on_a_turn_lands_no_files_outside_where_its_thread_may_write() {
    for mode in [AllFolders, FineGrained] {
        let mut w = World::new();
        w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
        let studio = pair(&mut w, "Studio", 1);
        let p = w.project("Film");
        let worker = on_machine(&mut w, &p, "Cut the trailer", Some("/srv/cuts"), &studio);
        w.ok(w.member(), allow(&worker, "/srv/luts", Some(&studio)));
        w.ok(w.member(), on_node(&studio, Some(mode)));
        // His turn.
        w.ok(w.member(), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Render it".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: true, move_up_only_if_queued: false }));
        assert!(row(&w, &worker).directed_by.is_some(), "the premise: his word");
        let pull = |to: &str| Command::JobStart(serde_json::from_value(serde_json::json!({ "thread": worker, "command": "ls", "sandbox": { "upload": false, "pull": { "paths": ["dist"], "to": to } } })).unwrap());
        for to in ["/srv/luts/out", "/srv/private/out"] {
            let jobs = w.store.all::<Job>().unwrap().len();
            let ask = raised(&w.ok(World::agent(&worker), pull(to)));
            assert_eq!(w.store.all::<Job>().unwrap().len(), jobs, "{mode:?} {to}: nothing started");
            assert_eq!(on_his_yes(&mut w, &ask).folder_in.as_deref(), Some(to), "{mode:?}");
        }
        let Output::Created { row } = w.ok(World::agent(&worker), pull("/srv/cuts/out")).output else { panic!("{mode:?}: asked") };
        assert_eq!(w.store.find::<Job>(&row.id).unwrap().unwrap().folder_in, None, "{mode:?}: where it may write, on its own word");
    }
}

/// Where a machine said it keeps its threads' own folders, a wide folder
/// the member allowed that holds them all lets out only the job's thread's
/// own: another thread's there is refused, by its Hive too, with every
/// folder allowed or held to folders alike, and nothing is asked: its
/// machine would never pack it, whatever the member said.
#[test]
fn a_wide_folder_allowed_lets_no_other_threads_folder_off_its_machine() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let studio = pair(&mut w, "Studio", 1);
    let threads = "/srv/pill-node/data/threads";
    let _ = w.hub(Command::HubNodeReported(NodeReported { node: studio.clone(), os: "Linux".into(), sandbox: None, capacity: None, threads_dir: Some(threads.into()), home: None }));
    assert_eq!(w.store.find::<Node>(studio.as_str()).unwrap().unwrap().threads_dir.as_deref(), Some(threads), "the premise");
    let p = w.project("Film");
    let hive = w.hive(&p);
    let worker = on_machine(&mut w, &p, "Cut the trailer", Some("/srv/cuts"), &studio);
    let other = on_machine(&mut w, &p, "Grade it", Some("/srv/grade"), &studio);
    w.ok(w.member(), allow(&worker, "/srv/pill-node", Some(&studio)));
    let job = |folder: &str| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "ls".into(), place: None, sandbox: Some(JobSandbox { folder: Some(folder.into()), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false });
    for mode in [AllFolders, FineGrained] {
        w.ok(w.member(), on_node(&studio, Some(mode)));
        for by in [&hive, &worker] {
            for folder in [threads.to_owned(), format!("{threads}/{other}"), format!("{threads}/{other}/repo")] {
                let before = asks(&w);
                match w.refused(World::agent(by), job(&folder)) {
                    Rejected::Invalid { reason } => assert!(reason.contains("nothing is sent from there") && !reason.contains(threads), "{mode:?} {folder}: {reason}"),
                    refused => panic!("{mode:?} {folder}: {refused:?}"),
                }
                assert_eq!(asks(&w), before, "{mode:?} {folder}: nothing asked");
            }
            for folder in [format!("{threads}/{worker}/out"), "/srv/pill-node/data/logs".to_owned()] {
                assert!(!matches!(w.ok(World::agent(by), job(&folder)).output, Output::Raised { .. }), "{mode:?} {folder}");
            }
        }
    }
}

/// Held to folders, a thread registers a machine's file only in one it was
/// given: not in a folder a thread named past its own for a helper.
#[test]
fn a_fine_grained_thread_registers_no_file_in_a_folder_it_was_not_given() {
    let mut w = World::new();
    let studio = pair(&mut w, "Studio", 1);
    let p = w.project("Film");
    w.ok(w.member(), on_workspace(FineGrained));
    let lead = on_machine(&mut w, &p, "Cut the trailer", Some("/srv/cuts"), &studio);
    let helper = |w: &mut World, folder: &str| -> ThreadId {
        let mut create = new_thread(Some(&p), "Look there");
        create.folder = Some(folder.into());
        create.place = row(w, &lead).place;
        made(&w.ok(World::agent(&lead), Command::ThreadCreate(create)))
    };
    let (inside, past) = (helper(&mut w, "/srv/cuts/day-1"), helper(&mut w, "/srv/private"));
    let register = |w: &mut World, by: &ThreadId, path: &str| {
        w.send(World::agent(by), Command::DeliverableRegister(DeliverableRegister { project: Some(p.clone()), name: Some("Plan".into()), media_type: Some("text/markdown".into()), source: Some(DeliverableSource::Node { node: studio.clone(), place: None, path: path.into() }), ..Default::default() }))
    };
    register(&mut w, &lead, "/srv/cuts/plan.md").unwrap();
    register(&mut w, &inside, "/srv/cuts/day-1/plan.md").unwrap();
    let refused = register(&mut w, &past, "/srv/private/plan.md").unwrap_err();
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{refused:?}");
    // The member lets it: its to register.
    w.ok(w.member(), allow(&past, "/srv/private", Some(&studio)));
    register(&mut w, &past, "/srv/private/plan.md").unwrap();
}
