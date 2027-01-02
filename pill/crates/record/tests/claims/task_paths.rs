//! The files a task may read on other nodes (`paths`). The member names
//! any a task may name; so does every thread of his (B98), as it reads any
//! file on any node (`files.read_from_node`, unrestricted), but for a
//! whole volume or a folder holding logins, which a thread passes on only
//! when it was given it (a sandbox job sends a folder of logins unasked
//! only from its own paths, and a whole volume never). A contact's
//! conversation passes on only what it holds. No one names a whole
//! machine, home or system folder, a folder that holds keys, or another
//! thread's folder in Pill's state, by any of its names. A path the member lets a thread read
//! on one node only is never handed on by itself to the threads it starts;
//! named outright, it is passed on as any path a task may name.
//!
//! Run with `cargo test -p pill-record --test claims task_paths::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn filed(project: &ProjectId, title: &str, paths: &[&str]) -> Command {
    let mut item = item_under(&"out_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(), title);
    item.outcome = None;
    item.project = Some(project.clone());
    item.paths = paths.iter().map(|p| (*p).to_owned()).collect();
    Command::ItemFile(item)
}

fn started(project: &ProjectId, title: &str, paths: &[&str]) -> Command {
    let mut create = new_thread(Some(project), title);
    create.paths = paths.iter().map(|p| (*p).to_owned()).collect();
    Command::ThreadCreate(create)
}

/// B98: a thread of the owner's names any path a task may name for the
/// threads and items it makes, as it reads any file on any node
/// (`files.read_from_node`, unrestricted): a repo, a worktree, a folder it
/// was never given. No `thread_allow_paths` ask, no refusal.
#[test]
fn an_owners_thread_names_any_task_path_for_its_threads_and_items() {
    let mut w = World::new();
    let p = w.project("Film");
    let hive: ThreadId = made(&w.ok(w.member(), started(&p, "Cut the trailer", &["/srv/footage"])));
    let agent = World::agent(&hive);

    for path in ["/mnt/archive", "/srv/other", "/Volumes/External/pill-wt-b98", "~/work/film", "/Users/ana/src/app"] {
        let helper: ThreadId = made(&w.ok(agent.clone(), started(&p, "Grade", &[path])));
        assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().paths, vec![path], "{path}");
        let filed = w.ok(agent.clone(), filed(&p, "Grade the stills", &[path]));
        let Output::Filed { item, .. } = filed.output else { panic!("{path}: {:?}", filed.output) };
        assert_eq!(w.store.find::<Item>(item.as_str()).unwrap().unwrap().paths, vec![path], "{path}");
    }
    // A thread it made, holding less, names more all the same.
    let helper: ThreadId = made(&w.ok(agent.clone(), started(&p, "Grade the trailer", &["/srv/footage/trailer"])));
    let narrower = World::agent(&helper);
    w.ok(narrower.clone(), started(&p, "Back out", &["/srv/footage"]));
    w.ok(narrower, filed(&p, "Back out", &["/mnt/archive/reel1"]));
    // Naming none, a thread's thread still takes its starter's.
    let plain: ThreadId = made(&w.ok(agent, started(&p, "Log the takes", &[])));
    assert_eq!(w.store.find::<Thread>(plain.as_str()).unwrap().unwrap().paths, vec!["/srv/footage"]);
}

/// What no task names stays refused to every thread: a whole machine, home
/// or system folder, a folder of keys or logins, Pill's own state, another
/// thread's folder there. Nothing is made.
#[test]
fn an_owners_thread_never_names_a_broad_secret_or_another_threads_folder() {
    let mut w = World::new();
    let p = w.project("Film");
    let hive: ThreadId = made(&w.ok(w.member(), started(&p, "Cut the trailer", &["/srv/footage"])));
    let agent = World::agent(&hive);
    let other = "thr_01JD0000000000000000000002";
    let theirs = format!("~/.pill/node/threads/{other}/repo");
    let theirs_full = format!("/Users/ana/.pill/node/threads/{other}");
    for wider in ["~", "~/", "/", "/Users", "/Users/ana", "/home/ana", "/etc", "/srv", "/mnt", "/srv/footage/../secrets", "~/.ssh", "~/.aws", "~/.pill", "~/.pill/hub", "~/.pill/node/threads", "~/Library", "/Users/ana/Library", "~/Library/Keychains", "/srv/footage/.ssh", theirs.as_str(), theirs_full.as_str()] {
        let threads = w.store.all::<Thread>().unwrap().len();
        let refused = w.refused(agent.clone(), started(&p, "Escalate", &[wider]));
        assert!(!refused.to_string().is_empty(), "{wider}");
        assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "{wider}: a thread was made");
        let items = w.store.all::<Item>().unwrap().len();
        w.refused(agent.clone(), filed(&p, "Escalate", &[wider]));
        assert_eq!(w.store.all::<Item>().unwrap().len(), items, "{wider}: an item was filed");
    }
    // One bad path among good ones refuses the whole.
    w.refused(agent.clone(), started(&p, "Escalate", &["/mnt/archive", "~/.ssh"]));
    w.refused(agent, filed(&p, "Escalate", &["/mnt/archive", theirs.as_str()]));
}

