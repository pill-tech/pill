//! Threads manage their own helpers (itm_01M9FBT71B51DMVZ7Q2BDF7PQ3): a
//! Home thread, a project's Hive, a project's worker and a helper of a
//! helper each start helpers on the model, harness, effort and folder they
//! choose, hand them off, move what they answer for, and stop or settle
//! them, with no member's tag. What stays the member's: a contact's
//! conversation, sealed compartments (into, out of, and across them), the
//! project's Hive role, a reader's writes, and folders no task may name.
//!
//! Run with `cargo test -p pill-record --test helpers agent_thread_lifecycle::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::vm::*;
use pill_proto::*;

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

/// Two harnesses, a model both run with two efforts (Opus) and one only
/// the second runs (Sol).
fn models(w: &mut World) {
    w.harness("claude");
    w.harness("codex");
    for (name, harnesses, efforts) in [("Opus", vec!["claude", "codex"], vec!["high", "max"]), ("Sol", vec!["codex"], vec![])] {
        w.ok(
            w.member(),
            Command::ModelAdd(ModelAdd {
                name: name.into(),
                names: ModelNames {
                    harnesses: harnesses.into_iter().map(|h| HarnessName { harness: h.into(), name: name.to_lowercase() }).collect(),
                    providers: Vec::new(),
                },
                efforts: efforts.into_iter().map(Into::into).collect(),
                accounts: Vec::new(),
            }),
        );
    }
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

fn helper(project: Option<&ProjectId>, title: &str) -> Command {
    Command::ThreadCreate(new_thread(project, title))
}

fn helper_in(project: Option<&ProjectId>, folder: &str) -> Command {
    let mut new = new_thread(project, "A helper in a folder");
    new.folder = Some(folder.into());
    Command::ThreadCreate(new)
}

fn handoff(thread: &ThreadId, model: Option<&str>, harness: Option<&str>, effort: Option<&str>) -> Command {
    Command::ThreadHandoff(ThreadHandoff { thread: thread.clone(), model: model.map(Into::into), harness: harness.map(Into::into), effort: effort.map(Into::into), place: None, source: None, speed: None })
}

fn move_to(thread: &ThreadId, project: Option<&ProjectId>) -> Command {
    Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() })
}

fn archive(thread: &ThreadId) -> Command {
    Command::ThreadArchive(OnThread { thread: thread.clone() })
}

