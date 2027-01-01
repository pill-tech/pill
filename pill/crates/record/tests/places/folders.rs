//! Where a thread works on its node: a member names a folder; a thread it
//! starts works in its starter's, or in one its starter names within the
//! bounds a task's paths keep.
//!
//! Run with `cargo test -p pill-record --test places folders::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn folder_of(w: &World, thread: &ThreadId) -> Option<String> {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().folder
}

fn in_folder(title: &str, folder: Option<&str>) -> ThreadCreate {
    let mut create = new_thread(None, title);
    create.folder = folder.map(str::to_owned);
    create
}

#[test]
fn a_member_names_a_folder_and_a_thread_works_in_its_starters() {
    let mut w = World::new();
    let site: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_folder("The site", Some("/Users/owner/code/site")))));
    assert_eq!(folder_of(&w, &site).as_deref(), Some("/Users/owner/code/site"));

    // Started by it with no folder named: its starter's.
    let helper: ThreadId = made(&w.ok(World::agent(&site), Command::ThreadCreate(in_folder("A helper", None))));
    assert_eq!(folder_of(&w, &helper).as_deref(), Some("/Users/owner/code/site"));
    // Naming its starter's own folder is the same.
    let same: ThreadId = made(&w.ok(World::agent(&site), Command::ThreadCreate(in_folder("Another helper", Some("/Users/owner/code/site")))));
    assert_eq!(folder_of(&w, &same).as_deref(), Some("/Users/owner/code/site"));
}

#[test]
fn a_thread_given_no_folder_starts_threads_with_none() {
    let mut w = World::new();
    let loose = w.thread(None, "No folder");
    assert_eq!(folder_of(&w, &loose), None);
    // Its child, naming none, has none either: the node gives it a folder
    // of its own, never its starter's.
    let child: ThreadId = made(&w.ok(World::agent(&loose), Command::ThreadCreate(in_folder("A helper", None))));
    assert_eq!(folder_of(&w, &child), None);
}

#[test]
fn a_thread_names_a_folder_only_within_a_tasks_bounds() {
    let mut w = World::new();
    let site: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_folder("The site", Some("/Users/owner/code/site")))));
    let loose = w.thread(None, "No folder");
    let before = w.store.all::<Thread>().unwrap().len();
    for (starter, path) in [(&site, "/Users/owner/.ssh"), (&site, "/etc"), (&site, "/Users/owner/code/site/../other"), (&site, "/Users/owner"), (&loose, "/Volumes/External"), (&loose, "~/.aws")] {
        let refused = w.refused(World::agent(starter), Command::ThreadCreate(in_folder("Elsewhere", Some(path))));
        assert!(matches!(refused, Rejected::Invalid { .. } | Rejected::NotAllowed { .. }), "{path}: {refused:?}");
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");
    // A project's folder, or a worktree beside it: a thread names it.
    let other: ThreadId = made(&w.ok(World::agent(&site), Command::ThreadCreate(in_folder("Elsewhere", Some("/Users/owner/code/other")))));
    assert_eq!(folder_of(&w, &other).as_deref(), Some("/Users/owner/code/other"));
    let worktree: ThreadId = made(&w.ok(World::agent(&loose), Command::ThreadCreate(in_folder("A worktree", Some("/Users/owner/code/site-wt-fix")))));
    assert_eq!(folder_of(&w, &worktree).as_deref(), Some("/Users/owner/code/site-wt-fix"));
    // The member may name any whole path.
    w.ok(w.member(), Command::ThreadCreate(in_folder("Elsewhere", Some("/Users/owner/code/other"))));
}

// --------------------------------------------- a folder already its own

fn itself(title: &str, folder: Option<&str>) -> Command {
    Command::ThreadCreate(ThreadCreate { worktree: Some(false), ..in_folder(title, folder) })
}

fn shares(w: &World, thread: &ThreadId) -> bool {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().shares_folder
}

/// Whoever starts a thread may say the folder it names is the thread's own
/// already (`worktree: false`), and the record keeps that. Left out or
/// `true`, a thread that edits gets a worktree as before, in the same
/// folder too; and nothing the thread starts takes it.
#[test]
fn a_thread_works_in_the_folder_named_for_it_only_when_told_so() {
    let mut w = World::new();
    const WT: &str = "/Users/owner/code/site-wt-fix";
    let site: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_folder("The site", Some("/Users/owner/code/site")))));
    for by in [w.member(), World::agent(&site)] {
        let own: ThreadId = made(&w.ok(by.clone(), itself("In its worktree", Some(WT))));
        assert_eq!((folder_of(&w, &own).as_deref(), shares(&w, &own)), (Some(WT), true), "{by:?}");
        for said in [None, Some(true)] {
            let other: ThreadId = made(&w.ok(by.clone(), Command::ThreadCreate(ThreadCreate { worktree: said, ..in_folder("Beside it", Some(WT)) })));
            assert_eq!((folder_of(&w, &other).as_deref(), shares(&w, &other)), (Some(WT), false), "{by:?} {said:?}");
        }
        // A helper that takes its folder from it still gets its own worktree.
        let helper: ThreadId = made(&w.ok(World::agent(&own), Command::ThreadCreate(in_folder("A helper", None))));
        assert_eq!((folder_of(&w, &helper).as_deref(), shares(&w, &helper)), (Some(WT), false), "{by:?}");
    }
}