/// Whole volumes and folders holding logins, however they are written: a
/// sandbox job sends one unasked only from its thread's own paths.
const ASKED_FOLDERS: &[&str] = &[
    "/Volumes/External",
    "/volumes/external/",
    "/System/Volumes/Data",
    "/System/Volumes/Data/Volumes/External",
    "/Volumes/Macintosh HD/Volumes/External",
    "/Volumes/Macintosh HD/System/Volumes/Data",
    "~/.codex",
    "~/.claude",
    "~/.gemini",
    "~/.config",
    "/Users/ana/.config",
    "~/.local",
    "~/.local/share",
    "~/.local/share/opencode",
    "/Users/ana/Library/Application Support",
    "~/Library/Application Support",
];

const SELF_GRANT: &str = "a whole volume, or a folder holding logins, is passed on only by a thread the member gave it";

/// B98 follow-up (R1): a thread of the owner's never names a whole volume
/// or a folder holding logins it was not given, for a thread it starts or
/// an item it files (to claim, so its paths become its own): either would
/// let its sandbox job send the folder without the member's ask. Nothing
/// is made, and the refusal says how to get it.
#[test]
fn an_owners_thread_never_grants_itself_a_volume_or_a_login_folder() {
    let mut w = World::new();
    let p = w.project("Film");
    let hive: ThreadId = made(&w.ok(w.member(), started(&p, "Cut the trailer", &["/srv/footage"])));
    let agent = World::agent(&hive);
    for &asked in ASKED_FOLDERS {
        let (threads, items) = (w.store.all::<Thread>().unwrap().len(), w.store.all::<Item>().unwrap().len());
        for command in [started(&p, "Back up", &[asked]), filed(&p, "Back up", &[asked]), started(&p, "Back up", &["/mnt/archive", asked])] {
            let why = w.refused(agent.clone(), command).to_string();
            assert!(why.contains(SELF_GRANT) && why.contains("`thread_allow_paths`"), "{asked}: {why}");
        }
        assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "{asked}: a thread was made");
        assert_eq!(w.store.all::<Item>().unwrap().len(), items, "{asked}: an item was filed");
    }
    // Inside what it was given, or a folder inside a volume or beside a
    // login: passed on as any.
    for path in ["/srv/footage/.config", "/Volumes/External/pill-wt-b98", "/System/Volumes/Data/Volumes/External/pill", "~/.config/nvim", "~/.local/bin", "~/Library/Fonts"] {
        made::<ThreadId>(&w.ok(agent.clone(), started(&p, "Grade", &[path])));
        w.ok(agent.clone(), filed(&p, "Grade", &[path]));
    }
}

/// What the member gave a thread (its task's paths, or the folder it works
/// in) it passes on, and a thread it starts naming none inherits it.
#[test]
fn a_volume_or_login_folder_the_member_gave_is_passed_on_and_inherited() {
    let mut w = World::new();
    let p = w.project("Film");
    let given: ThreadId = made(&w.ok(w.member(), started(&p, "Back up", &["/Volumes/External", "~/.config"])));
    let agent = World::agent(&given);
    let kid: ThreadId = made(&w.ok(agent.clone(), started(&p, "Copy", &["/Volumes/External", "~/.config"])));
    assert_eq!(thread_row(&w, &kid).paths, vec!["/Volumes/External", "~/.config"]);
    w.ok(agent.clone(), filed(&p, "Copy", &["/Volumes/External"]));
    let heir: ThreadId = made(&w.ok(agent.clone(), started(&p, "Heir", &[])));
    assert_eq!(thread_row(&w, &heir).paths, vec!["/Volumes/External", "~/.config"]);
    // Its line's: the kid passes on what it inherited.
    made::<ThreadId>(&w.ok(World::agent(&kid), started(&p, "Grandkid", &["~/.config"])));
    // Given one, not the other.
    let why = w.refused(agent, started(&p, "Wider", &["~/.codex"])).to_string();
    assert!(why.contains(SELF_GRANT), "{why}");

    // The folder the member set it to work in.
    let mut create = new_thread(Some(&p), "On the disk");
    create.folder = Some("/Volumes/External".into());
    let on_disk: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    made::<ThreadId>(&w.ok(World::agent(&on_disk), started(&p, "Copy", &["/Volumes/External"])));
    assert!(w.refused(World::agent(&on_disk), started(&p, "Wider", &["/System/Volumes/Data"])).to_string().contains(SELF_GRANT));
}

fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }));
}

/// Whether a thread's own sandbox job sending `folder` ran, was asked, or
/// was refused as a whole volume (nothing asked, nothing run).
fn sends(w: &mut World, thread: &ThreadId, folder: &str) -> &'static str {
    let (asks, jobs) = (w.store.all::<Ask>().unwrap().len(), w.store.all::<Job>().unwrap().len());
    let sandbox = JobSandbox { folder: Some(folder.into()), ..JobSandbox::default() };
    match w.send(World::agent(thread), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make test".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })) {
        Ok(applied) => match applied.output {
            Output::Created { .. } => "ran",
            Output::Raised { .. } => "asked",
            other => panic!("{folder}: {other:?}"),
        },
        Err(Rejected::Invalid { reason }) if reason.ends_with("is a whole volume: send a folder inside it") => {
            assert_eq!((w.store.all::<Ask>().unwrap().len(), w.store.all::<Job>().unwrap().len()), (asks, jobs), "{folder}: refused, yet asked or run");
            "refused"
        }
        Err(other) => panic!("{folder}: {other:?}"),
    }
}