fn interrupt(thread: &ThreadId) -> Command {
    Command::ThreadInterrupt(OnThread { thread: thread.clone() })
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn steer(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSteer(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn runs_on(w: &World, thread: &ThreadId) -> (Option<String>, Option<String>, Option<String>) {
    let t = row(w, thread);
    (t.model, t.harness, t.effort)
}

fn some(model: &str, harness: &str, effort: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    (Some(model.into()), Some(harness.into()), effort.map(Into::into))
}

/// A Home thread, a project's Hive, a project's worker and a helper of a
/// helper start helpers on what they choose, and hand off themselves and
/// the helpers they started, at any depth: model, harness and effort.
#[test]
fn every_kind_of_thread_hands_off_itself_and_the_helpers_it_started() {
    let mut w = World::new();
    models(&mut w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Draft the release");
    let sibling = w.thread(Some(&launch), "Check the quotes");
    let home = w.thread(None, "Errands");

    // A worker's helper, and that helper's own.
    let child: ThreadId = made(&w.ok(World::agent(&worker), helper(Some(&launch), "A helper")));
    let grandchild: ThreadId = made(&w.ok(World::agent(&child), helper(Some(&launch), "A helper's helper")));

    // The worker hands off its grandchild: model, harness and effort.
    w.ok(World::agent(&worker), handoff(&grandchild, Some("Opus"), Some("claude"), Some("high")));
    assert_eq!(runs_on(&w, &grandchild), some("Opus", "claude", Some("high")));
    assert!(row(&w, &grandchild).chosen);
    // The grandchild hands itself off to another effort; its parent moves
    // it to another harness before it has run.
    w.ok(World::agent(&grandchild), handoff(&grandchild, None, None, Some("max")));
    assert_eq!(runs_on(&w, &grandchild), some("Opus", "claude", Some("max")));
    w.ok(World::agent(&child), handoff(&grandchild, None, Some("codex"), None));
    assert_eq!(runs_on(&w, &grandchild), some("Opus", "codex", Some("max")));
    // A Home thread hands itself off; the Hive any thread of its project.
    w.ok(World::agent(&home), handoff(&home, Some("Sol"), None, None));
    assert_eq!(runs_on(&w, &home), (Some("Sol".into()), Some("codex".into()), None));
    w.ok(World::agent(&hive), handoff(&sibling, Some("Opus"), Some("claude"), Some("high")));
    assert_eq!(runs_on(&w, &sibling), some("Opus", "claude", Some("high")));

    // Still checked as a member's choice is: an effort the model offers, a
    // harness that runs it.
    let refused = w.refused(World::agent(&worker), handoff(&grandchild, None, None, Some("ultra")));
    assert!(refused.to_string().contains("offers no effort `ultra`"), "{refused}");
    let refused = w.refused(World::agent(&worker), handoff(&child, Some("Sol"), Some("claude"), None));
    assert!(matches!(refused, Rejected::HarnessNeeded { .. } | Rejected::Invalid { .. }), "{refused:?}");

    // A thread that did not start it hands off none of it: a sibling, a
    // helper its parent, a Home thread a project's.
    for (who, by, of) in [("a sibling", &sibling, &child), ("a helper its parent", &child, &worker), ("a Home thread", &home, &worker), ("a worker its Hive", &worker, &hive)] {
        let refused = w.refused(World::agent(by), handoff(of, None, None, Some("high")));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}: {refused:?}");
    }
    assert_eq!(runs_on(&w, &grandchild), some("Opus", "codex", Some("max")), "nothing moved");

    // A routine's run or a caller from outside is never a thread: it hands
    // off nothing.
    let refused = w.refused(Actor::Outside { name: "A script".into() }, handoff(&worker, None, None, Some("high")));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
}

/// A Home thread and a project's Hive move threads they answer for into
/// open projects; a project's worker keeps its threads in its project.
/// Nothing moves into or out of a sealed compartment but by the member.
#[test]
fn threads_move_what_they_answer_for_between_open_projects() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Taxes");
    let hive = w.hive(&launch);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let other_hive = w.project_role(&other, ProjectRole::Hive);
    let worker = w.thread(Some(&launch), "Draft the release");

    // A Home thread moves itself into a project: it is with that project's
    // Hive there.
    let loose = w.thread(None, "A loose question");
    w.ok(World::agent(&loose), move_to(&loose, Some(&launch)));
    assert_eq!((row(&w, &loose).project, row(&w, &loose).role), (Some(launch.clone()), Some(hive_role.clone())));
    // A Home thread moves a helper it started.
    let home = w.thread(None, "Errands");
    let errand: ThreadId = made(&w.ok(World::agent(&home), helper(None, "An errand")));
    w.ok(World::agent(&home), move_to(&errand, Some(&launch)));
    assert_eq!(row(&w, &errand).project, Some(launch.clone()));
    // A Home thread moves a thread it sees (`run::manages`) between open
    // projects, and back Home: a discussion moved is with the Hive of the
    // project it comes to.
    let talk = w.discussion(&launch, "A side talk");
    w.ok(World::agent(&home), move_to(&talk, Some(&other)));
    assert_eq!((row(&w, &talk).project, row(&w, &talk).role), (Some(other.clone()), Some(other_hive)));
    w.ok(World::agent(&home), move_to(&talk, None));
    assert_eq!((row(&w, &talk).project, row(&w, &talk).role), (None, None));
    let stranger = w.thread(None, "A stranger");
    w.ok(World::agent(&home), move_to(&stranger, Some(&launch)));
    assert_eq!(row(&w, &stranger).project, Some(launch.clone()));

    // A project's Hive moves no thread out to Home, itself least of all
    // (there a thread outside projects manages any thread it sees), nor a
    // discussion into another project where it would be with that
    // project's Hive (#6930 Note 2): refused as not allowed, unmoved.
    let back = w.discussion(&launch, "Another talk");
    for (what, thread, to) in [("itself Home", &hive, None), ("a discussion Home", &back, None), ("a discussion elsewhere", &back, Some(&other))] {
        let refused = w.refused(World::agent(&hive), move_to(thread, to));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
        assert_eq!(row(&w, thread).project, Some(launch.clone()), "{what}");
    }
    // Nor does a discussion with Hive take itself Home.
    let refused = w.refused(World::agent(&back), move_to(&back, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(row(&w, &back).project, Some(launch.clone()));

    // A worker takes no thread out of its project, itself or its helper,
    // nor into one where it would be with that project's Hive.
    let mine: ThreadId = made(&w.ok(World::agent(&worker), helper(Some(&launch), "A helper")));
    for (what, thread, to) in [("its helper Home", &mine, None), ("itself Home", &worker, None), ("its helper elsewhere", &mine, Some(&other))] {
        let refused = w.refused(World::agent(&worker), move_to(thread, to));
        assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::Conflict { .. }), "{what}: {refused:?}");
        assert_eq!(row(&w, thread).project, Some(launch.clone()), "{what}");
    }
    let refused = w.refused(World::agent(&worker), move_to(&mine, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");

    // A thread it does not answer for is not a worker's to move.
    let refused = w.refused(World::agent(&worker), move_to(&stranger, Some(&other)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(row(&w, &stranger).project, Some(launch.clone()));

    // Sealed: nothing moves in, nothing moves out, whoever asks.
    let vault = sealed_project(&mut w, "Client A");
    let drifter = w.thread(None, "A drifter");
    // A sealed project the mover is outside reads, word for word, as a
    // project that is not there.
    let nowhere = ProjectId::parse("prj_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let none = w.refused(World::agent(&drifter), move_to(&drifter, Some(&nowhere)));
    assert_eq!(none, Rejected::NotFound { row: RowRef::new(RowKind::Project, nowhere.as_str()) }, "the premise: {none:?}");
    let refused = w.refused(World::agent(&drifter), move_to(&drifter, Some(&vault)));
    assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Project, vault.as_str()) }, "{refused:?}");
    assert_eq!(row(&w, &drifter).project, None);
    let vault_hive = w.hive(&vault);
    let secret = w.discussion(&vault, "The ledger");
    // Home is the member's to move it to; an open project is not there at
    // all for sealed work (strict two-way walls, `#7457` Lead 3).
    for to in [None, Some(&launch)] {
        for by in [&vault_hive, &secret] {
            let refused = w.refused(World::agent(by), move_to(&secret, to));
            match to {
                None => assert!(matches!(refused, Rejected::MembersOnly { .. }), "{to:?}: {refused:?}"),
                Some(open) => assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == open.as_str()), "{to:?}: {refused:?}"),
            }
        }
    }
    assert_eq!(row(&w, &secret).project, Some(vault.clone()));
    // The member still moves anything.
    w.ok(w.member(), move_to(&drifter, Some(&vault)));
}

/// A thread names its helper's folder within the bounds a task's paths
/// keep: a project's or a worktree's folder, its own folder in Pill's
/// state; never a whole volume, home or system folder, one holding keys or
/// logins, or another thread's own folder.
#[test]
fn a_thread_names_a_helpers_folder_within_a_tasks_bounds() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let home = w.thread(None, "Errands");
    let worker = w.thread(Some(&launch), "Draft the release");
    let hive = w.hive(&launch);

    let by_home: ThreadId = made(&w.ok(World::agent(&home), helper_in(None, "/Volumes/External/pill-wt-test")));
    assert_eq!(row(&w, &by_home).folder.as_deref(), Some("/Volumes/External/pill-wt-test"));
    let by_worker: ThreadId = made(&w.ok(World::agent(&worker), helper_in(Some(&launch), "~/src/site")));
    assert_eq!(row(&w, &by_worker).folder.as_deref(), Some("~/src/site"));
    let by_hive: ThreadId = made(&w.ok(World::agent(&hive), helper_in(Some(&launch), "/srv/launch/repo")));
    assert_eq!(row(&w, &by_hive).folder.as_deref(), Some("/srv/launch/repo"));
    // A helper of a helper names its own, and one with none takes its
    // starter's.
    let deeper: ThreadId = made(&w.ok(World::agent(&by_worker), helper_in(Some(&launch), "/Volumes/External/pill-wt-deeper")));
    assert_eq!(row(&w, &deeper).folder.as_deref(), Some("/Volumes/External/pill-wt-deeper"));
    let inherits: ThreadId = made(&w.ok(World::agent(&deeper), helper(Some(&launch), "Inherits")));
    assert_eq!(row(&w, &inherits).folder.as_deref(), Some("/Volumes/External/pill-wt-deeper"));
    // Its own folder in Pill's state is its own to name.
    let own = format!("~/.pill/node/threads/{home}");
    let in_own: ThreadId = made(&w.ok(World::agent(&home), helper_in(None, &own)));
    assert_eq!(row(&w, &in_own).folder.as_deref(), Some(own.as_str()));

    let before = w.store.all::<Thread>().unwrap().len();
    let others = format!("~/.pill/node/threads/{worker}");
    let homes = format!("~/.pill/node/threads/{home}");
    for (starter, project, path) in [
        (&home, None, "~/.ssh"),
        (&home, None, "/Users/owner/.aws"),
        (&home, None, "~/.gnupg"),
        (&home, None, "~/.pill"),
        (&home, None, others.as_str()),
        (&home, None, "/Volumes/External"),
        (&home, None, "/"),
        (&home, None, "~"),
        (&home, None, "/etc"),
        (&home, None, "/Users/owner"),
        (&home, None, "/Users/owner/code/site/../../.ssh"),
        (&worker, Some(&launch), "~/.ssh"),
        (&worker, Some(&launch), "/Volumes/External"),
        (&worker, Some(&launch), homes.as_str()),
        (&by_worker, Some(&launch), "~/.config/gh"),
    ] {
        let refused = w.refused(World::agent(starter), helper_in(project, path));
        assert!(matches!(refused, Rejected::Invalid { .. } | Rejected::NotAllowed { .. }), "{path}: {refused:?}");
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");
}

/// The project's Hive role is the Hive's alone to start a thread in, and a
/// thread whose role only reads starts none that writes.
#[test]
fn a_thread_starts_no_helper_that_may_do_more_than_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread(Some(&launch), "Draft the release");
    let reader_role = w.role("Reviewer", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.reads_only = true;
    });
    let reader = w.thread_in(&launch, &reader_role, "Review the release");

    let in_role = |role: &RoleId| {
        let mut new = new_thread(Some(&launch), "A helper");
        new.role = Some(role.clone());
        Command::ThreadCreate(new)
    };
    let before = w.store.all::<Thread>().unwrap().len();
    let refused = w.refused(World::agent(&worker), in_role(&hive_role));
    assert!(matches!(&refused, Rejected::RoleMayNot { .. }) && refused.to_string().contains("is the project's Hive"), "{refused:?}");
    let refused = w.refused(World::agent(&reader), in_role(&workhorse));
    assert!(matches!(&refused, Rejected::RoleMayNot { .. }) && refused.to_string().contains("only reads, so it starts threads only in a role that only reads"), "{refused:?}");
    let refused = w.refused(World::agent(&reader), in_role(&hive_role));
    assert!(matches!(&refused, Rejected::RoleMayNot { .. }), "{refused:?}");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");

    // In its own role: a reader's helper reads, a worker's works.
    let reads: ThreadId = made(&w.ok(World::agent(&reader), helper(Some(&launch), "A reading helper")));
    assert_eq!(row(&w, &reads).role, Some(reader_role.clone()));
    let works: ThreadId = made(&w.ok(World::agent(&worker), helper(Some(&launch), "A working helper")));
    assert_eq!(row(&w, &works).role, Some(workhorse.clone()));
    // The Hive starts a thread in any role of its project.
    w.ok(World::agent(&hive), in_role(&hive_role));
    w.ok(World::agent(&hive), in_role(&reader_role));
}