/// Never in a folder it was not named, nor in its starter's own, however
/// that is written: two that edit would be in one folder.
#[test]
fn a_thread_never_works_in_its_starters_folder_itself() {
    let mut w = World::new();
    let site: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_folder("The site", Some("/Users/owner/code/site/")))));
    let loose = w.thread(None, "No folder");
    let before = w.store.all::<Thread>().unwrap().len();
    for (by, folder) in [
        (w.member(), None),
        (World::agent(&loose), None),
        (World::agent(&site), None),
        (World::agent(&site), Some("/Users/owner/code/site/")),
        (World::agent(&site), Some("/Users/owner/code/site")),
        (World::agent(&site), Some("/Users/owner/code/./site")),
    ] {
        let refused = w.refused(by.clone(), itself("In it", folder));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("`worktree: false`")), "{by:?} {folder:?}: {refused:?}");
    }
    // The bounds on what a thread names hold as they do without it.
    for path in ["/Users/owner/.ssh", "/etc", "/Users/owner"] {
        w.refused(World::agent(&site), itself("Elsewhere", Some(path)));
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");
}

// ------------------------------------- a starter's folder and where it runs

const MAC_REPO: &str = "/Volumes/External/pill";

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: digest(n) })))
}

/// A sandbox provider that runs threads.
fn add_sandboxes(w: &mut World) {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-cloud".into(),
            name: Some("Cloud".into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
}

/// A thread the member starts in `folder`, running directly on `node`.
fn on_machine(w: &mut World, project: Option<&ProjectId>, node: &NodeId, folder: &str) -> ThreadId {
    let mut create = new_thread(project, "On the Mac");
    create.folder = Some(folder.into());
    let t: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(format!("node:{node}").parse().unwrap()), continue_with: None }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(t.as_str()).unwrap().unwrap().turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: t.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(w.store.find::<Thread>(t.as_str()).unwrap().unwrap().node.as_ref(), Some(node));
    t
}

fn started(w: &mut World, by: &ThreadId, target: Option<ExecTarget>, folder: Option<&str>) -> ThreadId {
    let mut create = in_folder("Started", folder);
    create.target = target;
    made(&w.ok(World::agent(by), Command::ThreadCreate(create)))
}

/// A thread on the Mac starts one in a cloud sandbox, naming no folder:
/// the Mac's folder is not in the sandbox, so it takes none (and works in
/// the sandbox's seeded workspace or a folder of its own there).
#[test]
fn a_thread_started_in_a_sandbox_never_takes_its_starters_machine_folder() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    add_sandboxes(&mut w);
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    let child = started(&mut w, &starter, Some(ExecTarget::SandboxAuto), None);
    assert_eq!(folder_of(&w, &child), None);
    // Naming its starter's folder back is checked as any folder named: a
    // starter on the machine may name it (and the sandbox says it is not
    // there), never takes it unchecked.
    let named = started(&mut w, &starter, Some(ExecTarget::SandboxAuto), Some(MAC_REPO));
    assert_eq!(folder_of(&w, &named).as_deref(), Some(MAC_REPO));
}

/// Sent to a sandbox by where new runs start, or by its project's target,
/// a thread started on the Mac takes no folder of the Mac's either.
#[test]
fn a_thread_a_default_or_its_project_sends_to_a_sandbox_takes_no_machine_folder() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    add_sandboxes(&mut w);
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::SandboxAuto) }));
    let child = started(&mut w, &starter, None, None);
    let row = w.store.find::<Thread>(child.as_str()).unwrap().unwrap();
    assert_eq!((row.target, row.folder), (None, None));
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));

    let project = w.project("Launch");
    let in_project = on_machine(&mut w, Some(&project), &mac, MAC_REPO);
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let child = started(&mut w, &in_project, None, None);
    let row = w.store.find::<Thread>(child.as_str()).unwrap().unwrap();
    assert_eq!(row.project.as_ref(), Some(&project));
    assert_eq!((row.target, row.folder), (None, None));
}

/// A folder a thread names for one it starts in a sandbox is kept.
#[test]
fn a_folder_named_for_a_sandbox_thread_is_kept() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    add_sandboxes(&mut w);
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    let child = started(&mut w, &starter, Some(ExecTarget::SandboxAuto), Some("/tmp"));
    assert_eq!(folder_of(&w, &child).as_deref(), Some("/tmp"));
}