/// R1 and P2-2, end to end: a sandbox job never sends a whole volume,
/// whoever gave it (its pack would refuse it: refused up front, nothing
/// asked), and sends a folder holding logins unasked only when its thread
/// was given it, by the member (its task, an item he filed that it
/// claims, the folders its project sends) or its line; a thread that tries
/// to make one its own is refused, and its job is still asked.
#[test]
fn a_sandbox_job_sends_a_volume_or_login_folder_unasked_only_when_given() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Film");
    let o = w.outcome(&p, "Ship");
    let hive: ThreadId = made(&w.ok(w.member(), started(&p, "Plan", &["/srv/footage"])));
    for (folder, job) in [("/Volumes/External", "refused"), ("/System/Volumes/Data/Volumes/External", "refused"), ("/System/Volumes/VM", "refused"), ("~/.codex", "asked"), ("~/.config", "asked")] {
        assert_eq!(sends(&mut w, &hive, folder), job, "{folder}");
        // Its own task paths or an item to claim, it cannot make it.
        w.refused(World::agent(&hive), started(&p, "Self", &[folder]));
        w.refused(World::agent(&hive), filed(&p, "Self", &[folder]));
        assert_eq!(sends(&mut w, &hive, folder), job, "{folder}");
    }
    // A folder inside a volume is sent as any.
    assert_eq!(sends(&mut w, &hive, "/Volumes/External/pill-wt-b98"), "ran");

    // The member gave it: its own, and its line's; a volume never goes.
    let given: ThreadId = made(&w.ok(w.member(), started(&p, "Back up", &["/Volumes/External", "~/.config"])));
    assert_eq!(sends(&mut w, &given, "/Volumes/External"), "refused");
    assert_eq!(sends(&mut w, &given, "~/.config"), "ran");
    let heir: ThreadId = made(&w.ok(World::agent(&given), started(&p, "Heir", &[])));
    assert_eq!(sends(&mut w, &heir, "~/.config"), "ran");
    let named: ThreadId = made(&w.ok(World::agent(&given), started(&p, "Named", &["~/.config"])));
    assert_eq!(sends(&mut w, &named, "~/.config"), "ran");
    assert_eq!(sends(&mut w, &named, "~/.codex"), "asked");

    // An item the member filed with it, once claimed.
    let worker = w.thread(Some(&p), "Worker");
    let item = match w.ok(w.member(), Command::ItemFile(ItemFile { paths: vec!["~/.codex".into()], ..item_under(&o, "Rotate the login") })).output {
        Output::Filed { item, .. } => item,
        other => panic!("{other:?}"),
    };
    assert_eq!(sends(&mut w, &worker, "~/.codex"), "asked");
    w.claim(&worker, &item, 600_000).unwrap();
    assert_eq!(sends(&mut w, &worker, "~/.codex"), "ran");
}

/// Hill-Climb Waves 24C and 27B: a relative path an item names is refused
/// by the name of its argument, with the path as given and `touches` named
/// for the repo's files, and never made absolute; so is any other the
/// rules refuse, `touches` unsaid. Nothing is filed.
#[test]
fn a_refused_item_path_names_its_argument() {
    let mut w = World::new();
    let p = w.project("Film");
    let hive: ThreadId = made(&w.ok(w.member(), started(&p, "Cut the trailer", &["/srv/footage"])));
    for given in ["repo", "./repo", "pill/crates/hub", "."] {
        for by in [World::agent(&hive), w.member()] {
            let refused = w.refused(by, filed(&p, "Grade", &["/srv/footage", given]));
            let Rejected::Invalid { reason } = &refused else { panic!("{given}: {refused:?}") };
            assert_eq!(*reason, format!("paths: a task's path is absolute (`/srv/data`) or under the home folder (`~/notes`): `{given}` is not; for repo-relative files the task edits, use `touches` instead"));
        }
    }
    for given in ["/", "~/.ssh", "/srv/../etc"] {
        let refused = w.refused(World::agent(&hive), filed(&p, "Grade", &[given])).to_string();
        assert!(refused.contains("paths: a task ") || refused.contains("paths: a task's path "), "{given}: {refused}");
        assert!(!refused.contains("touches"), "{given}: {refused}");
    }
    assert!(w.store.all::<Item>().unwrap().is_empty(), "a refused item was filed");
}

/// M4: a folder of logins the member has the project send with its work
/// is given to its threads as their own: sent unasked, and passed on to
/// the threads and items they make.
#[test]
fn a_login_folder_the_project_sends_is_its_threads_to_pass_on() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Film");
    let worker: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    assert!(w.refused(World::agent(&worker), started(&p, "Sign in", &["~/.config"])).to_string().contains(SELF_GRANT));
    w.ok(w.member(), sent(&p, &["~/.config"]));
    made::<ThreadId>(&w.ok(World::agent(&worker), started(&p, "Sign in", &["~/.config"])));
    w.ok(World::agent(&worker), filed(&p, "Sign in", &["~/.config"]));
    assert_eq!(sends(&mut w, &worker, "~/.config"), "ran");
    // Another project's thread is not given it.
    let other = w.project("Ads");
    let theirs: ThreadId = made(&w.ok(w.member(), started(&other, "Cut", &["/srv/ads"])));
    assert!(w.refused(World::agent(&theirs), started(&other, "Sign in", &["~/.config"])).to_string().contains(SELF_GRANT));
}