/// A worker stops and settles itself and the helpers it started, at any
/// depth, never its project's Hive, a sibling or a thread elsewhere; the
/// Hive and Home threads as before. No thread reaches a sealed thread it
/// does not see: refused as no thread at all.
#[test]
fn a_worker_stops_and_settles_only_its_own_and_nothing_crosses_a_seal() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Draft the release");
    let sibling = w.thread(Some(&launch), "Check the quotes");
    let home = w.thread(None, "Errands");
    let child: ThreadId = made(&w.ok(World::agent(&worker), helper(Some(&launch), "A helper")));
    let grandchild: ThreadId = made(&w.ok(World::agent(&child), helper(Some(&launch), "A helper's helper")));

    // Its own, at any depth: told, stopped (nothing runs: skipped) and settled.
    w.ok(World::agent(&worker), send(&grandchild, "Carry on with the notes"));
    w.ok(World::agent(&worker), interrupt(&grandchild));
    w.ok(World::agent(&worker), archive(&grandchild));
    assert_eq!(row(&w, &grandchild).state, ThreadState::Archived);
    w.ok(World::agent(&child), archive(&child));
    assert_eq!(row(&w, &child).state, ThreadState::Archived);

    // Not its Hive, a sibling, or a Home thread.
    for (who, of) in [("its Hive", &hive), ("a sibling", &sibling), ("a Home thread", &home)] {
        for command in [interrupt(of), archive(of)] {
            let refused = w.refused(World::agent(&worker), command);
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}: {refused:?}");
        }
        assert_ne!(row(&w, of).state, ThreadState::Archived, "{who}");
    }
    // A helper not its parent.
    let other_child: ThreadId = made(&w.ok(World::agent(&sibling), helper(Some(&launch), "Another helper")));
    let refused = w.refused(World::agent(&other_child), archive(&sibling));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    // The Hive settles any thread of its project; a worker still tells a
    // sibling something.
    w.ok(World::agent(&worker), send(&sibling, "The quotes are in the doc"));
    w.ok(World::agent(&hive), archive(&other_child));

    // Sealed: a thread outside the compartment sends, steers, stops and
    // settles none of its threads, as if there were none.
    let vault = sealed_project(&mut w, "Client A");
    let secret = w.thread(Some(&vault), "The ledger");
    for by in [&home, &worker, &hive] {
        for command in [send(&secret, "hello"), steer(&secret, "hello"), interrupt(&secret), archive(&secret)] {
            let name = command.name();
            let refused = w.refused(World::agent(by), command);
            assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Thread, secret.as_str()) }, "{name}");
        }
    }
    assert!(row(&w, &secret).queued.is_empty() && row(&w, &secret).state != ThreadState::Archived);
    // Inside the compartment, its Hive still reaches it.
    let vault_hive = w.hive(&vault);
    w.ok(World::agent(&vault_hive), send(&secret, "hello from inside"));
    w.ok(World::agent(&vault_hive), archive(&secret));
}