/// On its starter's machine, directly or in that machine's VM, a thread
/// takes its starter's folder as before.
#[test]
fn a_thread_on_its_starters_machine_or_its_vm_takes_its_folder() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.hub(Command::HubNodeVmReported(NodeVmReported {
        node: mac.clone(),
        report: pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: vec![] },
    }))
    .unwrap();
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    for target in [None, Some(format!("node:{mac}")), Some(format!("vm:{mac}"))] {
        let child = started(&mut w, &starter, target.as_deref().map(|t| t.parse().unwrap()), None);
        assert_eq!(folder_of(&w, &child).as_deref(), Some(MAC_REPO), "{target:?}");
    }
}

/// Sent to another machine, a thread takes none of its starter's
/// machine's folders.
#[test]
fn a_thread_on_another_machine_takes_none_of_its_starters_folder() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    let child = started(&mut w, &starter, Some(format!("node:{vps}").parse().unwrap()), None);
    assert_eq!(folder_of(&w, &child), None);
}

fn vm_on(w: &mut World, node: &NodeId) {
    w.hub(Command::HubNodeVmReported(NodeVmReported {
        node: node.clone(),
        report: pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: vec![] },
    }))
    .unwrap();
}

/// The place a paired machine runs its threads at.
fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("the machine's place").id
}

/// Sent to a place on another machine (named, or pinned by the item it
/// claims), a thread takes none of its starter's folder; at its starter's
/// machine's own place it does.
#[test]
fn a_thread_at_a_place_on_another_machine_takes_none_of_its_starters_folder() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    let at = |w: &mut World, place: PlaceId| {
        let mut create = in_folder("At a place", None);
        create.place = Some(place);
        made::<ThreadId>(&w.ok(World::agent(&starter), Command::ThreadCreate(create)))
    };
    let (vps_place, mac_place) = (place_of(&w, &vps), place_of(&w, &mac));
    let there = at(&mut w, vps_place.clone());
    assert_eq!(folder_of(&w, &there), None);
    let here = at(&mut w, mac_place);
    assert_eq!(folder_of(&w, &here).as_deref(), Some(MAC_REPO));

    // An item that runs on the other machine, claimed as the thread is
    // made: its place is pinned, and the folder stays behind.
    let mut file = item_under(&OutcomeId::parse("out_01JD00000000000000000000ZZ").unwrap(), "Build on the VPS");
    file.outcome = None;
    file.thread = Some(starter.clone());
    file.holder = Some(Holder::Agent { role: None });
    file.place = Some(vps_place.clone());
    let member = w.member();
    let item = w.file(member, file).0;
    let mut create = in_folder("Claims it", None);
    create.claim_item = Some(item);
    let claimed: ThreadId = made(&w.ok(World::agent(&starter), Command::ThreadCreate(create)));
    let row = w.store.find::<Thread>(claimed.as_str()).unwrap().unwrap();
    assert_eq!(row.pinned_place, Some(vps_place));
    assert_eq!(row.folder, None);
}

/// A starter that has not run yet is where its target says: a thread it
/// starts on another machine takes none of its folder, one on its own
/// machine does.
#[test]
fn an_unplaced_starter_is_where_its_target_says() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    let mut create = in_folder("Not run yet", Some(MAC_REPO));
    create.target = Some(format!("node:{mac}").parse().unwrap());
    let starter: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_eq!(w.store.find::<Thread>(starter.as_str()).unwrap().unwrap().node, None);
    let there = started(&mut w, &starter, Some(format!("node:{vps}").parse().unwrap()), None);
    assert_eq!(folder_of(&w, &there), None);
    let here = started(&mut w, &starter, Some(format!("node:{mac}").parse().unwrap()), None);
    assert_eq!(folder_of(&w, &here).as_deref(), Some(MAC_REPO));
}

/// A starter inside an Isolated VM starts nothing in a sandbox (One-Off
/// Role Placement: it asks its project's Hive), and names its own folder
/// back for a thread in its own VM.
#[test]
fn an_isolated_starter_names_its_folder_back_only_where_it_runs() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_on(&mut w, &mac);
    add_sandboxes(&mut w);
    let starter = on_machine(&mut w, None, &mac, MAC_REPO);
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: starter.clone(), target: Some(format!("vm:{mac}").parse().unwrap()), continue_with: None }));
    let mut across = in_folder("Across", Some(MAC_REPO));
    across.target = Some(ExecTarget::SandboxAuto);
    let refused = w.refused(World::agent(&starter), Command::ThreadCreate(across));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains(pill_proto::targets::VM_CONFINED), "{refused}");
    // In its own VM, named back or left out, it is kept.
    let named = started(&mut w, &starter, Some(format!("vm:{mac}").parse().unwrap()), Some(MAC_REPO));
    assert_eq!(folder_of(&w, &named).as_deref(), Some(MAC_REPO));
    let kept = started(&mut w, &starter, None, None);
    assert_eq!(folder_of(&w, &kept).as_deref(), Some(MAC_REPO));
}