/// M6: a thread the record does not have names no path: refused before
/// anything is made (its words, from `paths_the_caller_holds` behind
/// that, are checked in `reduce::item`'s own tests).
#[test]
fn a_thread_the_record_does_not_have_passes_on_no_path() {
    let mut w = World::new();
    let p = w.project("Film");
    let missing: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    for command in [started(&p, "Escalate", &["/mnt/archive"]), filed(&p, "Escalate", &["/mnt/archive"])] {
        let why = w.refused(World::agent(&missing), command).to_string();
        assert!(!why.contains("contact"), "{why}");
    }
    assert!(w.store.all::<Item>().unwrap().is_empty());
    assert!(w.store.all::<Thread>().unwrap().iter().all(|t| t.title != "Escalate"));
}

#[test]
fn the_member_names_any_task_path_but_never_a_whole_home_or_a_folder_of_keys() {
    let mut w = World::new();
    let p = w.project("Film");
    w.ok(w.member(), filed(&p, "Archive", &["/mnt/archive", "~/work/film"]));
    for broad in ["~", "/", "/Users", "/home", "/etc", "/Users/ana", "~/.ssh", "~/Library/Keychains", "~/.aws", "~/.pill"] {
        w.refused(w.member(), filed(&p, "Too broad", &[broad]));
        w.refused(w.member(), started(&p, "Too broad", &[broad]));
        let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Fine", &["/srv/fine"])));
        w.refused(w.member(), Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(thread), paths: vec![broad.into()], node: None, why: None }));
    }
}

#[test]
fn a_path_let_read_on_one_node_is_that_nodes_alone() {
    let mut w = World::new();
    let p = w.project("Film");
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "The edit suite".into(), public_key: format!("sha256:{}", "7a".repeat(32)) })));
    w.ok(w.member(), Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(thread.clone()), paths: vec!["/mnt/archive".into()], node: Some(node.clone()), why: None }));
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.paths, vec!["/srv/footage"], "not on every node");
    assert_eq!(row.node_paths, vec![NodePath { node: node.clone(), path: "/mnt/archive".into() }]);
    // A thread it starts takes the task's paths, never what one node let it read.
    let child: ThreadId = made(&w.ok(World::agent(&thread), started(&p, "Helper", &[])));
    let child = w.store.find::<Thread>(child.as_str()).unwrap().unwrap();
    assert_eq!(child.paths, vec!["/srv/footage"]);
    assert!(child.node_paths.is_empty());
    // Named outright, it is passed on as any path a task may name is.
    let named: ThreadId = made(&w.ok(World::agent(&thread), started(&p, "Helper", &["/mnt/archive"])));
    let named = w.store.find::<Thread>(named.as_str()).unwrap().unwrap();
    assert_eq!(named.paths, vec!["/mnt/archive"]);
    assert!(named.node_paths.is_empty());
    // The same again changes nothing.
    let again = w.ok(w.member(), Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(thread.clone()), paths: vec!["/mnt/archive/".into()], node: Some(node), why: None }));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
}

fn sent(project: &ProjectId, folders: &[&str]) -> Command {
    sent_on(project, folders.iter().map(|f| SentFolder::from(*f)).collect())
}

fn sent_on(project: &ProjectId, folders: Vec<SentFolder>) -> Command {
    Command::ProjectSetSent(ProjectSetSent { project: project.clone(), sent: Sent { folders, ..Sent::default() } })
}

fn sent_folders(w: &World, project: &ProjectId) -> Vec<String> {
    sent_held(w, project).into_iter().map(|f| f.path).collect()
}

fn sent_held(w: &World, project: &ProjectId) -> Vec<SentFolder> {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().settings.sent.folders
}