/// A contact's conversation is the member's: no agent chooses its model,
/// harness or effort or moves it, and it names no folder, chooses no
/// model and moves nothing itself.
#[test]
fn a_contacts_conversation_stays_the_members() {
    let mut w = World::new();
    models(&mut w);
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner_phone = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner_phone), ..ChannelAdd::default() }));
    let place = w.place("Guests", 4);
    let maya = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya.clone(), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == maya.address).unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(&w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya, "are you there?", 2)));
    }
    let theirs = conversation(&w).expect("Maya's conversation").id;
    let owners = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    let launch = w.project("Spring launch");
    let before = runs_on(&w, &theirs);

    // No agent chooses what it runs on: the owner's own assistant is
    // told it is the member's; the conversation itself is stopped by the
    // store's guard before the command's own checks, or by them.
    for command in [handoff(&theirs, Some("Opus"), Some("claude"), None), handoff(&theirs, None, Some("codex"), None), handoff(&theirs, None, None, Some("high"))] {
        // The owner's assistant sees the conversation but did not start
        // it: not its to hand off, whatever it names.
        let refused = w.refused(World::agent(&owners), command.clone());
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
        let refused = w.refused(World::agent(&theirs), command);
        assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. }), "{refused:?}");
    }
    // R2-3: nor re-pins it to a source by a handoff naming the source
    // alone (a pay-per-use API provider is the owner's to spend): refused
    // as a choice, before the source is ever weighed.
    let repin = Command::ThreadHandoff(ThreadHandoff { thread: theirs.clone(), model: None, harness: None, place: None, effort: None, speed: None, source: Some("api:Router".into()) });
    let refused = w.refused(World::agent(&theirs), repin.clone());
    assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&owners), repin);
    assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::MembersOnly { .. }), "{refused:?}");
    assert_eq!(row(&w, &theirs).source, None);
    assert_eq!(runs_on(&w, &theirs), before);
    // Nor moves it, nor does it move itself.
    for by in [&owners, &theirs] {
        for to in [Some(&launch), None] {
            let refused = w.refused(World::agent(by), move_to(&theirs, to));
            assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. }), "{by} {to:?}: {refused:?}");
        }
    }
    assert_eq!(row(&w, &theirs).project, None);
    // It starts nothing in a folder of its own, nor on a model it may not
    // choose (a trusted contact names one the workspace has on: this one
    // serves no account, so it is off).
    let before = w.store.all::<Thread>().unwrap().len();
    for command in [helper_in(None, "/Volumes/External/pill-wt-test"), Command::ThreadCreate({
        let mut new = new_thread(None, "A helper");
        new.model = Some("Opus".into());
        new.harness = Some("claude".into());
        new
    })] {
        let refused = w.refused(World::agent(&theirs), command);
        assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::MembersOnly { .. } | Rejected::Invalid { .. }), "{refused:?}");
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");
}

/// `#6794` P1-1: a thread that runs isolated (an Isolated VM, a sandbox)
/// names no folder but its own for a thread it starts: the node shares a
/// thread's folder into its VM to write, so any other folder would reach
/// the machine from inside it. So does any thread under it, which runs
/// isolated too. A thread on the machine names one as a task may, kept as
/// it was checked (`#6794` minor: the normal path, not the words).
#[test]
fn an_isolated_thread_names_no_folder_but_its_own() {
    let mut w = World::new();
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    w.hub(Command::HubNodeVmReported(NodeVmReported {
        node: mac.clone(),
        report: VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() },
    }))
    .unwrap();
    let home = w.thread(None, "Errands");
    let vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    let mut boxed = new_thread(None, "In a VM");
    boxed.target = Some(vm);
    boxed.folder = Some(" /Users/owner/code//site/./ ".into());
    // Its starter runs on the machine: it names a folder a task may, kept
    // as checked.
    let boxed: ThreadId = made(&w.ok(World::agent(&home), Command::ThreadCreate(boxed)));
    assert_eq!(row(&w, &boxed).folder.as_deref(), Some("/Users/owner/code/site"));
    let under: ThreadId = made(&w.ok(World::agent(&boxed), helper(None, "Under it")));
    assert_eq!(row(&w, &under).folder.as_deref(), Some("/Users/owner/code/site"), "its own folder, named by leaving it out");
    w.ok(World::agent(&boxed), helper_in(None, "/Users/owner/code/site"));
    let before = w.store.all::<Thread>().unwrap().len();
    for by in [&boxed, &under] {
        for folder in ["/Users/owner/Library/LaunchAgents", "/Users/owner/code/other", "/Users/owner/code/site/tests", "/Users/owner/.local/bin", "/Users/owner/code/site/.git/hooks"] {
            let refused = w.refused(World::agent(by), helper_in(None, folder));
            assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("isolated"), "{folder}: {refused:?}");
        }
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");
}

/// `#6794` P2-4: a project's Hive stops and settles its own project's
/// threads and its own line, never another project's thread or a Home
/// thread; a Home thread any it sees.
#[test]
fn a_hive_stops_and_settles_only_its_own_projects_threads() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hiring = w.project("Hiring");
    let hive = w.hive(&launch);
    let peer = w.thread(Some(&launch), "The charts");
    let theirs = w.thread(Some(&hiring), "The job post");
    let home = w.thread(None, "Errands");
    for (who, of) in [("another project's thread", &theirs), ("a Home thread", &home)] {
        for command in [interrupt(of), archive(of)] {
            let refused = w.refused(World::agent(&hive), command);
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}: {refused:?}");
        }
        assert_ne!(row(&w, of).state, ThreadState::Archived, "{who}");
    }
    w.ok(World::agent(&hive), interrupt(&peer));
    w.ok(World::agent(&hive), archive(&peer));
    assert_eq!(row(&w, &peer).state, ThreadState::Archived);
    // A Home thread stops and settles a thread it sees, as before.
    w.ok(World::agent(&home), archive(&theirs));
    assert_eq!(row(&w, &theirs).state, ThreadState::Archived);
}

