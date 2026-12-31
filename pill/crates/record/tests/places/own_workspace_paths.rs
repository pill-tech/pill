//! A thread's own folder in Pill's state (`~/.pill/node/threads/<thread>`)
//! is its own: it may send it to a sandbox (`job.start` with `sandbox`) and
//! pass it on to the threads it starts (`thread.create` with `paths`), and
//! those keep it as their task's paths. Nothing else of Pill's state is
//! ever a task's: not `~/.pill` itself, the hub's or the node's state, the
//! node's keys or harness homes, `threads` itself, another thread's folder,
//! nor a folder that holds keys inside its own.
//!
//! Run with `cargo test -p pill-record --test places own_workspace_paths::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const SELF: &str = "thr_01JD0000000000000000000001";
const OTHER: &str = "thr_01JD0000000000000000000002";

fn own(rest: &str) -> String {
    format!("~/.pill/node/threads/{SELF}{rest}")
}

fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
}

/// A thread the member starts, with the id and folder a node gives it.
fn member_thread(w: &mut World, project: Option<&ProjectId>, id: &str, title: &str) -> ThreadId {
    member_thread_with(w, project, id, title, &[])
}

/// As [`member_thread`], with the task's paths the member gives it.
fn member_thread_with(w: &mut World, project: Option<&ProjectId>, id: &str, title: &str, paths: &[&str]) -> ThreadId {
    let mut create = new_thread(project, title);
    create.paths = paths.iter().map(|p| (*p).to_owned()).collect();
    create.id = Some(ThreadId::parse(id).unwrap());
    create.folder = Some(format!("~/.pill/node/threads/{id}"));
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn in_sandbox(thread: &ThreadId, folder: &str) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox { folder: Some(folder.into()), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn started(project: Option<&ProjectId>, title: &str, paths: &[String]) -> Command {
    let mut create = new_thread(project, title);
    create.paths = paths.to_vec();
    Command::ThreadCreate(create)
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// Paths in Pill's state thread `SELF` may never name.
fn never() -> Vec<String> {
    vec![
        "~/.pill".into(),
        "~/.pill/hub".into(),
        "~/.pill/node".into(),
        "~/.pill/node/keys".into(),
        "~/.pill/node/homes".into(),
        "~/.pill/node/homes/claude".into(),
        "~/.pill/node/node.sqlite3".into(),
        "~/.pill/node/threads".into(),
        format!("~/.pill/node/threads/{OTHER}"),
        format!("~/.pill/node/threads/{OTHER}/repo"),
        format!("/Users/ana/.pill/node/threads/{OTHER}/repo"),
        own(&format!("/../{OTHER}")),
        own("/.ssh"),
        own("/repo/.aws"),
        own("/.netrc"),
        format!("~/.PILL/Node/Threads/{OTHER}"),
        format!("~\\.pill\\node\\threads\\{SELF}\\repo"),
        // Lookalikes a drive may fold, of its own folder too.
        format!("~/.p\u{200B}ill/node/threads/{OTHER}/out"),
        format!("~/.pill/node/thread\u{17F}/{OTHER}"),
        format!("~/.p\u{200B}ill/node/threads/{SELF}/repo"),
        own("/.\u{17F}sh"),
        own("/.git/.\u{200B}/hooks"),
        format!("~/.\u{200B}/.pill/node/threads/{OTHER}/out"),
        format!("~/.p\u{200E}ill/node/threads/{OTHER}/out"),
        format!("~/.pill/node/threads/{}/out", OTHER.to_uppercase()),
    ]
}

/// A thread sends its own folder in Pill's state, or one inside it, to a
/// sandbox, unasked as it sends any folder of its own; nothing else there.
#[test]
fn a_thread_sends_its_own_folder_in_pills_state_to_a_sandbox_and_no_other() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let me = member_thread(&mut w, None, SELF, "Build");
    let other = member_thread(&mut w, None, OTHER, "Someone else's");
    for folder in [own(""), own("/repo"), format!("/Users/ana/.pill/node/threads/{SELF}/repo"), format!("/home/rowan/.pill/node/threads/{SELF}/a/b")] {
        let applied = w.ok(World::agent(&me), in_sandbox(&me, &folder));
        assert!(matches!(applied.output, Output::Created { .. }), "{folder}: {:?}", applied.output);
        // The member starts one for it just the same.
        assert!(matches!(w.ok(w.member(), in_sandbox(&me, &folder)).output, Output::Created { .. }), "{folder}");
        // Its folder is no other thread's to send, the member's job for
        // that thread or not.
        assert!(matches!(w.refused(World::agent(&other), in_sandbox(&other, &folder)), Rejected::Invalid { .. }), "{folder}");
        assert!(matches!(w.refused(w.member(), in_sandbox(&other, &folder)), Rejected::Invalid { .. }), "{folder}");
    }
    let asks = w.store.all::<Ask>().unwrap().len();
    for folder in never() {
        let refused = w.refused(World::agent(&me), in_sandbox(&me, &folder));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{folder}: {refused:?}");
        assert!(refused.to_string().contains("the folder sent to a sandbox"), "{folder}: {refused}");
        w.refused(w.member(), in_sandbox(&me, &folder));
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing refused was asked");
}

/// A thread passes on its own folder in Pill's state to the threads it
/// starts, and they keep it as they keep any path: through what the member
/// lets them read and the items they claim, to the threads they start in
/// turn. No other thread's folder is ever passed on, nor anything else of
/// Pill's state, and items never carry one.
#[test]
fn a_thread_passes_on_its_own_folder_in_pills_state_and_its_line_keeps_it() {
    let mut w = World::new();
    let p = w.project("Film");
    let me = member_thread_with(&mut w, Some(&p), SELF, "Cut the trailer", &["/srv/luts"]);
    let stranger = member_thread(&mut w, Some(&p), OTHER, "Someone else's");
    let agent = World::agent(&me);

    // Its own, or inside it: passed on.
    for (i, path) in [own(""), own("/repo"), format!("/Users/ana/.pill/node/threads/{SELF}/repo"), format!("/home/rowan/.pill/node/threads/{SELF}/a/b")].into_iter().enumerate() {
        let child: ThreadId = made(&w.ok(agent.clone(), started(Some(&p), &format!("Helper {i}"), std::slice::from_ref(&path))));
        assert_eq!(row(&w, &child).paths, vec![normal_path(&path).unwrap()], "{path}");
    }
    // Nothing else of Pill's state, and nothing is made.
    for path in never() {
        let threads = w.store.all::<Thread>().unwrap().len();
        w.refused(agent.clone(), started(Some(&p), "Escalate", std::slice::from_ref(&path)));
        assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "{path}: a thread was made");
    }
    // Another thread never passes on this one's folder.
    let refused = w.refused(World::agent(&stranger), started(Some(&p), "Steal", &[own("/repo")]));
    assert!(refused.to_string().contains("Pill's own state"), "{refused}");
    // The member names none: Pill's state is never his to hand out either.
    w.refused(w.member(), started(Some(&p), "Hand out", &[own("/repo")]));
    // Items never carry it.
    let mut item = item_under(&"out_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(), "Grade");
    item.outcome = None;
    item.project = Some(p.clone());
    item.paths = vec![own("/repo")];
    let on_an_item = |path: &str| format!("an item never names a thread's own folder: `{path}`; leave `paths` out and share the files another way (a page, a board post, the repo), or name a path outside `~/.pill` you already hold; to hand a worker your own folder, start it with `thread_create` `paths` and `claim_item`");
    let refused = w.refused(agent.clone(), Command::ItemFile(item.clone()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert!(refused.to_string().ends_with(&on_an_item(&own("/repo"))), "{refused}");
    // Nor from the member, nor beside a path that would do; the path is
    // echoed as the record writes it.
    item.paths = vec!["/srv/luts".into(), format!(" {}// ", own(""))];
    let refused = w.refused(w.member(), Command::ItemFile(item.clone()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert!(refused.to_string().ends_with(&on_an_item(&own(""))), "{refused}");
    // Any home's spelling, and any thread's folder, not only the caller's.
    for path in [format!("/Users/ana/.pill/node/threads/{SELF}/repo"), format!("~/.pill/node/threads/{OTHER}/out")] {
        item.paths = vec![path.clone()];
        let refused = w.refused(agent.clone(), Command::ItemFile(item.clone()));
        assert!(refused.to_string().ends_with(&on_an_item(&path)), "{path}: {refused}");
    }
    // Ahead of the general refusal, wherever it sits in the list.
    item.paths = vec!["~/.pill/hub".into(), own("")];
    let refused = w.refused(agent.clone(), Command::ItemFile(item.clone()));
    assert!(refused.to_string().ends_with(&on_an_item(&own(""))), "{refused}");
    // The rest of Pill's state keeps the general refusal.
    item.paths = vec!["~/.pill/hub".into()];
    let refused = w.refused(agent.clone(), Command::ItemFile(item));
    assert!(refused.to_string().contains("Pill's own state"), "{refused}");

    // A child given its starter's `repo` keeps it ...
    let child: ThreadId = made(&w.ok(agent.clone(), started(Some(&p), "Grade the trailer", &[own("/repo"), "/srv/luts".into()])));
    let kid = World::agent(&child);
    // ... passes on what is inside it, and no more of its starter's folder.
    let grandchild: ThreadId = made(&w.ok(kid.clone(), started(Some(&p), "Grade a reel", &[own("/repo/reel1")])));
    assert_eq!(row(&w, &grandchild).paths, vec![own("/repo/reel1")]);
    for wider in [own(""), own("/other"), own("/repo/.ssh"), format!("~/.pill/node/threads/{OTHER}"), format!("~/.pill/node/threads/{}/../{SELF}", child)] {
        let refused = w.refused(kid.clone(), started(Some(&p), "Escalate", std::slice::from_ref(&wider)));
        assert!(!refused.to_string().is_empty(), "{wider}");
    }
    // Its own folder is its own to pass on.
    let own_child: ThreadId = made(&w.ok(kid.clone(), started(Some(&p), "Its own", &[format!("~/.pill/node/threads/{child}/out")])));
    assert_eq!(row(&w, &own_child).paths, vec![format!("~/.pill/node/threads/{child}/out")]);
    // Naming none, its thread takes what it holds, its starter's folder too.
    let plain: ThreadId = made(&w.ok(kid.clone(), started(Some(&p), "Log the takes", &[])));
    assert_eq!(row(&w, &plain).paths, vec![own("/repo"), "/srv/luts".to_owned()]);

    // The member lets it read more: what its starter gave it stays.
    w.ok(w.member(), Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(child.clone()), paths: vec!["/mnt/archive".into()], node: None, why: None }));
    assert_eq!(row(&w, &child).paths, vec![own("/repo"), "/srv/luts".to_owned(), "/mnt/archive".to_owned()]);
    // ... and never a folder in Pill's state.
    for path in [own("/repo/more"), format!("~/.pill/node/threads/{child}")] {
        w.refused(w.member(), Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(child.clone()), paths: vec![path], node: None, why: None }));
    }
    // It claims an item: the item's paths are added, its starter's stay.
    let o = w.outcome(&p, "Ship");
    let filed = w.ok(w.member(), Command::ItemFile(ItemFile { paths: vec!["/srv/stills".into()], ..item_under(&o, "Grade the stills") }));
    let Output::Filed { item, .. } = filed.output else { panic!("{:?}", filed.output) };
    w.claim(&child, &item, 600_000).unwrap();
    let paths = row(&w, &child).paths;
    assert!(paths.contains(&own("/repo")) && paths.contains(&"/srv/stills".to_owned()), "{paths:?}");
}

/// A sandbox job sends only its own thread's folder in Pill's state: a
/// child given its starter's folder reads it, but never sends it from its
/// machine, as the pack there would not (`sandbox_jobs::pack_line`).
#[test]
fn a_child_never_sends_its_starters_folder_in_pills_state_to_a_sandbox() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let me = member_thread(&mut w, None, SELF, "Build");
    let child: ThreadId = made(&w.ok(World::agent(&me), started(None, "Helper", &[own("/repo")])));
    assert_eq!(row(&w, &child).paths, vec![own("/repo")]);
    assert!(matches!(w.refused(World::agent(&child), in_sandbox(&child, &own("/repo"))), Rejected::Invalid { .. }));
    // Its own it sends.
    let applied = w.ok(World::agent(&child), in_sandbox(&child, &format!("~/.pill/node/threads/{child}/repo")));
    assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
}

/// A folder in Pill's state a thread was given stays in its project: a
/// discussion it starts in another project takes its task's paths without
/// it, while a thread it starts in its own keeps it.
#[test]
fn a_folder_in_pills_state_never_crosses_into_another_project() {
    let mut w = World::new();
    let p = w.project("Film");
    let q = w.project("Music");
    let me = member_thread_with(&mut w, Some(&p), SELF, "Cut the trailer", &["/srv/luts"]);
    let child: ThreadId = made(&w.ok(World::agent(&me), started(Some(&p), "Grade the trailer", &[own("/repo"), "/srv/luts".into()])));
    // In its own project, a thread it starts keeps it.
    let same: ThreadId = made(&w.ok(World::agent(&child), started(Some(&p), "Log the takes", &[])));
    assert_eq!(row(&w, &same).paths, vec![own("/repo"), "/srv/luts".to_owned()]);
    // In another, a discussion it starts takes the plain paths alone.
    let discuss = Command::DiscussionCreate(DiscussionCreate { project: q.clone(), title: "Score".into(), first_message: "Which cue?".into(), from_thread: Some(child.clone()), mentions: Vec::new() });
    let elsewhere: ThreadId = made(&w.ok(World::agent(&child), discuss));
    let there = row(&w, &elsewhere);
    assert_eq!(there.project.as_ref(), Some(&q));
    assert_eq!(there.paths, vec!["/srv/luts".to_owned()]);
    // ... and that thread never names it either.
    let refused = w.refused(World::agent(&elsewhere), started(Some(&q), "Borrow", &[own("/repo")]));
    assert!(!refused.to_string().is_empty());
    // Its own starter's own folder crosses no more than one it was given.
    let from_me: ThreadId = made(&w.ok(World::agent(&me), Command::DiscussionCreate(DiscussionCreate { project: q.clone(), title: "Mix".into(), first_message: "Levels?".into(), from_thread: Some(me.clone()), mentions: Vec::new() })));
    assert_eq!(row(&w, &from_me).paths, vec!["/srv/luts".to_owned()]);
}