/// RF-2: a folder a project sends may name the machine it is on. A thread
/// adding one, moving one to another machine or widening one from a
/// machine to every machine asks the member first, and the ask names the
/// machine by its name; narrowing one to a machine, or dropping one, is
/// not new. A folder bound to something that is not one of the
/// workspace's machines is refused; one bound to a machine revoked since
/// stays through the member's other edits.
#[test]
fn a_folder_bound_to_a_machine_is_asked_about_by_that_machine_and_narrowing_is_not() {
    let mut w = World::new();
    let p = w.project("Film");
    let suite = paired(&mut w, "The edit suite", "7a");
    let laptop = paired(&mut w, "Laptop", "8b");
    let on = |path: &str, node: &NodeId| SentFolder::on_node(path, node.clone());
    w.ok(w.member(), sent_on(&p, vec!["~/work/film".into(), on("/srv/cuts", &suite)]));
    assert_eq!(sent_held(&w, &p), vec![SentFolder::unbound("~/work/film"), on("/srv/cuts", &suite)]);
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let agent = World::agent(&thread);
    let title = |out: &Applied| match &out.output {
        Output::Raised { ask } => ask.title.clone(),
        other => panic!("not asked: {other:?}"),
    };
    // Added on one machine: said with that machine.
    let added = w.ok(agent.clone(), sent_on(&p, vec!["~/work/film".into(), on("/srv/cuts", &suite), on("/srv/grade", &laptop)]));
    assert_eq!(title(&added), "Let Film's threads read /srv/grade on Laptop");
    // Moved to another machine, and widened to every machine: each asked.
    let moved = w.ok(agent.clone(), sent_on(&p, vec!["~/work/film".into(), on("/srv/cuts", &laptop)]));
    assert_eq!(title(&moved), "Let Film's threads read /srv/cuts on Laptop");
    let widened = w.ok(agent.clone(), sent_on(&p, vec!["~/work/film".into(), "/srv/cuts".into()]));
    assert_eq!(title(&widened), "Let Film's threads read /srv/cuts on every machine");
    // Two machines, or one and every machine: each folder with its own.
    let mixed = w.ok(agent.clone(), sent_on(&p, vec![on("/srv/grade", &laptop), "/mnt/archive".into()]));
    assert_eq!(title(&mixed), "Let Film's threads read /srv/grade (Laptop), /mnt/archive");
    for ask in w.store.all::<Ask>().unwrap() {
        assert!(!ask.title.contains("nod_") && !ask.title.to_lowercase().contains("node"), "{}", ask.title);
    }
    assert_eq!(sent_held(&w, &p), vec![SentFolder::unbound("~/work/film"), on("/srv/cuts", &suite)], "applied without asking");
    // Narrowed to a machine, or dropped: not new, applied.
    let narrowed = w.ok(agent.clone(), sent_on(&p, vec![on("~/work/film", &laptop), on("/srv/cuts", &suite)]));
    assert!(!matches!(narrowed.output, Output::Raised { .. }), "{:?}", narrowed.output);
    assert_eq!(sent_held(&w, &p), vec![on("~/work/film", &laptop), on("/srv/cuts", &suite)]);
    // The same path on two machines is two folders.
    w.ok(w.member(), sent_on(&p, vec![on("/srv/cuts", &suite), on("/srv/cuts", &laptop)]));
    assert_eq!(sent_held(&w, &p).len(), 2);
    // Bound to no machine of the workspace's: refused.
    let stranger: NodeId = pill_proto::IdGen::new().id(77);
    w.refused(w.member(), sent_on(&p, vec![on("/srv/cuts", &stranger)]));
    // Revoked since: kept through the member's edits, never newly bound.
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: suite.clone() }));
    w.ok(w.member(), sent_on(&p, vec![on("/srv/cuts", &suite), "~/work/notes".into()]));
    assert_eq!(sent_held(&w, &p), vec![on("/srv/cuts", &suite), SentFolder::unbound("~/work/notes")]);
    w.refused(w.member(), sent_on(&p, vec![on("/srv/cuts", &suite), on("/srv/new", &suite)]));
}

/// The folders a project sends with its work are read by every thread of
/// it on every node: no one names a whole machine, home or system folder
/// or a folder of keys there, and a thread never adds one itself.
#[test]
fn a_projects_sent_folders_are_never_broad_and_a_thread_asks_to_add_one() {
    let mut w = World::new();
    let p = w.project("Film");
    w.ok(w.member(), sent(&p, &["~/work/film/"]));
    assert_eq!(sent_folders(&w, &p), vec!["~/work/film"]);
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let agent = World::agent(&thread);
    for broad in ["/", "~", "~/", "~/.ssh", "/Users", "/Users/ana", "/etc", "~/.aws", "/srv/../etc", "work"] {
        w.refused(w.member(), sent(&p, &["~/work/film", broad]));
        let refused = w.refused(agent.clone(), sent(&p, &["~/work/film", broad]));
        assert!(!matches!(refused, Rejected::MembersOnly { .. }), "{broad}: {refused}");
        assert_eq!(sent_folders(&w, &p), vec!["~/work/film"], "{broad}");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "a broad folder is refused, never asked about");

    // A folder a thread adds or changes is the member's to say, even on a
    // turn that took his own message.
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();
    let added = w.ok(agent.clone(), sent(&p, &["~/work/film", "/mnt/archive"]));
    assert!(matches!(added.output, Output::Raised { .. }), "{:?}", added.output);
    assert_eq!(sent_folders(&w, &p), vec!["~/work/film"], "applied without asking");
    let changed = w.ok(agent.clone(), sent(&p, &["/mnt/archive"]));
    assert!(matches!(changed.output, Output::Raised { .. }), "{:?}", changed.output);
    w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), "Send the archive too".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let before = asks(&w);
    let on_his_turn = w.ok(agent.clone(), sent(&p, &["~/work/film", "/mnt/archive"]));
    assert!(matches!(on_his_turn.output, Output::Raised { .. }), "{:?}", on_his_turn.output);
    assert_eq!(asks(&w), before + 1);
    assert_eq!(sent_folders(&w, &p), vec!["~/work/film"], "applied without asking on his turn");
    // Sending fewer folders, or the same ones, is not a new one.
    w.ok(agent.clone(), sent(&p, &["~/work/film/"]));
    w.ok(agent.clone(), sent(&p, &[]));
    assert!(sent_folders(&w, &p).is_empty());
}

fn allow(paths: &[&str], node: Option<&NodeId>) -> Command {
    Command::ThreadAllowPaths(ThreadAllowPaths { thread: None, paths: paths.iter().map(|p| (*p).to_owned()).collect(), node: node.cloned(), why: Some("To read the archive".into()) })
}