/// `#6794` P2-5: a project's worker moves a thread only into its own
/// project, whatever its role: one in a workspace role (which a project
/// role's conflict does not stop) takes neither itself nor its helper into
/// another project.
#[test]
fn a_worker_in_a_workspace_role_moves_nothing_into_another_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    let general = w.role("Generalist", |_| {});
    let worker = w.thread_in(&launch, &general, "Draft the release");
    let mine: ThreadId = made(&w.ok(World::agent(&worker), helper(Some(&launch), "A helper")));
    assert_eq!(row(&w, &mine).role, Some(general.clone()));
    for (what, thread) in [("itself", &worker), ("its helper", &mine)] {
        for to in [Some(&taxes), None] {
            let refused = w.refused(World::agent(&worker), move_to(thread, to));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what} to {to:?}: {refused:?}");
            assert_eq!(row(&w, thread).project, Some(launch.clone()), "{what}");
        }
    }
    // The member still moves it.
    w.ok(w.member(), move_to(&mine, Some(&taxes)));
    assert_eq!(row(&w, &mine).project, Some(taxes));
}

/// `#6794` P2-8: a project's Hive whose role only reads starts only
/// threads that only read, as any reading thread does; the Hive shortcut
/// (any role of its project) is for a Hive that writes.
#[test]
fn a_hive_that_only_reads_starts_no_thread_that_writes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let reader_role = w.role("Reviewer", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.reads_only = true;
    });
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": hive_role, "reads_only": true })).unwrap()));
    let in_role = |role: Option<&RoleId>| {
        let mut new = new_thread(Some(&launch), "A helper");
        new.role = role.cloned();
        Command::ThreadCreate(new)
    };
    let before = w.store.all::<Thread>().unwrap().len();
    // Named or left out (the project's Workhorse role, for a Hive).
    for role in [Some(&workhorse), None] {
        let refused = w.refused(World::agent(&hive), in_role(role));
        assert!(matches!(&refused, Rejected::RoleMayNot { .. }) && refused.to_string().contains("only reads"), "{role:?}: {refused:?}");
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");
    let reads: ThreadId = made(&w.ok(World::agent(&hive), in_role(Some(&reader_role))));
    assert_eq!(row(&w, &reads).role, Some(reader_role));
}

/// `#6794` P2-2: who may choose what a thread runs on is told before
/// whether it is a contact's: a thread of work naming a contact's
/// conversation it is held from is told exactly what an id that names no
/// thread is told.
#[test]
fn a_handoff_tells_nothing_of_a_held_conversation() {
    let mut w = World::new();
    models(&mut w);
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Draft the release");
    let home = w.thread(None, "Errands");
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let theirs = contact_conversation(&mut w);
    for by in [&worker, &home] {
        let none = w.refused(World::agent(by), handoff(&ghost, None, None, Some("high")));
        assert_eq!(none, Rejected::not_found(RowRef::new(RowKind::Thread, ghost.as_str())), "the premise");
        let refused = w.refused(World::agent(by), handoff(&theirs, None, None, Some("high")));
        assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, theirs.as_str())), "{by}");
    }
}

/// A contact's conversation, opened as a channel opens one.
fn contact_conversation(w: &mut World) -> ThreadId {
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner_phone = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner_phone), ..ChannelAdd::default() }));
    let place = w.place("Guests", 4);
    let maya = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya.clone(), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == maya.address).unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya, "are you there?", 2)));
    }
    conversation(w).expect("Maya's conversation").id
}

/// A project thread in `role` that `by` starts.
fn started_by(w: &mut World, by: &ThreadId, project: &ProjectId, role: &RoleId, title: &str) -> ThreadId {
    let mut thread = new_thread(Some(project), title);
    thread.role = Some(role.clone());
    made(&w.ok(World::agent(by), Command::ThreadCreate(thread)))
}

/// An ask raised in `thread`'s name, as a thread would raise it.
fn ask_for(thread: &ThreadId) -> Command {
    let mut part: NewPart = serde_json::from_value(PartKind::Text.example()).expect("an example is a part");
    part.id = Some("p1".into());
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Which venue?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: Brief { context: "The charts need a venue to print for; pick one so the run can go ahead.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// An open ask in `thread`'s name, raised by the member.
fn peers_ask(w: &mut World, thread: &ThreadId) -> AskId {
    made(&w.ok(w.member(), ask_for(thread)))
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() })
}

/// Review 2 P2-B (`#6891`): a project's Hive whose role only reads (the
/// hub seats it as a worker) is held as a worker in the record too: it
/// stops, settles, hands off, compacts and steers none of its project's
/// threads but its own line, moves none into another project, and raises
/// or withdraws no ask in another thread's name. Once its role writes
/// again, it does as its project's Hive.
#[test]
fn a_hive_that_only_reads_manages_only_its_own_line() {
    let mut w = World::new();
    models(&mut w);
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    let hive = w.hive(&launch);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    // Threads another of the project's discussions started: the Hive under
    // test is not their starter (`World::thread_in` starts them as the
    // first discussion, which would answer for them as their starter).
    let planning = w.discussion(&launch, "Planning");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let peer = started_by(&mut w, &planning, &launch, &workhorse, "The charts");
    let general = w.role("Generalist", |_| {});
    let roving = started_by(&mut w, &planning, &launch, &general, "Roving errands");
    let reads_only = |on: bool| Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": hive_role, "reads_only": on })).unwrap());
    w.ok(w.member(), reads_only(true));
    // The store's own reading of the rule (`SqliteStore::thread_answers_for`,
    // what the hub's `consult.cancel` asks): the reading Hive answers for
    // itself and no peer; the discussion that started the peer (its origin,
    // no helper link) answers for it.
    let answers = |w: &World, by: &ThreadId, of: &ThreadId| w.store.thread_answers_for(by, &row(w, of)).unwrap();
    assert!(answers(&w, &hive, &hive) && !answers(&w, &hive, &peer) && !answers(&w, &hive, &roving));
    assert!(answers(&w, &planning, &peer) && answers(&w, &planning, &roving), "its starter, with no parent named");
    assert!(!answers(&w, &peer, &planning) && !answers(&w, &peer, &roving), "never upwards, nor a sibling");

    let before = row(&w, &peer);
    let compact = Command::ThreadCompact(ThreadCompact { thread: peer.clone(), handoff: None });
    for (what, command) in [
        ("thread.interrupt", interrupt(&peer)),
        ("thread.archive", archive(&peer)),
        ("thread.handoff", handoff(&peer, None, None, Some("high"))),
        ("thread.compact", compact.clone()),
        ("thread.steer", steer(&peer, "Do this instead")),
        ("thread.move", move_to(&peer, Some(&taxes))),
        ("thread.move, workspace role", move_to(&roving, Some(&taxes))),
    ] {
        let refused = w.refused(World::agent(&hive), command);
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
    }
    let after = row(&w, &peer);
    assert_eq!((after.state, after.effort.clone(), after.project.clone()), (before.state, before.effort.clone(), before.project.clone()), "nothing of it changed");
    assert_eq!(row(&w, &roving).project, Some(launch.clone()));
    // Nor does it take itself into another project.
    let refused = w.refused(World::agent(&hive), move_to(&hive, Some(&taxes)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(row(&w, &hive).project, Some(launch.clone()));
    // It still tells a thread of its project something.
    w.ok(World::agent(&hive), send(&peer, "The charts are due"));
    // Nor does it raise an ask in another thread's name, or withdraw one
    // (`registry::thread_answers_for`, Review 2 P2-B).
    let theirs = peers_ask(&mut w, &peer);
    let refused = w.refused(World::agent(&hive), ask_for(&peer));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "ask.raise for a peer: {refused:?}");
    let refused = w.refused(World::agent(&hive), withdraw(&theirs));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "ask.withdraw of a peer's: {refused:?}");
    assert_eq!(w.ask(&theirs).state, AskState::Open);

    // Writing again, it is its project's Hive: it settles any of them.
    w.ok(w.member(), reads_only(false));
    assert!(answers(&w, &hive, &peer) && answers(&w, &hive, &roving), "a Hive that writes answers for its project's threads");
    w.ok(World::agent(&hive), withdraw(&theirs));
    assert_ne!(w.ask(&theirs).state, AskState::Open);
    w.ok(World::agent(&hive), interrupt(&peer));
    w.ok(World::agent(&hive), archive(&peer));
    assert_eq!(row(&w, &peer).state, ThreadState::Archived);
}