/// A folder in a sandbox is in no other sandbox and on no machine: a
/// thread a sandbox thread starts, where its role, project or the
/// workspace says (never pinned into the starter's sandbox) or in a
/// machine's VM, takes none of it.
#[test]
fn a_sandbox_starters_folder_goes_nowhere_else() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_on(&mut w, &mac);
    add_sandboxes(&mut w);
    let mut create = in_folder("In a sandbox", Some("/workspace/site"));
    create.target = Some(ExecTarget::SandboxAuto);
    let starter: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let inherited = started(&mut w, &starter, None, None);
    let row = w.store.find::<Thread>(inherited.as_str()).unwrap().unwrap();
    assert_eq!((row.target, row.folder), (None, None));
    let in_vm = started(&mut w, &starter, Some(format!("vm:{mac}").parse().unwrap()), None);
    assert_eq!(folder_of(&w, &in_vm), None);
}

/// Review 2 `#5707` R3(d): the record holds a folder named outright to
/// what the node will: the member and the hub name any whole folder (a
/// home, a volume, a checkout) but never one that holds secrets or runs on
/// its own; a routine names only a folder a task may.
#[test]
fn the_record_holds_a_folder_named_outright_as_the_node_does() {
    let mut w = World::new();
    let before = w.store.all::<Thread>().unwrap().len();
    // The member and the hub: broad folders, yes; secrets, never.
    for path in ["~", "/Volumes/External", "/Users/owner/code/site", "/Users/owner/code/stra\u{DF}e", "~/.pill/node/threads/thr_01JD0000000000000000000002/stra\u{DF}e"] {
        w.ok(w.member(), Command::ThreadCreate(in_folder("Broad", Some(path))));
    }
    let made_so_far = w.store.all::<Thread>().unwrap().len();
    assert_eq!(made_so_far, before + 5);
    for path in ["~/.ssh", "/Users/owner/.aws/credentials", "~/Library/LaunchAgents", "/Users/owner/code/site/.git/hooks", "~/.config/systemd/user", "~/.pill/node",
        // As a drive that folds letters reads them, another thread's folder too.
        "~/.\u{17F}sh", "~/.p\u{200B}ill", "~/.p\u{200B}ill/node/threads/thr_01JD0000000000000000000002/out", "/srv/repo/.g\u{200B}it/hooks", "~/.\u{200B}/.pill/hub", "~/.s\u{200E}sh"] {
        for actor in [w.member(), Actor::Hub] {
            let refused = w.refused(actor, Command::ThreadCreate(in_folder("Secret", Some(path))));
            assert!(matches!(refused, Rejected::Invalid { .. }), "{path}: {refused:?}");
        }
    }
    // A routine that opens a thread for its turn: a task's bounds, no
    // wider. It is let make one in a folder a task may name, so each
    // refusal below is the folder's, never the routine's (Review 1 P2-5).
    let routine = running_routine(&mut w, "Nightly");
    let by_routine = || Actor::Routine { routine: routine.clone() };
    w.ok(by_routine(), Command::ThreadCreate(in_folder("The site", Some("/Users/owner/code/site"))));
    let made_so_far = made_so_far + 1;
    assert_eq!(w.store.all::<Thread>().unwrap().len(), made_so_far, "the premise: the routine makes threads");
    for path in [
        "~",
        "/Volumes/External",
        "/Users/owner",
        "/etc",
        "~/.ssh",
        "~/.config",
        "~/.codex",
        "~/.con\u{FB01}g",
        "~/.co\u{200B}dex",
        "/Volume\u{17F}/External",
        "~/.claude",
        "/Users/owner/code/site/../../owner",
        "~/.pill/node/threads/thr_01JD0000000000000000000002",
    ] {
        let refused = w.refused(by_routine(), Command::ThreadCreate(in_folder("Elsewhere", Some(path))));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{path}: {refused:?}");
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), made_so_far, "a refused thread was made");
}

/// A workspace routine that runs now, one whose turn opens a thread of its
/// own (so `thread.create` is its to send): a caller that is a routine, as
/// its run acts.
fn running_routine(w: &mut World, name: &str) -> RoutineId {
    let create = serde_json::json!({ "scope": { "kind": "workspace" }, "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up" } });
    let create: Command = serde_json::from_value(serde_json::json!({ "name": "routine.create", "args": create })).unwrap();
    let routine: RoutineId = made(&w.ok(w.member(), create));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}