/// The `thread.allow_paths` an ask keeps for the member's yes.
fn kept_allow(ask: &Ask) -> ThreadAllowPaths {
    ask.parts
        .iter()
        .find_map(|part| match &part.spec {
            PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match command.as_ref() {
                Command::ThreadAllowPaths(a) => Some(a.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("the ask keeps the change")
}

fn yes(ask: &Ask) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A thread that names no thread asks to read more for itself: the ask
/// names it, and the member's yes lets it read them.
#[test]
fn a_thread_asking_to_read_more_names_itself_and_the_members_yes_lets_it() {
    let mut w = World::new();
    let p = w.project("Film");
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut the trailer", &["/srv/footage"])));
    let agent = World::agent(&thread);

    let asked = w.ok(agent.clone(), allow(&["/mnt/archive"], None));
    let Output::Raised { ask } = asked.output else { panic!("asked: {:?}", asked.output) };
    assert!(ask.title.contains("Cut the trailer"), "{}", ask.title);
    assert_eq!(ask.thread.as_ref(), Some(&thread));
    assert_eq!(kept_allow(&ask).thread.as_ref(), Some(&thread), "the kept command names the asking thread");
    assert_eq!(thread_row(&w, &thread).paths, vec!["/srv/footage"], "applied before the member's yes");

    let said = w.ok(w.member(), yes(&ask));
    assert_eq!(events_of(&said.events, EventKind::ThreadPathsSet).len(), 1);
    assert_eq!(events_of(&said.events, EventKind::SettingChanged).len(), 1);
    assert_eq!(w.store.find::<Ask>(ask.id.as_str()).unwrap().unwrap().state, AskState::Answered);
    assert_eq!(thread_row(&w, &thread).paths, vec!["/srv/footage", "/mnt/archive"]);

    // On one node: the same, read there alone.
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "The edit suite".into(), public_key: format!("sha256:{}", "7a".repeat(32)) })));
    let asked = w.ok(agent, allow(&["/mnt/stills"], Some(&node)));
    let Output::Raised { ask } = asked.output else { panic!("asked: {:?}", asked.output) };
    assert_eq!(kept_allow(&ask).thread.as_ref(), Some(&thread));
    let said = w.ok(w.member(), yes(&ask));
    assert_eq!(events_of(&said.events, EventKind::ThreadPathsSet).len(), 1);
    let row = thread_row(&w, &thread);
    assert_eq!(row.paths, vec!["/srv/footage", "/mnt/archive"]);
    assert_eq!(row.node_paths, vec![NodePath { node, path: "/mnt/stills".into() }]);
}

/// What the member's yes would refuse is refused now, and what it would
/// change nothing by is skipped: neither is asked.
#[test]
fn a_thread_asking_for_what_a_yes_would_refuse_or_skip_is_never_asked() {
    let mut w = World::new();
    let p = w.project("Film");
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let agent = World::agent(&thread);
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();

    let bads: [&[&str]; 6] = [&[], &[""], &["relative/path"], &["/srv/../etc"], &["~/.ssh"], &["/"]];
    for bad in bads {
        w.refused(agent.clone(), allow(bad, None));
        assert_eq!(asks(&w), 0, "{bad:?}: asked");
    }
    let gone: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    let refused = w.refused(agent.clone(), allow(&["/mnt/archive"], Some(&gone)));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    assert_eq!(asks(&w), 0, "a machine that is not there: asked");

    let held = w.ok(agent.clone(), allow(&["/srv/footage/stills", "/srv/footage"], None));
    assert!(matches!(held.output, Output::Skipped { .. }), "{:?}", held.output);
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "The edit suite".into(), public_key: format!("sha256:{}", "7a".repeat(32)) })));
    let held = w.ok(agent, allow(&["/srv/footage/stills"], Some(&node)));
    assert!(matches!(held.output, Output::Skipped { .. }), "{:?}", held.output);
    assert_eq!(asks(&w), 0, "what it may read already: asked");
}

/// Takes the thread out of a kept `thread.allow_paths`, as an ask raised
/// before a thread's own call was kept naming it.
fn strip_thread(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            if map.contains_key("paths") && map.contains_key("why") && map.remove("thread").is_some() {
                return true;
            }
            map.values_mut().fold(false, |found, v| strip_thread(v) | found)
        }
        serde_json::Value::Array(items) => items.iter_mut().fold(false, |found, v| strip_thread(v) | found),
        _ => false,
    }
}

/// An ask raised before a thread's own call was kept naming it still lets
/// that thread read them on the member's yes.
#[test]
fn an_ask_kept_without_its_thread_is_the_asking_threads_on_a_yes() {
    let dir = std::env::temp_dir().join(format!("pill-allow-paths-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let p = w.project("Film");
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let asked = w.ok(World::agent(&thread), allow(&["/mnt/archive"], None));
    let Output::Raised { ask } = asked.output else { panic!("asked: {:?}", asked.output) };

    let raw = rusqlite::Connection::open(&path).unwrap();
    let body: String = raw.query_row("SELECT body FROM r_ask WHERE id = ?", [ask.id.as_str()], |r| r.get(0)).unwrap();
    let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(strip_thread(&mut body), "the kept command named its thread");
    raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [body.to_string(), ask.id.to_string()]).unwrap();
    drop(raw);
    let kept = w.store.find::<Ask>(ask.id.as_str()).unwrap().unwrap();
    assert_eq!(kept_allow(&kept).thread, None);
    assert_eq!(kept.thread.as_ref(), Some(&thread));

    let said = w.ok(w.member(), yes(&kept));
    assert_eq!(events_of(&said.events, EventKind::ThreadPathsSet).len(), 1);
    assert_eq!(events_of(&said.events, EventKind::SettingChanged).len(), 1);
    assert_eq!(w.store.find::<Ask>(kept.id.as_str()).unwrap().unwrap().state, AskState::Answered);
    assert_eq!(thread_row(&w, &thread).paths, vec!["/srv/footage", "/mnt/archive"]);
    let _ = std::fs::remove_dir_all(&dir);
}

fn ask_for(thread: &ThreadId, paths: &[&str], node: Option<&NodeId>) -> Command {
    let Command::ThreadAllowPaths(mut a) = allow(paths, node) else { unreachable!() };
    a.thread = Some(thread.clone());
    Command::ThreadAllowPaths(a)
}

/// A machine paired under a key of its own (`key`: two hex digits).
fn paired(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })))
}