/// What a refusal says, with `id` written as a placeholder: two refusals
/// that differ only in the id they name read alike.
fn said(refused: &Rejected, id: &str) -> String {
    format!("{refused} {}", serde_json::to_string(refused).unwrap()).replace(id, "ID")
}

/// Review 2 `#5707` R2: `thread.handoff` tells nothing of a thread the
/// caller may not see. A routine (or anything but the member, the hub or a
/// thread) is refused before any id is looked up; a contact's conversation
/// choosing a model, a project's worker and a caller whose own row is gone
/// are told of a sealed, held or archived thread exactly what they are
/// told of an id that names none.
#[test]
fn a_handoff_tells_nothing_of_a_thread_its_caller_does_not_see() {
    let mut w = World::new();
    models(&mut w);
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Draft the release");
    let open = w.thread(Some(&launch), "Check the quotes");
    let vault = sealed_project(&mut w, "Client A");
    let secret = w.discussion(&vault, "The ledger");
    let settled = w.discussion(&vault, "Last year's ledger");
    w.ok(w.member(), archive(&settled));
    let theirs = contact_conversation(&mut w);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant");
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let gone = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZD").unwrap();

    // A routine is refused before anything is looked up, there or not:
    // told of each what it is told of an id that names none.
    let routine = running_routine(&mut w, "Nightly");
    let none = w.refused(Actor::Routine { routine: routine.clone() }, handoff(&ghost, None, None, Some("high")));
    assert!(!matches!(&none, Rejected::NotFound { .. }), "the premise: a routine is refused before the lookup: {none:?}");
    for thread in [&open, &secret, &settled] {
        let refused = w.refused(Actor::Routine { routine: routine.clone() }, handoff(thread, None, None, Some("high")));
        assert_eq!(said(&refused, thread.as_str()), said(&none, ghost.as_str()), "{thread}");
    }
    // A caller from outside reaches `thread.handoff` itself (nothing
    // before it refuses one): refused there before the lookup, the same
    // for a thread that is there, sealed or not, as for none.
    let outside = || Actor::Outside { name: "A script".into() };
    let none = w.refused(outside(), handoff(&ghost, None, None, Some("high")));
    assert_eq!(none, Rejected::MembersOnly { command: "thread.handoff".into() }, "the premise: refused before the lookup");
    for thread in [&open, &secret, &settled, &mine] {
        let refused = w.refused(outside(), handoff(thread, None, None, Some("high")));
        assert_eq!(refused, none, "a caller from outside may tell {thread} is there");
    }

    let cases: [(&str, &ThreadId, Vec<&ThreadId>); 3] = [
        ("a contact's conversation", &theirs, vec![&secret, &settled, &mine, &open]),
        ("a worker", &worker, vec![&secret, &settled, &mine, &theirs]),
        ("a gone caller", &gone, vec![&secret, &open, &worker]),
    ];
    for (who, by, targets) in cases {
        for (model, effort) in [(Some("Opus"), None), (None, Some("high"))] {
            // Whatever it is told of an id that names no thread (no thread
            // at all, or refused before any is looked up), it is told of
            // each of these.
            let none = w.refused(World::agent(by), handoff(&ghost, model, None, effort));
            for target in &targets {
                let refused = w.refused(World::agent(by), handoff(target, model, None, effort));
                assert_eq!(said(&refused, target.as_str()), said(&none, ghost.as_str()), "{who} may tell {target} is there");
            }
        }
    }
    // A contact's conversation still chooses nothing for itself.
    let before = runs_on(&w, &theirs);
    let refused = w.refused(World::agent(&theirs), handoff(&theirs, None, None, Some("high")));
    assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(runs_on(&w, &theirs), before, "what it runs on is the member's");
}