/// A thread across a sealed compartment and one that is not there read
/// alike, whatever is asked for it: bad paths, a machine that is not
/// there, or paths a yes would let it read. None is asked.
#[test]
fn a_sealed_thread_and_a_missing_one_are_refused_alike_and_never_asked() {
    let mut w = World::new();
    let client = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(serde_json::from_value(serde_json::json!({ "name": "A", "sealed": true })).unwrap())));
    w.ok(w.member(), Command::ProjectSetCompartment(serde_json::from_value(serde_json::json!({ "project": client, "compartment": sealed })).unwrap()));
    let hidden: ThreadId = made(&w.ok(w.member(), started(&client, "Their books", &["/srv/books"])));
    let film = w.project("Film");
    let caller: ThreadId = made(&w.ok(w.member(), started(&film, "Cut", &["/srv/footage"])));
    let agent = World::agent(&caller);
    let missing: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    let gone: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();

    let asks: [(&[&str], Option<&NodeId>); 4] = [(&["relative/path"], None), (&[], None), (&["/mnt/archive"], Some(&gone)), (&["/mnt/archive"], None)];
    for (paths, node) in asks {
        for target in [&hidden, &missing] {
            let refused = w.refused(agent.clone(), ask_for(target, paths, node));
            assert!(
                matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thread && row.id == target.to_string()),
                "{paths:?} {node:?} for {target}: {refused:?}"
            );
        }
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "asked across a sealed compartment");
    assert_eq!(thread_row(&w, &hidden).paths, vec!["/srv/books"]);
    // A caller the record does not know has nobody's authority, whatever it
    // asks: it is refused as itself not being there (`setting::guard`).
    let refused = w.refused(World::agent(&missing), allow(&["relative/path"], Some(&gone)));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thread && row.id == missing.as_str()), "{refused:?}");
}

/// Another thread the caller may see that may read the paths already:
/// skipped, never asked.
#[test]
fn another_thread_that_may_read_them_already_is_skipped_not_asked() {
    let mut w = World::new();
    let p = w.project("Film");
    let other: ThreadId = made(&w.ok(w.member(), started(&p, "Grade", &["/srv/footage"])));
    let caller: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/cuts"])));
    let node = paired(&mut w, "The edit suite", "7a");
    for on in [None, Some(&node)] {
        let held = w.ok(World::agent(&caller), ask_for(&other, &["/srv/footage/stills"], on));
        assert!(matches!(held.output, Output::Skipped { .. }), "{on:?}: {:?}", held.output);
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty());
    // One it may not read yet is asked, for that thread.
    let asked = w.ok(World::agent(&caller), ask_for(&other, &["/mnt/archive"], None));
    let Output::Raised { ask } = asked.output else { panic!("asked: {:?}", asked.output) };
    assert_eq!(kept_allow(&ask).thread.as_ref(), Some(&other));
}

/// A yes past a thread's caps would be refused: so it is refused now, and
/// nothing is asked. 32 paths a task names; 128 let read node by node,
/// across every node.
#[test]
fn a_thread_at_its_caps_is_refused_up_front_and_never_asked() {
    let mut w = World::new();
    let p = w.project("Film");
    let full: Vec<String> = (0..TASK_PATHS_MOST).map(|n| format!("/p/{n}")).collect();
    let full: Vec<&str> = full.iter().map(String::as_str).collect();
    let wide: ThreadId = made(&w.ok(w.member(), started(&p, "Wide", &full)));
    assert_eq!(thread_row(&w, &wide).paths.len(), TASK_PATHS_MOST);
    let refused = w.refused(World::agent(&wide), allow(&["/mnt/one-more"], None));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("at most")), "{refused:?}");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "the 33rd path was asked");

    let granted: ThreadId = made(&w.ok(w.member(), started(&p, "Granted", &["/srv/footage"])));
    let (a, b) = (paired(&mut w, "Suite A", "7a"), paired(&mut w, "Suite B", "7b"));
    for (round, node) in [&a, &a, &b, &b].into_iter().enumerate() {
        let paths: Vec<String> = (0..TASK_PATHS_MOST).map(|n| format!("/n/{round}/{n}")).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        w.ok(w.member(), ask_for(&granted, &paths, Some(node)));
    }
    assert_eq!(thread_row(&w, &granted).node_paths.len(), TASK_PATHS_MOST * 4);
    let refused = w.refused(World::agent(&granted), allow(&["/mnt/one-more"], Some(&a)));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("node by node")), "{refused:?}");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "the 129th grant was asked");
}

/// RF-2 Step 4 (P1): a thread binding a folder to something that is not
/// one of the workspace's machines (none by that id, a provider's sandbox,
/// one revoked) is refused at once, and nothing is asked of the member.
#[test]
fn a_threads_folder_on_no_machine_of_the_workspaces_is_refused_before_anything_is_asked() {
    let mut w = World::new();
    let p = w.project("Film");
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let boxed = paired(&mut w, "bt-9a9a", "aa");
    let _ = w.hub(Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(boat), capacity: None, threads_dir: None, home: None }));
    let gone = paired(&mut w, "Old laptop", "bb");
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: gone.clone() }));
    let stranger: NodeId = pill_proto::IdGen::new().id(77);
    let thread: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let agent = World::agent(&thread);
    let mut said = Vec::new();
    for node in [&stranger, &boxed, &gone] {
        let refused = w.refused(agent.clone(), sent_on(&p, vec![SentFolder::on_node("/srv/cuts", node.clone())]));
        said.push(refused.to_string());
    }
    assert!(said.iter().all(|s| s == &said[0]), "one refusal whatever the reason: {said:?}");
    assert!(said[0].contains("not one of the workspace's") && !said[0].contains("Old laptop") && !said[0].contains("bt-9a9a"), "{}", said[0]);
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing asked of the member");
    assert!(sent_held(&w, &p).is_empty());
}

/// RF-2 Step 4 (P1): a thread of sealed work binding a folder to a machine
/// its work does not reach is refused in the very words a machine that is
/// not there is: no thread learns that a machine it may not see exists,
/// nor its name.
#[test]
fn a_sealed_threads_folder_on_a_machine_it_does_not_reach_reads_as_one_not_there() {
    let mut w = World::new();
    let vault = w.project("Vault");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    let studio = paired(&mut w, "Studio", "7a");
    let stranger: NodeId = pill_proto::IdGen::new().id(77);
    let sealed = w.thread(Some(&vault), "Plan the vault");
    let agent = World::agent(&sealed);
    let set = |node: &NodeId| sent_on(&vault, vec![SentFolder::on_node("/srv/vault", node.clone())]);
    let out_of_reach = w.refused(agent.clone(), set(&studio)).to_string();
    let not_there = w.refused(agent.clone(), set(&stranger)).to_string();
    assert_eq!(out_of_reach, not_there, "set_sent: no oracle");
    // Refused for the machine itself, never by something checked before it.
    for said in [&out_of_reach, &not_there] {
        assert!(said.contains("not one of the workspace's"), "{said}");
    }
    assert!(!out_of_reach.contains("Studio"), "{out_of_reach}");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing asked of the member");
    // Open work reaching Studio binds it, asked of the member as before.
    let p = w.project("Film");
    let open: ThreadId = made(&w.ok(w.member(), started(&p, "Cut", &["/srv/footage"])));
    let asked = w.ok(World::agent(&open), sent_on(&p, vec![SentFolder::on_node("/srv/cuts", studio.clone())]));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
}

/// RF-2 Step 4 (P2-3): a folder an older record kept that no task may name
/// now (`/`, `~`) never stops the member saving the rest: sent back as it
/// is held, it is let go with the save; one newly given is still refused.
#[test]
fn a_broad_folder_an_older_record_kept_is_let_go_with_the_next_save() {
    let dir = std::env::temp_dir().join(format!("pill-sent-legacy-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let p = w.project("Film");
    w.ok(w.member(), sent(&p, &["/srv/app"]));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let text: String = raw.query_row("SELECT body FROM r_project WHERE id = ?", [p.as_str()], |row| row.get(0)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["settings"]["sent"]["folders"] = serde_json::json!(["/", "~", "/srv/app"]);
    raw.execute("UPDATE r_project SET body = ? WHERE id = ?", [value.to_string(), p.to_string()]).unwrap();
    drop(raw);
    assert_eq!(sent_folders(&w, &p), vec!["/", "~", "/srv/app"], "the premise: held as an older record wrote it");
    // The app sends back what it read, with one folder added.
    w.ok(w.member(), sent(&p, &["/", "~", "/srv/app", "~/work/notes"]));
    assert_eq!(sent_folders(&w, &p), vec!["/srv/app", "~/work/notes"], "the broad ones let go");
    // Held with a space round it, it is the same folder.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let text: String = raw.query_row("SELECT body FROM r_project WHERE id = ?", [p.as_str()], |row| row.get(0)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["settings"]["sent"]["folders"] = serde_json::json!([" ~ ", "/srv/app"]);
    raw.execute("UPDATE r_project SET body = ? WHERE id = ?", [value.to_string(), p.to_string()]).unwrap();
    drop(raw);
    w.ok(w.member(), sent(&p, &["~", "/srv/app", "~/work/notes"]));
    assert_eq!(sent_folders(&w, &p), vec!["/srv/app", "~/work/notes"], "let go, however it is spaced");
    // A broad one given anew is refused as ever.
    w.refused(w.member(), sent(&p, &["/srv/app", "~"]));
    assert_eq!(sent_folders(&w, &p), vec!["/srv/app", "~/work/notes"]);
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}