/// Review 2 `#5707` R2: `thread.move` tells nothing of a thread the mover
/// may not see (sealed, held by the assistant, archived behind a seal),
/// nor of a sealed project it would move one into: each reads, word for
/// word, as an id that names none.
#[test]
fn a_move_tells_nothing_of_a_thread_or_project_its_caller_does_not_see() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Draft the release");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Errands");
    let vault = sealed_project(&mut w, "Client A");
    let secret = w.discussion(&vault, "The ledger");
    let settled = w.discussion(&vault, "Last year's ledger");
    w.ok(w.member(), archive(&settled));
    let theirs = contact_conversation(&mut w);
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let nowhere = ProjectId::parse("prj_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    for (who, by) in [("Home", &home), ("Hive", &hive), ("a worker", &worker)] {
        for to in [Some(&launch), None] {
            let none = w.refused(World::agent(by), move_to(&ghost, to));
            assert_eq!(none, Rejected::not_found(RowRef::new(RowKind::Thread, ghost.as_str())), "the premise ({who})");
            for target in [&secret, &settled, &theirs] {
                let refused = w.refused(World::agent(by), move_to(target, to));
                assert_eq!(said(&refused, target.as_str()), said(&none, ghost.as_str()), "{who} may tell {target} is there");
            }
        }
    }
    // A sealed destination reads as a missing one, to Home, to a Hive and
    // to a worker moving a thread it answers for.
    let errand: ThreadId = made(&w.ok(World::agent(&home), helper(None, "An errand")));
    let helper_of_worker: ThreadId = made(&w.ok(World::agent(&worker), helper(Some(&launch), "A helper")));
    for (who, by, thread) in [("Home", &home, &errand), ("Hive", &hive, &worker), ("a worker", &worker, &helper_of_worker)] {
        let none = w.refused(World::agent(by), move_to(thread, Some(&nowhere)));
        assert_eq!(none, Rejected::NotFound { row: RowRef::new(RowKind::Project, nowhere.as_str()) }, "the premise ({who})");
        let refused = w.refused(World::agent(by), move_to(thread, Some(&vault)));
        assert_eq!(said(&refused, vault.as_str()), said(&none, nowhere.as_str()), "{who} may tell the sealed project is there");
    }
}

/// Review 2 `#5707` R7(a): a thread in one of the system's own roles is
/// the member's to move; and a project's Hive pushes no thread in a
/// workspace role into another project (Home or the member does).
#[test]
fn system_roles_stay_put_and_a_hive_pushes_no_workspace_role_thread_elsewhere() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Errands");
    let general = w.role("Generalist", |_| {});

    // A Hive's helper in a workspace role stays in the Hive's project.
    let mut new = new_thread(Some(&launch), "A generalist");
    new.role = Some(general.clone());
    let generalist: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(new)));
    let refused = w.refused(World::agent(&hive), move_to(&generalist, Some(&taxes)));
    assert!(matches!(&refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("workspace role"), "{refused:?}");
    assert_eq!(row(&w, &generalist).project, Some(launch.clone()));
    // Home moves it, as does the member.
    w.ok(World::agent(&home), move_to(&generalist, Some(&taxes)));
    assert_eq!(row(&w, &generalist).project, Some(taxes.clone()));

    // A thread in a system role is moved by the member alone.
    let job = w.store.all::<Role>().unwrap().into_iter().find(|r| r.built_in.is_some()).expect("the workspace has its system roles");
    let mut new = new_thread(None, "A system job");
    new.role = Some(job.id.clone());
    let system: ThreadId = made(&w.ok(World::agent(&home), Command::ThreadCreate(new)));
    for to in [Some(&launch), Some(&taxes)] {
        let refused = w.refused(World::agent(&home), move_to(&system, to));
        assert!(matches!(&refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("system's own roles"), "{refused:?}");
        assert_eq!(row(&w, &system).project, None);
    }
    w.ok(w.member(), move_to(&system, Some(&launch)));
    assert_eq!(row(&w, &system).project, Some(launch));
}

/// A workspace routine that runs now: a caller that is a routine, as its
/// run acts.
fn running_routine(w: &mut World, name: &str) -> RoutineId {
    let create = serde_json::json!({ "scope": { "kind": "workspace" }, "name": name, "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
    let create: Command = serde_json::from_value(serde_json::json!({ "name": "routine.create", "args": create })).unwrap();
    let routine: RoutineId = made(&w.ok(w.member(), create));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// Follow-up `#7814` Minor 1: a contact's conversation with no tag (a
/// channel opened it before conversations were tagged, so only its origin
/// says whose it is, `assistant::Whose::Contact`) is the owner's to move
/// as a tagged one is: it moves nothing, itself included, and the owner's
/// assistant moves it into no project.
#[test]
fn an_untagged_contacts_conversation_stays_where_the_member_put_it() {
    let dir = std::env::temp_dir().join(format!("pill-move-untagged-contact-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let theirs = contact_conversation(&mut w);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant");
    // As an older record kept it: no tag, opened by her channel.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_thread SET body = json_remove(body, '$.assistant') WHERE id = ?", [theirs.as_str()]).unwrap();
    drop(raw);
    let legacy = row(&w, &theirs);
    assert!(legacy.assistant.is_none() && legacy.project.is_none() && matches!(legacy.origin, ThreadOrigin::Channel { .. }), "the premise: {legacy:?}");

    for (who, by) in [("itself", &theirs), ("the owner's assistant", &mine)] {
        let refused = w.refused(World::agent(by), move_to(&theirs, Some(&launch)));
        assert_eq!(refused, Rejected::MembersOnly { command: "thread.move".into() }, "{who}");
    }
    assert_eq!(row(&w, &theirs).project, None, "where it is, is the owner's");
    // Nor does it move a thread of the owner's elsewhere.
    let errand: ThreadId = made(&w.ok(World::agent(&mine), helper(None, "An errand")));
    let refused = w.refused(World::agent(&theirs), move_to(&errand, Some(&launch)));
    assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "{refused:?}");
    assert_eq!(row(&w, &errand).project, None);
    let _ = std::fs::remove_dir_all(&dir);
}

fn close_by_hand(item: &ItemId) -> Command {
    Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "Done".into() }, version: None, epoch: None, result: None, tags: Vec::new() })
}

fn stuck(item: &ItemId) -> Command {
    Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The venue has not answered".into(), epoch: None })
}

fn hand_on_to_any_agent(item: &ItemId) -> Command {
    Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder: Holder::Agent { role: None }, note: None, epoch: None, auto_dispatch: Some(true), target: None, clear_target: false, handoff: None, handoff_post: None })
}

fn update_title(ask: &AskId, title: &str) -> Command {
    Command::AskUpdate(AskUpdate {
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        ask: ask.clone(),
        reason: "Clearer".into(),
        title: Some(title.into()),
        brief: None,
        blocks: None,
        add_parts: Vec::new(),
        replace_parts: Vec::new(),
        remove_parts: Vec::new(),
    })
}

/// A worker the hub dispatched for an item, in `role`.
fn dispatched(w: &mut World, project: &ProjectId, role: &RoleId, title: &str) -> ThreadId {
    let outcome = w.outcome(project, &format!("Ship {title}"));
    let (item, _) = w.file(w.member(), item_under(&outcome, title));
    let mut create = new_thread(Some(project), title);
    create.role = Some(role.clone());
    create.origin = Some(ThreadOrigin::Hub { why: format!("Dispatched: {item}"), hidden: false, scope: Some(ReactionScope::Item { item }) });
    made(&w.hub(Command::ThreadCreate(create)).expect("the hub dispatches a worker"))
}

fn raised_ask(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("raising gave {other:?}"),
    }
}

/// Follow-up `#7814` Minor 2: a project's Hive whose role only reads has
/// no Hive's say over another thread's asks or items: it changes or folds
/// no peer's ask, and closes, says stuck, or lets the hub start again no
/// item it does not hold, claimed by another thread or by none. What it
/// raised or claimed itself is still its own. Once its role writes again,
/// it does each as its project's Hive.
#[test]
fn a_hive_that_only_reads_has_no_say_over_its_projects_asks_and_items() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let planning = w.discussion(&launch, "Planning");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let peer = started_by(&mut w, &planning, &launch, &workhorse, "The charts");
    let press = w.role("press", |r| r.drafts_outward = true);
    let drafter = dispatched(&mut w, &launch, &press, "The announcement");
    let reads_only = |on: bool| Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": hive_role, "reads_only": on })).unwrap());
    // Items held for agents, closed by hand: one the peer claimed, one
    // nobody did, and one the Hive will claim itself.
    let kit = w.outcome(&launch, "Press kit");
    let held = |w: &mut World, title: &str| {
        let mut file = item_under(&kit, title);
        file.holder = Some(Holder::Agent { role: None });
        w.file(w.member(), file).0
    };
    let claimed = held(&mut w, "Write the release text");
    let loose = held(&mut w, "Book the venue");
    let its_own = held(&mut w, "Pick the photos");
    w.claim(&peer, &claimed, HOUR).unwrap();

    w.ok(w.member(), reads_only(true));
    // Asks: the peer's own, a dispatched worker's To send draft, and one
    // the reading Hive raised itself.
    let theirs = raised_ask(&w.ok(World::agent(&peer), ask_for(&peer)));
    let mut to_send = ask_for(&drafter);
    if let Command::AskRaise(raise) = &mut to_send {
        raise.title = "To send".into();
        raise.parts = vec![serde_json::from_value(serde_json::json!({ "id": "p1", "kind": "draft", "recipient": "Dana Reyes", "text": "The launch is on the 4th." })).unwrap()];
    }
    let draft = raised_ask(&w.ok(World::agent(&drafter), to_send));
    assert!(w.ask(&draft).to_send(), "the premise: a To send ask");
    let mine = raised_ask(&w.ok(World::agent(&hive), ask_for(&hive)));
    let combine = |text: &str| Command::AskCombine(AskCombine { retention_sources: Default::default(), ask: draft.clone(), text: text.into() });

    let refused = w.refused(World::agent(&hive), update_title(&theirs, "Which room?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "ask.update of a peer's: {refused:?}");
    let refused = w.refused(World::agent(&hive), combine("Dana: the 4th."));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "ask.combine of a worker's draft: {refused:?}");
    assert_eq!(w.ask(&theirs).title, "Which venue?");
    assert_eq!(w.ask(&draft).combined, None);
    w.ok(World::agent(&hive), update_title(&mine, "Which hall?"));
    assert_eq!(w.ask(&mine).title, "Which hall?", "its own ask is still its own");

    let refused = w.refused(World::agent(&hive), close_by_hand(&claimed));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("stale run"), "item.close past the peer's claim: {refused:?}");
    let refused = w.refused(World::agent(&hive), close_by_hand(&loose));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "item.close of one nobody claimed: {refused:?}");
    for item in [&claimed, &loose] {
        let refused = w.refused(World::agent(&hive), stuck(item));
        assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::Conflict { .. }), "item.stuck of {item}: {refused:?}");
        assert_eq!(w.item(item).stuck, None);
    }
    let refused = w.refused(World::agent(&hive), hand_on_to_any_agent(&loose));
    assert!(matches!(&refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("lets the hub start"), "item.hold, auto_dispatch: {refused:?}");
    assert_eq!(w.item(&claimed).state, w.item(&loose).state, "neither closed");
    assert_ne!(w.item(&claimed).state, ItemState::Closed);
    // What it claimed is its own to say stuck and close.
    w.claim(&hive, &its_own, HOUR).unwrap();
    w.ok(World::agent(&hive), stuck(&its_own));
    w.ok(World::agent(&hive), close_by_hand(&its_own));
    assert_eq!(w.item(&its_own).state, ItemState::Closed);

    // Writing again, it is its project's Hive.
    w.ok(w.member(), reads_only(false));
    w.ok(World::agent(&hive), update_title(&theirs, "Which room?"));
    assert_eq!(w.ask(&theirs).title, "Which room?");
    w.ok(World::agent(&hive), combine("Dana: the 4th."));
    assert_eq!(w.ask(&draft).combined.as_deref(), Some("Dana: the 4th."));
    w.ok(World::agent(&hive), stuck(&loose));
    w.ok(World::agent(&hive), hand_on_to_any_agent(&loose));
    w.ok(World::agent(&hive), close_by_hand(&claimed));
    assert_eq!(w.item(&claimed).state, ItemState::Closed);
}

/// Follow-up `#7814` Minor 7: a project's Hive whose role only reads still
/// stops and settles a helper it started itself: its own line.
#[test]
fn a_hive_that_only_reads_still_stops_and_settles_a_helper_it_started() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let reader_role = w.role("Reviewer", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.reads_only = true;
    });
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": hive_role, "reads_only": true })).unwrap()));
    let mut new = new_thread(Some(&launch), "A review");
    new.role = Some(reader_role);
    let helper: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(new)));
    w.ok(World::agent(&hive), interrupt(&helper));
    w.ok(World::agent(&hive), archive(&helper));
    assert_eq!(row(&w, &helper).state, ThreadState::Archived);
}
