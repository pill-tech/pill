//! Stories about a project's thread registering itself from its first
//! message (Wave L3): a discussion the member writes in, and a thread its
//! Hive starts and writes to, are in the work registry from their first
//! turn without calling `thread_register`, with their task's paths as
//! focus paths, and are never told to register first. The name the small
//! model or the member gives such a thread follows into an untouched
//! registration; a registration someone gave is never renamed so.
//!
//! Run with `cargo test -p pill-record --test projects project_auto_register::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::*;
use pill_proto::*;
use pill_record::RecordStore;

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn register(thread: &ThreadId, title: &str, desc: &str, paths: &[String]) -> Command {
    Command::ThreadRegister(ThreadRegister {
        thread: Some(thread.clone()),
        title: title.into(),
        short_desc: desc.into(),
        focus_paths: Some(paths.to_vec()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    })
}

fn rename(thread: &ThreadId, title: &str) -> Command {
    Command::ThreadRename(ThreadRename { thread: thread.clone(), title: title.into() })
}

fn reg(w: &World, thread: &ThreadId) -> Option<ThreadRegistration> {
    w.store.registration(thread).unwrap()
}

fn history(w: &World, thread: &ThreadId) -> Vec<ThreadRegRevision> {
    w.store.registration_history(thread).unwrap()
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn index(w: &World, by: &Actor, args: serde_json::Value) -> Vec<ThreadId> {
    let args: ThreadsIndexArgs = serde_json::from_value(args).unwrap();
    w.store.threads_index(by, &args, w.now).unwrap().threads.into_iter().map(|t| t.thread).collect()
}

fn found(w: &World, by: &Actor, words: &str) -> Vec<ThreadId> {
    w.store
        .registry_search(by, words, &RecallFilter::default(), 20)
        .unwrap()
        .into_iter()
        .map(|hit| hit.thread)
        .collect()
}

fn registered_events(applied: &Applied, thread: &ThreadId) -> Vec<serde_json::Value> {
    events_of(&applied.events, EventKind::ThreadRegistered)
        .into_iter()
        .filter(|e| e.row.id == thread.as_str())
        .map(|e| e.detail.clone())
        .collect()
}

fn queued_ids(w: &World, thread: &ThreadId) -> Vec<String> {
    row(w, thread).queued.into_iter().map(|m| m.id).collect()
}

/// The project's Hive, a discussion the member started with these paths.
fn hive_with(w: &mut World, project: &ProjectId, paths: &[String]) -> ThreadId {
    let mut create = new_thread(Some(project), "Hive");
    create.paths = paths.to_vec();
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A workhorse thread the Hive starts, on these of its paths.
fn worker_of(w: &mut World, project: &ProjectId, hive: &ThreadId, title: &str, paths: &[String]) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.role = Some(w.project_role(project, ProjectRole::Workhorse));
    create.paths = paths.to_vec();
    made(&w.ok(World::agent(hive), Command::ThreadCreate(create)))
}

#[test]
fn a_discussions_first_message_registers_it_on_turn_one() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "Launch talk");
    assert!(reg(&w, &talk).is_none());
    assert_eq!(w.store.registry_preamble(&talk, w.now).unwrap(), None, "never told to register first");

    let sent = w.ok(w.member(), send(&talk, "Draft the launch post\nfor the aardvark release"));
    let events = registered_events(&sent, &talk);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!((events[0]["seq"].as_u64(), events[0]["reason"].as_str()), (Some(1), Some("initial")));
    let now = reg(&w, &talk).expect("registered from its first message");
    assert_eq!(now.current_title, "Launch talk", "a member-named discussion registers under its name");
    assert_eq!(now.current_desc, "Draft the launch post for the aardvark release");
    assert_eq!((now.revision_count, now.project.as_ref()), (1, Some(&launch)));
    assert!(now.focus_paths.is_empty());
    let revs = history(&w, &talk);
    assert_eq!((revs.len(), revs[0].by.clone(), revs[0].reason), (1, Actor::Hub, RegReason::Initial));
    let talked = row(&w, &talk);
    assert_eq!((talked.title.as_str(), talked.named_by), ("Launch talk", NamedBy::Member), "its name untouched");
    // Lineage, role and outcomes are the record's, as for any registration.
    assert_eq!(now.lineage.root, talk);
    assert_eq!(now.lineage.role, talked.role);
    assert_eq!(w.store.registry_preamble(&talk, w.now).unwrap(), None, "nothing before its first turn");

    // Another thread of the project sees it, and Memory finds it.
    let other = w.thread(Some(&launch), "Other");
    assert!(index(&w, &World::agent(&other), serde_json::json!({})).contains(&talk));
    assert_eq!(found(&w, &w.member(), "aardvark"), vec![talk.clone()]);

    // A second message registers nothing more.
    let again = w.ok(w.member(), send(&talk, "And the newsletter"));
    assert!(registered_events(&again, &talk).is_empty());
    assert_eq!(reg(&w, &talk).unwrap().revision_count, 1);

    // One with no name yet registers under its words and stays named from
    // them, so the small model still names it.
    let untitled: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&launch), ""))));
    w.ok(w.member(), send(&untitled, "Plan the walrus launch party\nwith cake"));
    let now = reg(&w, &untitled).expect("registered");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Plan the walrus launch party with cake", "Plan the walrus launch party with cake"));
    assert_eq!(row(&w, &untitled).named_by, NamedBy::Auto);
}

#[test]
fn a_thread_its_hive_starts_registers_from_the_hives_first_message_with_its_paths() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    // Fourteen paths, one longer than a focus path may be.
    let long = format!("/srv/launch/{}", "x".repeat(MAX_REG_PATH_CHARS));
    let mut paths: Vec<String> = (1..=6).map(|n| format!("/srv/launch/part-{n:02}.md")).collect();
    paths.push(long.clone());
    paths.extend((7..=13).map(|n| format!("/srv/launch/part-{n:02}.md")));
    assert_eq!(paths.len(), 14);
    let hive = hive_with(&mut w, &launch, &paths);
    let worker = worker_of(&mut w, &launch, &hive, "Gateway work", &paths);
    assert_eq!(row(&w, &worker).paths.len(), 14);
    assert!(reg(&w, &worker).is_none(), "not before its first message");

    // The Hive's message is taken, and registers it.
    w.ok(World::agent(&hive), send(&worker, "Restrict the gateway pick to eligible accounts"));
    let now = reg(&w, &worker).expect("registered from the Hive's first message");
    let want: Vec<String> = paths.iter().filter(|p| **p != long).take(MAX_REG_PATHS).cloned().collect();
    assert_eq!(now.focus_paths, want, "its task's paths, the long one left out, at most twelve");
    assert_eq!(now.current_title, "Gateway work", "the name its Hive gave");
    assert_eq!(now.current_desc, "Restrict the gateway pick to eligible accounts");
    assert_eq!((now.lineage.parent.as_ref(), now.lineage.root.clone()), (Some(&hive), hive.clone()), "its lineage is the record's: under its Hive");
    assert_eq!(history(&w, &worker)[0].by, Actor::Hub);
    assert_eq!(row(&w, &worker).named_by, NamedBy::Hive, "its name and who gave it untouched");
    assert_eq!(found(&w, &w.member(), "part"), vec![worker.clone()], "found by its paths");

    // The Hive itself, written in by the member, registers with its paths too.
    w.ok(w.member(), send(&hive, "Run the launch"));
    assert_eq!(reg(&w, &hive).expect("registered").focus_paths, want);

    // A Home thread's first message names no paths, whatever it was given.
    let mut create = new_thread(None, "Notes");
    create.paths = vec!["/srv/notes".into()];
    let home: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(w.member(), send(&home, "Jot this down"));
    assert!(reg(&w, &home).expect("registered").focus_paths.is_empty());
}

/// HM-11b follow-up (Review 1 P2-2): a thread started on its task's paths
/// has them as focus paths before it registers. Its own first registration
/// in words alone keeps them, as it says nothing of paths; `[]`, what a
/// read-only thread sends, clears them, so it is one that said itself it
/// works on none (what the hub's stale-work and duplicate guards read).
#[test]
fn a_first_registration_in_words_alone_keeps_the_tasks_paths_and_an_empty_list_clears_them() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let paths = vec!["/srv/launch/gateway/pick.rs".to_owned(), "/srv/launch/gateway/pool.rs".to_owned()];
    let hive = hive_with(&mut w, &launch, &paths);
    let words = |thread: &ThreadId, desc: &str, focus_paths: Option<Vec<String>>| {
        let Command::ThreadRegister(a) = register(thread, "Gateway review", desc, &[]) else { unreachable!() };
        Command::ThreadRegister(ThreadRegister { focus_paths, ..a })
    };
    let own = |w: &World, thread: &ThreadId| w.store.registration_summary(thread).unwrap().has_non_hub_revision;

    // Words alone, then `[]`.
    let first = worker_of(&mut w, &launch, &hive, "Gateway review", &paths);
    w.ok(World::agent(&hive), send(&first, "Review the gateway pick"));
    assert_eq!(reg(&w, &first).expect("registered").focus_paths, paths, "the premise: its task's paths");
    assert!(!own(&w, &first), "the premise: the record's own registration");
    w.ok(World::agent(&first), words(&first, "Reviewing the gateway pick.", None));
    let now = reg(&w, &first).unwrap();
    assert_eq!((now.revision_count, now.current_desc.as_str(), &now.focus_paths), (2, "Reviewing the gateway pick.", &paths));
    assert!(own(&w, &first));
    w.ok(World::agent(&first), words(&first, "Reviewing the gateway pick.", Some(Vec::new())));
    let now = reg(&w, &first).unwrap();
    assert_eq!((now.revision_count, now.focus_paths.len()), (3, 0));

    // `[]` from the start.
    let second = worker_of(&mut w, &launch, &hive, "Gateway review", &paths);
    w.ok(World::agent(&hive), send(&second, "Review the gateway pool"));
    assert_eq!(reg(&w, &second).expect("registered").focus_paths, paths);
    w.ok(World::agent(&second), words(&second, "Reviewing the gateway pool.", Some(Vec::new())));
    let now = reg(&w, &second).unwrap();
    assert_eq!((now.revision_count, now.focus_paths.len()), (2, 0));
    assert!(own(&w, &second));
}

#[test]
fn a_registration_given_when_made_is_kept_through_the_first_message_and_renames() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = hive_with(&mut w, &launch, &[]);
    let mut create = new_thread(Some(&launch), "Docs");
    create.role = Some(w.project_role(&launch, ProjectRole::Workhorse));
    create.short_desc = Some("Writing the launch docs.".into());
    create.focus_paths = vec!["docs/launch/faq.md".into()];
    let given: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    w.ok(World::agent(&hive), send(&given, "Start with the FAQ about the pangolin"));
    let now = reg(&w, &given).expect("registered when made");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Writing the launch docs."));
    assert!(matches!(history(&w, &given)[0].by, Actor::Thread { .. }));
    assert!(found(&w, &w.member(), "pangolin").is_empty());

    // The hub renaming it (the small model) leaves the registration as given.
    w.hub(rename(&given, "Launch FAQ")).expect("the hub renames a thread the member did not name");
    let now = reg(&w, &given).unwrap();
    assert_eq!((now.revision_count, now.current_title.as_str()), (1, "Docs"));
    // The member renaming it, too.
    w.ok(w.member(), rename(&given, "FAQ first"));
    assert_eq!(reg(&w, &given).unwrap().current_title, "Docs");
}

#[test]
fn the_small_models_name_and_the_members_follow_an_untouched_registration() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let paths = vec!["/srv/launch/gateway/pick.rs".to_owned()];
    let hive = hive_with(&mut w, &launch, &paths);
    let worker = worker_of(&mut w, &launch, &hive, "Gateway work", &paths);
    w.ok(World::agent(&hive), send(&worker, "Restrict the gateway pick to eligible accounts"));
    let before = reg(&w, &worker).unwrap();

    // The small model's name, as the hub renames it.
    let renamed = w.hub(rename(&worker, "Gateway pick restriction")).unwrap();
    assert_eq!(registered_events(&renamed, &worker).len(), 1);
    let now = reg(&w, &worker).unwrap();
    assert_eq!(now.current_title, "Gateway pick restriction");
    assert_eq!((now.current_desc.as_str(), &now.focus_paths), (before.current_desc.as_str(), &before.focus_paths), "description and paths kept");
    assert_eq!(
        (now.revision_count, now.registered_at, now.updated_at, now.verified_at),
        (1, before.registered_at, before.updated_at, before.verified_at),
        "a new name is no news of the work: its times stay"
    );
    let revs = history(&w, &worker);
    assert_eq!((revs.len(), revs[0].title.as_str(), revs[0].by.clone()), (1, "Gateway pick restriction", Actor::Hub));
    assert_eq!(found(&w, &w.member(), "restriction"), vec![worker.clone()], "searched under the new name");
    assert!(found(&w, &w.member(), "work").is_empty(), "and no longer under the old");
    let listed = w.store.threads_index(&w.member(), &serde_json::from_value(serde_json::json!({ "project": launch })).unwrap(), w.now).unwrap();
    let entry = listed.threads.iter().find(|t| t.thread == worker).expect("indexed");
    assert_eq!(entry.current.title, "Gateway pick restriction");

    // The member's name follows too, and the hub never renames it after.
    w.ok(w.member(), rename(&worker, "Eligible accounts only"));
    assert_eq!(reg(&w, &worker).unwrap().current_title, "Eligible accounts only");
    assert_eq!(found(&w, &w.member(), "Eligible accounts only"), vec![worker.clone()]);
    w.hub(rename(&worker, "Something else")).expect_err("the member named it");
    assert_eq!(reg(&w, &worker).unwrap().current_title, "Eligible accounts only");
    assert_eq!(history(&w, &worker).len(), 1);

    // The Hive renaming its worker: followed too, times kept.
    let other = worker_of(&mut w, &launch, &hive, "Docs", &[]);
    w.ok(World::agent(&hive), send(&other, "Write the launch docs"));
    let was = reg(&w, &other).unwrap();
    w.pass(MINUTE);
    w.ok(World::agent(&hive), rename(&other, "Launch docs"));
    let now = reg(&w, &other).unwrap();
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), now.revision_count), ("Launch docs", "Write the launch docs", 1));
    assert_eq!((now.registered_at, now.updated_at, now.verified_at), (was.registered_at, was.updated_at, was.verified_at));
    assert_eq!(found(&w, &w.member(), "Launch docs"), vec![other.clone()]);
}

#[test]
fn an_agents_own_registration_is_never_renamed_even_with_the_same_fields() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let paths = vec!["/srv/launch/gateway/pick.rs".to_owned()];
    let hive = hive_with(&mut w, &launch, &paths);

    // The same fields again, from the thread: a revision of its own.
    let same = worker_of(&mut w, &launch, &hive, "Gateway work", &paths);
    w.ok(World::agent(&hive), send(&same, "Restrict the gateway pick"));
    let auto = reg(&w, &same).unwrap();
    let confirmed = w.ok(World::agent(&same), register(&same, &auto.current_title, &auto.current_desc, &auto.focus_paths));
    assert_eq!(registered_events(&confirmed, &same)[0]["changed"], serde_json::json!(true));
    let now = reg(&w, &same).unwrap();
    assert_eq!(now.revision_count, 2, "taken over, not only confirmed");
    assert!(matches!(history(&w, &same)[1].by, Actor::Thread { .. }));
    w.hub(rename(&same, "The small model's name")).unwrap();
    assert_eq!(reg(&w, &same).unwrap().current_title, "Gateway work", "never renamed by the hub after");
    // Confirming once more is only a confirmation now.
    let again = w.ok(World::agent(&same), register(&same, "Gateway work", &auto.current_desc, &auto.focus_paths));
    assert_eq!(registered_events(&again, &same)[0]["changed"], serde_json::json!(false));
    assert_eq!(reg(&w, &same).unwrap().revision_count, 2);

    // Changed fields from the thread: the member's rename leaves them too.
    let changed = worker_of(&mut w, &launch, &hive, "Docs", &[]);
    w.ok(World::agent(&hive), send(&changed, "Write the launch docs"));
    w.ok(World::agent(&changed), register(&changed, "Launch docs", "Writing the FAQ and the guide.", &["docs/launch/faq.md".into()]));
    w.ok(w.member(), rename(&changed, "Docs, by the member"));
    let now = reg(&w, &changed).unwrap();
    assert_eq!((now.current_title.as_str(), now.revision_count), ("Launch docs", 2));

    // The member registering it takes it over the same way.
    let by_member = worker_of(&mut w, &launch, &hive, "Ops", &[]);
    w.ok(World::agent(&hive), send(&by_member, "Watch the launch dashboards"));
    let auto = reg(&w, &by_member).unwrap();
    w.ok(w.member(), register(&by_member, &auto.current_title, &auto.current_desc, &[]));
    assert_eq!(reg(&w, &by_member).unwrap().revision_count, 2);
    w.hub(rename(&by_member, "Dashboards")).unwrap();
    assert_eq!(reg(&w, &by_member).unwrap().current_title, "Ops");
}

#[test]
fn a_queued_first_message_edited_or_cancelled_moves_or_takes_its_registration() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "Launch talk");
    w.ok(w.member(), send(&talk, "Book the zeppelin hangar"));
    let first = queued_ids(&w, &talk)[0].clone();
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: talk.clone(), message: first.clone(), text: "Compare three quokka cafes".into(), mentions: None }));
    let now = reg(&w, &talk).expect("registered");
    assert_eq!((now.revision_count, now.current_desc.as_str(), now.current_title.as_str()), (1, "Compare three quokka cafes", "Launch talk"));
    assert!(found(&w, &w.member(), "zeppelin").is_empty());
    assert_eq!(found(&w, &w.member(), "quokka"), vec![talk.clone()]);

    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: talk.clone(), message: first }));
    assert!(reg(&w, &talk).is_none(), "taken back with its message");
    assert!(history(&w, &talk).is_empty());
    assert!(found(&w, &w.member(), "quokka").is_empty());

    // Renamed while it waits, then edited: the new words, under its name.
    w.ok(w.member(), send(&talk, "Alpha walrus plan"));
    w.hub(rename(&talk, "Walrus plan")).expect_err("the member named it");
    let first = queued_ids(&w, &talk)[0].clone();
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: talk.clone(), message: first, text: "Beta narwhal plan".into(), mentions: None }));
    let now = reg(&w, &talk).expect("registered");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Launch talk", "Beta narwhal plan"));
}

#[test]
fn messages_not_typed_in_by_the_member_or_a_thread_register_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "Launch talk");
    w.hub(send(&talk, "From the hub")).expect("the hub writes in a thread");
    assert!(reg(&w, &talk).is_none());
    // A thread made without a message is not registered either.
    let quiet = w.thread(Some(&launch), "Quiet");
    assert!(reg(&w, &quiet).is_none());
    assert_eq!(w.store.registry_preamble(&quiet, w.now).unwrap(), None);
}

#[test]
fn an_auto_registered_thread_is_reminded_on_the_hour() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let every = w.store.registry_nudge_ms();
    let talk = w.discussion(&launch, "Launch talk");
    let task = w.thread(Some(&launch), "Launch post");
    for thread in [&talk, &task] {
        w.ok(w.member(), send(thread, "Draft the launch post"));
        assert_eq!(w.store.registry_preamble(thread, w.now).unwrap(), None);
        // Its first turn runs and ends: from then on the hour counts.
        assert_eq!(w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap().output, Output::Started);
        w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
        assert!(row(&w, thread).last_turn.is_some());
    }
    w.pass(every - MINUTE);
    assert_eq!(w.store.registry_preamble(&task, w.now).unwrap(), None, "not before the hour");
    w.pass(MINUTE);
    // Quiet for the hour, holding nothing: not met with the reminder.
    assert_eq!(w.store.registry_preamble(&task, w.now).unwrap(), None, "a quiet thread is not reminded");
    // At work again (a turn within the hour), its next turn is reminded; a
    // discussion never is (HM-1).
    for thread in [&talk, &task] {
        w.ok(w.member(), send(thread, "And the newsletter"));
        assert_eq!(w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap().output, Output::Started);
        w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }
    w.pass(MINUTE);
    assert_eq!(w.store.registry_preamble(&talk, w.now).unwrap(), None, "a discussion is never reminded");
    let note = w.store.registry_preamble(&task, w.now).unwrap().expect("reminded once at work again");
    assert!(note.stamp && note.text.contains("Hourly check-in") && note.text.contains("Launch post"), "{note:?}");
    w.hub(Command::HubRegistryNudged(RegistryNudged { thread: task.clone(), delivery: NudgeDelivery::Preamble })).unwrap();
    assert_eq!(w.store.registry_preamble(&task, w.now).unwrap(), None, "not twice in the hour");
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// A project whose threads run at a machine with room.
fn runnable_project(w: &mut World, name: &str) -> ProjectId {
    let office = w.place("The office machine", 8);
    let project = w.project(name);
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: project.clone(),
            threads: Some(vec![PlaceSwitch { place: office, on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    project
}

fn steered(events: &[Event], thread: &ThreadId) -> usize {
    events_of(events, EventKind::ThreadSteered).into_iter().filter(|e| e.row.id == thread.as_str()).count()
}

/// The member writes first to a Hive discussion waiting for Hive's room:
/// it starts at once, in the same change, and is registered from his
/// message all the same.
#[test]
fn a_hive_discussion_started_by_the_members_first_message_is_registered_from_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: hive_role,
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(1),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
    let first = w.hive(&launch);
    let busy = w.discussion(&launch, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);
    assert!(matches!(w.hub(wants(&first)).unwrap().output, Output::Queued { .. }));
    assert_eq!(row(&w, &first).state, ThreadState::Queued);
    assert!(reg(&w, &first).is_none());

    let sent = w.ok(w.member(), send(&first, "Leave the quarter to me; what else is open for the tapir launch?"));
    assert_eq!(row(&w, &first).state, ThreadState::Running, "started in the same change");
    assert_eq!(events_of(&sent.events, EventKind::TurnStarted).len(), 1);
    let now = reg(&w, &first).expect("registered from his message");
    assert_eq!(now.current_desc, "Leave the quarter to me; what else is open for the tapir launch?");
    assert_eq!(registered_events(&sent, &first).len(), 1, "once");
    assert_eq!(found(&w, &w.member(), "tapir"), vec![first.clone()]);
}

/// A project's thread whose first turn starts with no message that
/// registers it: a discussion the hub opened and wrote in, one whose first
/// message has no words, a worker started with nothing waiting, and a
/// helper its harness started. Each is registered as the turn starts; a
/// Home thread is not.
#[test]
fn a_projects_thread_unregistered_at_its_first_turn_is_registered_as_it_starts() {
    let mut w = World::new();
    let launch = runnable_project(&mut w, "Spring launch");

    // The hub's own discussion, with the hub's message.
    let mut create = new_thread(Some(&launch), "Wiki review");
    create.origin = Some(ThreadOrigin::Hub { why: "Wiki review".into(), hidden: false, scope: None });
    let opened: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    w.hub(send(&opened, "Review the launch wiki for the ocelot release")).unwrap();
    assert!(reg(&w, &opened).is_none(), "the hub's message alone registers nothing");
    let started = w.hub(wants(&opened)).unwrap();
    assert_eq!(started.output, Output::Started);
    assert_eq!(registered_events(&started, &opened).len(), 1);
    let now = reg(&w, &opened).expect("registered as its first turn starts");
    assert_eq!(now.current_desc, "Review the launch wiki for the ocelot release");
    assert_eq!((now.revision_count, history(&w, &opened)[0].by.clone()), (1, Actor::Hub));
    assert_eq!(w.store.registry_preamble(&opened, w.now).unwrap(), None);

    // A first message with no words: its title.
    let photos = w.discussion(&launch, "Photo sort");
    w.ok(w.member(), send(&photos, "\u{0}\u{7}"));
    assert!(reg(&w, &photos).is_none());
    assert_eq!(w.hub(wants(&photos)).unwrap().output, Output::Started);
    let now = reg(&w, &photos).expect("registered from its title");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Photo sort", "Photo sort"));

    // A worker started with nothing waiting, then a helper under it.
    let worker = w.thread(Some(&launch), "Login fix");
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let now = reg(&w, &worker).expect("registered from its title");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Login fix", "Login fix"));
    let helped = w
        .hub(Command::HubHelperWanted(HelperWanted {
            id: None,
            parent: worker.clone(),
            title: "The review".into(),
            role: None,
            role_name: None,
            harness: None,
            model: None,
            item: None,
            no_queue: false,
            wait_mode: None,
            caller_in_vm: None,
            caller_node: None,
        }))
        .unwrap();
    let helper: ThreadId = made(&helped);
    let now = reg(&w, &helper).expect("a helper is registered as it starts");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("The review", "The review"));
    assert_eq!(now.lineage.parent.as_ref(), Some(&worker));

    // A one-shot thread the hub opened for itself (a hidden check-in):
    // never registered.
    let mut create = new_thread(Some(&launch), "Check-in");
    create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: None });
    let hidden: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    w.hub(send(&hidden, "Place the ready work")).unwrap();
    assert_eq!(w.hub(wants(&hidden)).unwrap().output, Output::Started);
    assert!(reg(&w, &hidden).is_none(), "a hidden check-in is no one's work to find");

    // A Home thread the hub wrote in: never registered by its turn.
    let office = w.place("A Home machine", 2);
    let mut create = new_thread(None, "Notes");
    create.place = Some(office);
    let home: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.hub(send(&home, "From the hub")).unwrap();
    assert_eq!(w.hub(Command::HubTurnWanted(TurnWanted { thread: home.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap().output, Output::Started);
    assert!(reg(&w, &home).is_none(), "Home registers only from the member's words");
}

/// A thread registered from its first message that waits in the queue an
/// hour or more: no check-in before its first turn nor in it.
#[test]
fn a_first_turn_after_a_long_wait_is_not_told_to_check_in() {
    let mut w = World::new();
    let launch = runnable_project(&mut w, "Spring launch");
    let every = w.store.registry_nudge_ms();
    let talk = w.discussion(&launch, "Launch talk");
    let task = w.thread(Some(&launch), "Launch post");
    for thread in [&talk, &task] {
        w.ok(w.member(), send(thread, "Draft the launch post"));
    }
    let queued_at = reg(&w, &task).unwrap().verified_at;
    w.pass(every + 5 * MINUTE);
    assert_eq!(w.store.registry_preamble(&task, w.now).unwrap(), None, "not before its first turn");

    for thread in [&talk, &task] {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
    }
    let now = reg(&w, &task).unwrap();
    assert_eq!((now.verified_at, now.registered_at), (w.now, queued_at), "fresh as its first turn starts");
    assert_eq!(now.revision_count, 1);
    assert_eq!(w.store.registry_preamble(&task, w.now).unwrap(), None, "nor at its first turn");
    w.pass(every - MINUTE);
    assert_eq!(steered(&w.tick(), &task), 0, "not steered within the hour of its first turn");
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(steered(&ticked, &task), 1, "an hour into its turn, the check-in");
    assert_eq!(steered(&ticked, &talk), 0, "a discussion never (HM-1)");
}

/// Renamed, then its first message taken back or edited before its first
/// turn: nothing of the old words or the old registration stays to find.
#[test]
fn a_renamed_registration_is_taken_back_or_moved_whole_with_its_message() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&launch), ""))));
    w.ok(w.member(), send(&thread, "Book the zeppelin hangar"));
    w.hub(rename(&thread, "Hangar booking")).unwrap();
    assert_eq!(found(&w, &w.member(), "booking"), vec![thread.clone()]);
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: first }));
    assert!(reg(&w, &thread).is_none());
    assert!(found(&w, &w.member(), "booking").is_empty(), "the new name's words are gone too");
    assert!(found(&w, &w.member(), "zeppelin").is_empty());

    // Edited after the rename: the new words under the name it has now.
    w.ok(w.member(), send(&thread, "Book the zeppelin hangar"));
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: thread.clone(), message: first, text: "Compare three quokka cafes".into(), mentions: None }));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), now.revision_count), ("Hangar booking", "Compare three quokka cafes", 1));
    assert_eq!(history(&w, &thread).len(), 1);
    assert!(found(&w, &w.member(), "zeppelin").is_empty());
    assert_eq!(found(&w, &w.member(), "quokka"), vec![thread.clone()]);
}

/// The Hive edits or takes back the first message it sent its worker
/// before the worker's first turn: the registration follows.
#[test]
fn the_hive_editing_or_taking_back_its_first_message_moves_the_registration() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let paths = vec!["/srv/launch/gateway/pick.rs".to_owned()];
    let hive = hive_with(&mut w, &launch, &paths);
    let worker = worker_of(&mut w, &launch, &hive, "Gateway work", &paths);
    w.ok(World::agent(&hive), send(&worker, "Restrict the gateway pick"));
    let first = queued_ids(&w, &worker)[0].clone();
    w.ok(World::agent(&hive), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: worker.clone(), message: first.clone(), text: "Restrict the gateway failover".into(), mentions: None }));
    let now = reg(&w, &worker).expect("registered");
    assert_eq!((now.current_desc.as_str(), &now.focus_paths, now.revision_count), ("Restrict the gateway failover", &paths, 1));
    w.ok(World::agent(&hive), Command::ThreadQueuedCancel(QueuedOne { thread: worker.clone(), message: first }));
    assert!(reg(&w, &worker).is_none(), "taken back with the message");
    assert!(found(&w, &w.member(), "failover").is_empty());
}

/// A project's discussion moved Home before its first turn: registered
/// again under Home's rules, from the member's own words with no paths, or
/// not at all when only an agent wrote to it.
#[test]
fn a_project_thread_moved_home_before_its_first_turn_registers_as_a_home_thread() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let paths = vec!["/srv/launch/photos/index.md".to_owned()];
    let hive = hive_with(&mut w, &launch, &paths);

    let mut create = new_thread(Some(&launch), "Photo plan");
    create.paths = paths.clone();
    let talk: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(w.member(), send(&talk, "Sort the launch photos"));
    assert_eq!(reg(&w, &talk).unwrap().focus_paths, paths);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: None }));
    let now = reg(&w, &talk).expect("registered at Home");
    assert!(now.focus_paths.is_empty(), "no task paths on a Home thread: {now:?}");
    assert_eq!((now.project, now.current_desc.as_str(), now.revision_count), (None, "Sort the launch photos", 1));
    assert!(found(&w, &w.member(), "srv").is_empty(), "the paths' words are gone");

    // Only the Hive wrote to it: nothing of the agent's words at Home.
    let mut create = new_thread(Some(&launch), "Ops");
    create.paths = paths.clone();
    let ops: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(World::agent(&hive), send(&ops, "Watch the iguana dashboards"));
    assert!(reg(&w, &ops).is_some(), "its Hive's message registers it in the project");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: ops.clone(), project: None }));
    assert!(reg(&w, &ops).is_none(), "taken away at Home");
    assert!(found(&w, &w.member(), "iguana").is_empty());
}

/// Messages that never register a project's thread: the hub's (until its
/// turn starts), another thread's that does not answer for it, an agent's
/// from the member's assistant.
#[test]
fn messages_from_threads_that_do_not_answer_for_it_register_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = hive_with(&mut w, &launch, &[]);
    let worker = worker_of(&mut w, &launch, &hive, "Gateway work", &[]);
    let sibling = worker_of(&mut w, &launch, &hive, "Docs", &[]);
    w.ok(World::agent(&sibling), send(&worker, "Psst, the badger docs need you"));
    assert!(reg(&w, &worker).is_none(), "a sibling does not answer for it");
    // From another project's thread, with a discussion it starts there.
    let other = w.project("Autumn launch");
    let stranger = w.thread(Some(&other), "Stranger");
    let talk = w.discussion(&launch, "Launch talk");
    w.ok(World::agent(&stranger), send(&talk, "Hello from the other project"));
    assert!(reg(&w, &talk).is_none());
    // Its own words, once it writes in itself, do.
    w.ok(World::agent(&worker), send(&worker, "Note to self: restrict the gateway pick"));
    assert_eq!(reg(&w, &worker).expect("its own message").current_desc, "Note to self: restrict the gateway pick");
}

/// The hub's summary of a Discussion kept current (HM-8b
/// `discussion_refresh`): an untitled update by the hub, a compare-and-set
/// on the revision it read.
fn summary(thread: &ThreadId, desc: &str, expect_revision: Option<u32>) -> Command {
    Command::ThreadRegister(ThreadRegister {
        thread: Some(thread.clone()),
        title: String::new(),
        short_desc: desc.into(),
        focus_paths: Some(Vec::new()),
        lineage_note: None,
        reason: Some(RegReason::Update),
        expect_revision,
    })
}

/// HM-8b: a registration whose every revision is the hub's (its first from
/// the first message, the rest the summary kept current) still takes the
/// thread's new name, into its newest revision; once someone registers it,
/// no name follows any more.
#[test]
fn a_summary_kept_current_by_the_hub_still_follows_renames_until_someone_registers() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&launch), ""))));
    w.ok(w.member(), send(&talk, "Plan the walrus launch party with cake"));
    w.hub(rename(&talk, "Walrus party")).unwrap();
    assert_eq!(reg(&w, &talk).unwrap().current_title, "Walrus party");

    w.pass(MINUTE);
    w.hub(summary(&talk, "Book the aardvark venue for the party", Some(1))).unwrap();
    let now = reg(&w, &talk).unwrap();
    assert_eq!((now.revision_count, now.current_title.as_str(), now.current_desc.as_str()), (2, "Walrus party", "Book the aardvark venue for the party"));

    // The small model's name, late: into the newest revision, its times
    // kept.
    let updated = now.updated_at;
    w.pass(MINUTE);
    let renamed = w.hub(rename(&talk, "Aardvark venue booking")).unwrap();
    let told = registered_events(&renamed, &talk);
    assert_eq!((told.len(), told[0]["seq"].as_u64(), told[0]["reason"].as_str()), (1, Some(2), Some("update")), "{told:?}");
    let now = reg(&w, &talk).unwrap();
    assert_eq!((now.current_title.as_str(), now.revision_count, now.updated_at), ("Aardvark venue booking", 2, updated));
    let revs = history(&w, &talk);
    assert_eq!(revs.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Walrus party", "Aardvark venue booking"]);
    assert_eq!(found(&w, &w.member(), "Aardvark venue booking"), vec![talk.clone()]);
    let listed = w.store.threads_index(&w.member(), &serde_json::from_value(serde_json::json!({ "project": launch })).unwrap(), w.now).unwrap();
    assert_eq!(listed.threads.iter().find(|t| t.thread == talk).unwrap().current.title, "Aardvark venue booking");

    // The member's name follows too.
    w.ok(w.member(), rename(&talk, "Venue, by the member"));
    assert_eq!(reg(&w, &talk).unwrap().current_title, "Venue, by the member");
    assert_eq!(found(&w, &w.member(), "Venue by the member"), vec![talk.clone()]);

    // Registered by its agent: the registration is its own from now on.
    w.ok(World::agent(&talk), register(&talk, "", "Booking the venue, in my words", &[]));
    assert_eq!(reg(&w, &talk).unwrap().revision_count, 3);
    w.ok(w.member(), rename(&talk, "A later name"));
    assert_eq!(reg(&w, &talk).unwrap().current_title, "Venue, by the member", "a name no longer follows");
}

/// HM-8b: the hub's summary is written only over the registration it read
/// (`expect_revision`), and never moves its focus paths.
#[test]
fn the_hubs_summary_never_writes_over_a_newer_registration_nor_its_paths() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "Launch talk");
    w.ok(w.member(), send(&talk, "Draft the launch post"));
    assert_eq!(reg(&w, &talk).unwrap().revision_count, 1);
    // Its agent registers between the hub's read and its write.
    w.pass(MINUTE);
    w.ok(World::agent(&talk), register(&talk, "", "Drafting the post and the FAQ", &["docs/launch.md".to_owned()]));
    let refused = w.hub(summary(&talk, "A stale summary", Some(1))).expect_err("moved since it was read");
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.starts_with(REGISTRATION_MOVED)), "{refused:?}");
    let now = reg(&w, &talk).unwrap();
    assert_eq!((now.revision_count, now.current_desc.as_str(), now.focus_paths.as_slice()), (2, "Drafting the post and the FAQ", ["docs/launch.md".to_owned()].as_slice()));

    // Read at the revision it is at: written, its paths kept whatever the
    // hub sent.
    let mut fresh = summary(&talk, "Now the pricing page", Some(2));
    if let Command::ThreadRegister(a) = &mut fresh {
        a.focus_paths = Some(vec!["somewhere/else/entirely/notes.md".into()]);
    }
    w.hub(fresh).unwrap();
    let now = reg(&w, &talk).unwrap();
    assert_eq!((now.revision_count, now.current_desc.as_str(), now.focus_paths.as_slice()), (3, "Now the pricing page", ["docs/launch.md".to_owned()].as_slice()));
    assert_eq!(row(&w, &talk).title, "Launch talk");
}

// ----------------------------------- what the hub tells a thread is not its

const QUESTION: &str = "Which courier carries the pangolin?";
const ANSWERED: &str = "Only the quokka express";
/// A word each of the ask's title, question and answer has to itself.
const SECRETS: [&str; 3] = ["Embargoed", "pangolin", "quokka"];

/// An ask on `thread`, raised by itself to the member and answered, so the
/// hub tells the thread the answer in its queue.
fn told_an_answer(w: &mut World, thread: &ThreadId) {
    let part = NewPart {
        id: Some("p1".into()),
        spec: serde_json::from_value(serde_json::json!({ "kind": "text", "question": QUESTION })).unwrap(),
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    };
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: Some(w.owner.clone()),
        title: "Embargoed parcel".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: Brief { context: "The parcel goes out once this is answered: a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    };
    let ask: AskId = made(&w.ok(World::agent(thread), Command::AskRaise(raise)));
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask,
            part: "p1".into(),
            value: AnswerValue::Text { text: ANSWERED.into() },
            through: "web".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let told = row(w, thread).queued.into_iter().next().expect("told the answer").text;
    assert!(told.starts_with("What happened:\n- The member answered your ask"), "the premise: {told}");
    assert!(SECRETS.iter().all(|word| told.contains(word)), "the premise: it quotes the ask: {told}");
}

/// Nothing of the ask is in `thread`'s registration, any revision of it,
/// what announced it, or the search.
fn assert_unquoted(w: &World, thread: &ThreadId) {
    let events: Vec<serde_json::Value> = w.store.events_since(Revision::ZERO).unwrap().into_iter().filter(|e| e.kind == EventKind::ThreadRegistered && e.row.id == thread.as_str()).map(|e| e.detail).collect();
    let kept = format!("{:?} {:?} {events:?}", reg(w, thread), history(w, thread));
    for word in SECRETS {
        assert!(!kept.contains(word), "{word}: {kept}");
        assert!(found(w, &w.member(), word).is_empty(), "{word} is searched");
    }
    assert!(!kept.contains("What happened"), "{kept}");
}

/// A thread whose first turn starts on an answered ask registers under its
/// title: a registration is read by every thread, and the ask may be put
/// behind a sealed wall later.
#[test]
fn a_first_turn_on_an_answered_ask_registers_the_title_alone() {
    let mut w = World::new();
    let launch = runnable_project(&mut w, "Spring launch");
    let worker = w.thread(Some(&launch), "Parcel desk");
    told_an_answer(&mut w, &worker);
    assert!(reg(&w, &worker).is_none());
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let now = reg(&w, &worker).expect("registered as its first turn starts");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), now.revision_count), ("Parcel desk", "Parcel desk", 1));
    assert_eq!(found(&w, &w.member(), "parcel desk"), vec![worker.clone()]);
    assert_unquoted(&w, &worker);

    // Put back by the hub after a turn that never began: told all the same.
    let again = w.thread(Some(&launch), "Second desk");
    let text = format!("Your ask was answered: {QUESTION} {ANSWERED}");
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(again.clone(), text, Actor::Hub, Vec::new(), None) })).unwrap();
    assert_eq!(w.hub(wants(&again)).unwrap().output, Output::Started);
    assert_eq!(reg(&w, &again).expect("registered").current_desc, "Second desk");
    assert_unquoted(&w, &again);
}

/// What the hub told it is passed over for the next message that says what
/// the thread is for.
#[test]
fn a_first_turn_on_an_answered_ask_registers_the_next_message_that_is_not_told() {
    let mut w = World::new();
    let launch = runnable_project(&mut w, "Spring launch");
    let worker = w.thread(Some(&launch), "Parcel desk");
    told_an_answer(&mut w, &worker);
    w.hub(send(&worker, "Review the launch wiki for the ocelot release")).unwrap();
    assert_eq!(row(&w, &worker).queued.len(), 2, "the premise: behind what it was told");
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let now = reg(&w, &worker).expect("registered");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Parcel desk", "Review the launch wiki for the ocelot release"));
    assert_unquoted(&w, &worker);
}

/// A registration an older build wrote from what the hub told a thread is
/// put right as the record opens, in every place its words went, and in the
/// later revisions that kept them. Nothing else moves, nor does anything the
/// next time.
#[test]
fn a_registration_an_older_build_quoted_an_ask_in_is_put_right_on_open() {
    let disk = Disk::new("told");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");

    // Quoted in its description alone, and in its title too, kept by a
    // later revision of the thread's own, the thread with no name to give
    // way to; one registered from an opening.
    let desk = w.thread(Some(&launch), "Parcel desk");
    let nameless = w.thread(Some(&launch), "Second desk");
    let opened = w.thread(Some(&launch), "Third desk");
    // Not the hub's to put right: the member's words, and a thread's own.
    let jam = w.thread(Some(&launch), "Jam");
    w.ok(w.member(), send(&jam, "The press jammed on the walrus flyers"));
    let own = w.thread(Some(&launch), "Own");
    w.ok(World::agent(&own), register(&own, "Own", "What happened: the pelican run, in my words", &[]));
    for thread in [&desk, &nameless, &opened] {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
    }
    w.pass(MINUTE);
    w.ok(World::agent(&nameless), register(&nameless, "Second desk", "Packing the narwhal boxes", &[]));

    // As that build wrote them.
    let told = format!("What happened: - The member answered your ask \u{201c}Embargoed parcel\u{201d}: - {QUESTION}: \"{ANSWERED}\"");
    let write = |thread: &ThreadId, field: &str, was: &str, text: &str| disk.registered_as(thread, field, was, text);
    write(&desk, "short_desc", "Parcel desk", &told);
    write(&nameless, "short_desc", "Second desk", &told);
    write(&nameless, "title", "Second desk", &told);
    write(&opened, "short_desc", "Third desk", "The hub started you as `dev` on this task: Go. Approved (its gated action may go ahead, within any note): - Embargoed pangolin");
    disk.raw().execute("UPDATE r_thread SET body = json_set(body, '$.title', '') WHERE id = ?1", [nameless.as_str()]).unwrap();
    assert_eq!(found(&w, &w.member(), "pangolin").len(), 3, "the premise: searched");
    assert!(reg(&w, &nameless).unwrap().current_title.contains("Embargoed"), "the premise: kept by its own revision");
    let kept = [reg(&w, &jam), reg(&w, &own)];
    let times = |w: &World| [&desk, &nameless, &opened].map(|t| reg(w, t).map(|r| (r.registered_at, r.updated_at, r.verified_at, r.revision_count)));
    let (was, rev) = (times(&w), w.store.revision());

    for open in ["first", "again"] {
        disk.reopen(&mut w);
        for thread in [&desk, &nameless, &opened] {
            assert_unquoted(&w, thread);
        }
        let said = |thread: &ThreadId| history(&w, thread).into_iter().map(|r| (r.title, r.short_desc)).collect::<Vec<_>>();
        let pair = |title: &str, desc: &str| (title.to_owned(), desc.to_owned());
        assert_eq!(said(&desk), [pair("Parcel desk", "Parcel desk")], "{open}");
        assert_eq!(said(&nameless), [pair("Untitled", "Untitled"), pair("Untitled", "Packing the narwhal boxes")], "{open}");
        assert_eq!(said(&opened), [pair("Third desk", "The hub started you as `dev` on this task: Go.")], "{open}");
        let now = reg(&w, &nameless).unwrap();
        assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Untitled", "Packing the narwhal boxes"), "{open}");
        assert_eq!(found(&w, &w.member(), "narwhal"), vec![nameless.clone()], "{open}");
        assert_eq!(found(&w, &w.member(), "parcel desk"), vec![desk.clone()], "{open}: searched by what it says now");
        assert_eq!([reg(&w, &jam), reg(&w, &own)], kept, "{open}: not the hub's to touch");
        assert_eq!(found(&w, &w.member(), "pelican"), vec![own.clone()], "{open}");
        assert_eq!((times(&w), w.store.revision()), (was, rev), "{open}: its times stay");
    }
}

/// A member's first message that begins "What happened:" is theirs, not the
/// hub's list: what it registered stays, however often the record opens.
#[test]
fn a_members_own_what_happened_stays_as_the_record_opens() {
    let disk = Disk::new("own-words");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");
    let words = "What happened: the press jammed";
    let titled = w.thread(Some(&launch), "Press");
    let auto: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&launch), ""))));
    // One the hub did write, beside them.
    let desk = w.thread(Some(&launch), "Parcel desk");
    for thread in [&titled, &auto] {
        w.ok(w.member(), send(thread, words));
    }
    assert_eq!(w.hub(wants(&desk)).unwrap().output, Output::Started);
    disk.registered_as(&desk, "short_desc", "Parcel desk", &told_line());
    let kept = |w: &World| [&titled, &auto].map(|t| (row(w, t).title, reg(w, t).unwrap(), history(w, t), events_about(w, t)));
    let was = kept(&w);
    assert_eq!((was[0].1.current_desc.as_str(), was[1].1.current_title.as_str()), (words, words), "the premise");
    for open in ["first", "again"] {
        disk.reopen(&mut w);
        assert_eq!(kept(&w), was, "{open}");
        assert_eq!(found(&w, &w.member(), "jammed").len(), 2, "{open}");
        assert_eq!(reg(&w, &desk).unwrap().current_desc, "Parcel desk", "{open}");
        assert_unquoted(&w, &desk);
    }
}

/// A member's first message may be written as the hub's list is: what it
/// registered stays, and the names cut from it and made of it. The hub's
/// beside it goes, though a member named that thread since; as does what an
/// older build took for typed of a message put back in the queue.
#[test]
fn a_members_own_list_of_what_happened_stays_as_the_record_opens() {
    let disk = Disk::new("own-list");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");
    let words = "What happened:\n- The press jammed on the walrus flyers, twice, and nobody knows where the spare roller went after the move";
    let line = words.replace('\n', " ");
    let by_hub = |w: &mut World, thread: &ThreadId, by: &str, title: &str| {
        w.store.apply(&Envelope::new(format!("{by}:{thread}"), Actor::Hub, rename(thread, title)), w.now).unwrap();
    };
    let untitled = |w: &mut World, project: Option<&ProjectId>| -> ThreadId { made(&w.ok(w.member(), Command::ThreadCreate(new_thread(project, "")))) };
    // In a project and at Home; the second not named by the model yet.
    let (named, quick, home) = (untitled(&mut w, Some(&launch)), untitled(&mut w, Some(&launch)), untitled(&mut w, None));
    for thread in [&named, &quick, &home] {
        w.ok(w.member(), send(thread, words));
        by_hub(&mut w, thread, "title", "What happened: - The press jammed on");
    }
    for thread in [&named, &quick] {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
    }
    for thread in [&named, &home] {
        by_hub(&mut w, thread, "title-model", "Mangled roller hunt");
    }
    // The hub's word, registered as its first turn started: one named by the
    // member since, so the event of that name is the member's.
    let (desk, renamed) = (w.thread(Some(&launch), "Parcel desk"), w.thread(Some(&launch), "Second desk"));
    for (thread, title) in [(&desk, "Parcel desk"), (&renamed, "Second desk")] {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
        disk.registered_as(thread, "short_desc", title, &told_line());
    }
    w.ok(w.member(), rename(&renamed, "Flyer run"));
    // Registered in a change of the member's, from a message put back.
    let back = w.thread(Some(&launch), "Third desk");
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(back.clone(), told_line(), w.member(), Vec::new(), None) })).unwrap();
    w.ok(w.member(), send(&back, "And the pelican"));
    disk.registered_as(&back, "short_desc", "And the pelican", &told_line());

    let kept = |w: &World| [&named, &quick, &home].map(|t| (row(w, t).title, reg(w, t).unwrap(), history(w, t), events_about(w, t)));
    let was = kept(&w);
    assert_eq!([&was[0].0, &was[1].0, &was[2].0], ["Mangled roller hunt", "What happened: - The press jammed on", "Mangled roller hunt"], "the premise");
    assert_eq!((&was[0].1.current_title, &was[0].1.current_desc), (&"Mangled roller hunt".to_owned(), &line), "the premise: its own words, under the model's name");
    for open in ["first", "again"] {
        disk.reopen(&mut w);
        assert_eq!(kept(&w), was, "{open}");
        assert_eq!(found(&w, &w.member(), "walrus").len(), 3, "{open}: still found by them");
        assert_eq!(found(&w, &w.member(), "mangled").len(), 2, "{open}: and by its name");
        for (thread, name) in [(&desk, "Parcel desk"), (&renamed, "Flyer run"), (&back, "Third desk")] {
            assert_unquoted(&w, thread);
            assert_eq!(reg(&w, thread).unwrap().current_desc, name, "{open}");
        }
    }

    // With the event of it let go of, the words alone cannot say whose.
    disk.raw().execute("DELETE FROM events WHERE row_id = ?1 AND kind = 'thread.registered'", [quick.as_str()]).unwrap();
    disk.reopen(&mut w);
    assert_eq!(reg(&w, &quick).unwrap().current_desc, "Untitled", "the safe side");
}

/// The words a member typed as the hub's list is stay when the history they
/// were registered in is let go of: what says they were typed is kept for
/// as long as the thread is. What the hub told a thread goes all the same,
/// a message put back in its queue with it; as do typed words of a build
/// that did not mark them, once nothing tells whose they were.
#[test]
fn typed_words_outlive_the_history_they_were_registered_in() {
    let disk = Disk::new("outlive");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");
    let words = "What happened:\n- The press jammed on the walrus flyers, twice, and the spare roller is gone";
    let line = words.replace('\n', " ");
    let untitled = |w: &mut World, project: Option<&ProjectId>| -> ThreadId { made(&w.ok(w.member(), Command::ThreadCreate(new_thread(project, "")))) };
    // Named from its words, by the member's hand, at Home, and one whose
    // message was edited into them; and one an older build registered.
    let (quick, home) = (untitled(&mut w, Some(&launch)), untitled(&mut w, None));
    let (titled, edited, unmarked) = (w.thread(Some(&launch), "Press"), w.thread(Some(&launch), "Flyers"), w.thread(Some(&launch), "Rollers"));
    let typed = [&quick, &home, &titled, &edited, &unmarked];
    for thread in typed {
        w.ok(w.member(), send(thread, if *thread == edited { "Look at the flyers" } else { words }));
    }
    let first = queued_ids(&w, &edited)[0].clone();
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: edited.clone(), message: first, text: words.into(), mentions: None }));
    // The hub's word, as an older build registered it: as a first turn
    // started, and from a message put back beside a member's.
    let (desk, back) = (w.thread(Some(&launch), "Parcel desk"), w.thread(Some(&launch), "Second desk"));
    assert_eq!(w.hub(wants(&desk)).unwrap().output, Output::Started);
    disk.registered_as(&desk, "short_desc", "Parcel desk", &told_line());
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(back.clone(), told_line(), w.member(), Vec::new(), None) })).unwrap();
    w.ok(w.member(), send(&back, "And the pelican"));
    disk.registered_as(&back, "short_desc", "And the pelican", &told_line());
    disk.unmark(&unmarked);

    let said = |w: &World, thread: &ThreadId| reg(w, thread).unwrap().current_desc;
    disk.reopen(&mut w);
    for thread in typed {
        assert_eq!(said(&w, thread), line, "with its history there, marked or not");
    }
    // As the hub does, a month on: the results of commands and the history
    // older than two weeks go, but each thread's newest event.
    for thread in typed.into_iter().chain([&desk, &back]) {
        w.ok(w.member(), send(thread, "And look at the boxes"));
    }
    w.thread(Some(&launch), "Later");
    w.pass(30 * 24 * 60 * MINUTE);
    w.thread(Some(&launch), "A month on");
    let kept = pill_record::Retention { commands_for: Some(pill_record::HISTORY_KEPT_FOR), history_per_row: 1, ..Default::default() };
    let pruned = w.store.prune(&kept, w.now).unwrap();
    assert!(pruned.commands > 0 && pruned.compacted > 0, "the premise: {pruned:?}");
    for (thread, stays) in [(&quick, true), (&home, true), (&titled, true), (&edited, true), (&unmarked, false), (&back, false), (&desk, false)] {
        let told = events_about(&w, thread);
        assert_eq!(told.iter().any(|e| e["typed"] == true), stays, "{told:?}");
        assert!(stays || told.is_empty(), "the premise: nothing tells whose words they were: {told:?}");
    }

    for open in ["first", "again"] {
        disk.reopen(&mut w);
        for thread in [&quick, &home, &titled, &edited] {
            assert_eq!(said(&w, thread), line, "{open}");
        }
        assert_eq!(found(&w, &w.member(), "walrus").len(), 4, "{open}: still found by them");
        for (thread, name) in [(&desk, "Parcel desk"), (&back, "Second desk"), (&unmarked, "Rollers")] {
            assert_unquoted(&w, thread);
            assert_eq!(said(&w, thread), name, "{open}");
        }
    }
}

/// Only a registration of words typed in its thread is marked so, by the
/// member or by a thread that answers for it: never one of the hub's words,
/// told or not, of a title, or of a message put back in the queue, nor one
/// somebody gave, nor the new name one takes.
#[test]
fn only_words_typed_in_a_thread_are_marked_so() {
    let mut w = World::new();
    let launch = runnable_project(&mut w, "Spring launch");
    let marks = |w: &World, thread: &ThreadId| events_about(w, thread).iter().filter(|e| e["seq"].is_u64()).map(|e| e["typed"] == true).collect::<Vec<_>>();
    let hive = hive_with(&mut w, &launch, &[]);

    let (his, hives) = (w.thread(Some(&launch), "His"), w.thread(Some(&launch), "Hive's"));
    w.ok(w.member(), send(&his, "What happened:\n- The press jammed"));
    w.ok(World::agent(&hive), send(&hives, "What happened:\n- The roller went"));
    assert_eq!((marks(&w, &his), marks(&w, &hives)), (vec![true], vec![true]));
    w.ok(w.member(), rename(&his, "Flyer run"));
    assert_eq!(marks(&w, &his), [true, false], "its new name");

    // Told an answer; sent by the hub; registered from its title.
    let (told, sent, bare) = (w.thread(Some(&launch), "Told"), w.thread(Some(&launch), "Sent"), w.thread(Some(&launch), "Bare"));
    told_an_answer(&mut w, &told);
    w.hub(send(&sent, "Review the launch wiki")).unwrap();
    // Put back as the member's: joined, it may be, with what the hub told.
    // Changing what waits registers nothing of it.
    let back = w.thread(Some(&launch), "Back");
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(back.clone(), told_line(), w.member(), Vec::new(), None) })).unwrap();
    let folded = queued_ids(&w, &back)[0].clone();
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: back.clone(), message: folded, text: format!("{} indeed", told_line()), mentions: None }));
    assert!(reg(&w, &back).is_none());
    for thread in [&told, &sent, &bare, &back] {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
        assert!(reg(&w, thread).is_some(), "registered as its first turn starts");
        assert_eq!(marks(&w, thread), [false]);
    }

    let own = w.thread(Some(&launch), "Own");
    w.ok(World::agent(&own), register(&own, "Own", "What happened: - in my words", &[]));
    assert_eq!(marks(&w, &own), [false], "given, not taken from a message");
}

/// What an older build writes after this one opened the record and found
/// nothing to take out is found on the next open; so is what stood in a
/// record from before the indexes that find it.
#[test]
fn what_an_older_build_writes_after_a_clean_open_is_put_right_on_the_next() {
    for indexed in [true, false] {
        let disk = Disk::new(if indexed { "written-since" } else { "before-indexes" });
        let mut w = disk.world();
        let launch = runnable_project(&mut w, "Spring launch");
        let (desk, named, press) = (w.thread(Some(&launch), "Parcel desk"), w.thread(Some(&launch), "Second desk"), w.thread(Some(&launch), "Press"));
        for thread in [&desk, &named, &press] {
            assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
        }
        let of = |w: &World, thread: &ThreadId| (row(w, thread).title, reg(w, thread), history(w, thread), events_about(w, thread));
        for _ in 0..2 {
            let was = of(&w, &desk);
            disk.reopen(&mut w);
            assert_eq!(of(&w, &desk), was, "nothing to take out");
        }

        // One quoted by its registration, one by its name alone. The
        // revision stands: it is the row that is looked at, not when it was
        // written.
        if !indexed {
            disk.raw().execute_batch("DROP INDEX r_thread_j11; DROP INDEX idx_treg_hist_told;").unwrap();
        }
        disk.registered_as(&desk, "short_desc", "Parcel desk", &told_line());
        disk.raw().execute("UPDATE r_thread SET body = json_set(body, '$.title', ?2, '$.named_by', 'auto') WHERE id = ?1", [named.as_str(), &told_line()]).unwrap();
        let untouched = of(&w, &press);
        for open in ["first", "again"] {
            disk.reopen(&mut w);
            assert_unquoted(&w, &desk);
            assert_eq!(reg(&w, &desk).unwrap().current_desc, "Parcel desk", "{open}, indexed: {indexed}");
            assert_eq!(row(&w, &named).title, "Untitled", "{open}, indexed: {indexed}");
            assert_eq!(of(&w, &press), untouched, "{open}, indexed: {indexed}");
        }
    }
}

/// Registered from the hub's word with no name of its own, then named: the
/// name went over the title in the registration, while the event of its first
/// revision still quoted the ask. That goes too, though a title is cut
/// shorter than the description, so neither is found by the other.
#[test]
fn the_event_of_a_registration_renamed_since_is_put_right_on_open() {
    let disk = Disk::new("renamed-since");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");
    let desk = w.thread(Some(&launch), "Parcel desk");
    assert_eq!(w.hub(wants(&desk)).unwrap().output, Output::Started);
    let cut = "What happened: - The member answered your ask \u{201c}Embargoed parcel\u{2026}";
    disk.registered_as(&desk, "title", "Parcel desk", cut);
    disk.registered_as(&desk, "short_desc", "Parcel desk", &told_line());
    w.ok(w.member(), rename(&desk, "Flyer run"));
    assert_eq!(history(&w, &desk)[0].title, "Flyer run", "the premise: renamed in place");
    assert!(events_about(&w, &desk).iter().any(|e| e["title"].as_str().is_some_and(|t| t.contains("Embargoed"))), "the premise: its event was not");
    for open in ["first", "again"] {
        disk.reopen(&mut w);
        assert_unquoted(&w, &desk);
        let now = reg(&w, &desk).unwrap();
        assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), row(&w, &desk).title.as_str()), ("Flyer run", "Flyer run", "Flyer run"), "{open}");
    }
}

/// An older build named a thread from what the hub told it, then by the
/// small model from the same words: both names go, from the thread, its
/// registration and the events, for a thread outside any project too. A
/// name the member gave since stays, as does one the model made of anyone's
/// own words.
#[test]
fn a_name_an_older_build_made_of_the_hubs_word_is_put_right_on_open() {
    let disk = Disk::new("names");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");
    let (told, made_of_it) = ("What happened: - Embargoed parcel answered", "Choose the quokka courier");
    // As the hub's runner names a thread on its first turn.
    let named = |w: &mut World, thread: &ThreadId, by: &str, title: &str| {
        w.store.apply(&Envelope::new(format!("{by}:{thread}"), Actor::Hub, rename(thread, title)), w.now).unwrap();
    };
    let untitled = |w: &mut World, project: Option<&ProjectId>| -> ThreadId { made(&w.ok(w.member(), Command::ThreadCreate(new_thread(project, "")))) };
    // Quoted by its registration, its name and the model's.
    let desk = w.thread(Some(&launch), "Parcel desk");
    assert_eq!(w.hub(wants(&desk)).unwrap().output, Output::Started);
    for field in ["title", "short_desc"] {
        disk.registered_as(&desk, field, "Parcel desk", &told_line());
    }
    disk.raw().execute("UPDATE r_thread SET body = json_set(body, '$.title', '', '$.named_by', 'auto') WHERE id = ?1", [desk.as_str()]).unwrap();
    // Its name alone, still the first; the model's; and the member's since.
    let (first, home, his) = (untitled(&mut w, Some(&launch)), untitled(&mut w, None), untitled(&mut w, None));
    for thread in [&desk, &first, &home, &his] {
        named(&mut w, thread, "title", told);
    }
    for thread in [&desk, &home, &his] {
        named(&mut w, thread, "title-model", made_of_it);
    }
    w.ok(w.member(), rename(&his, "Mine"));
    // Nothing of the hub's word in it.
    let press = untitled(&mut w, Some(&launch));
    w.ok(w.member(), send(&press, "can you fix the walrus press"));
    named(&mut w, &press, "title-model", "Fix the walrus press");
    assert!(reg(&w, &desk).unwrap().current_title.contains("quokka"), "the premise: the registration took the model's name");
    let rev = w.store.revision();

    for open in ["first", "again"] {
        disk.reopen(&mut w);
        for thread in [&desk, &first, &home, &his] {
            assert_unquoted(&w, thread);
            let said = format!("{} {:?}", row(&w, thread).title, events_about(&w, thread));
            assert!(SECRETS.iter().all(|word| !said.contains(word)) && !said.contains("What happened"), "{open}: {said}");
        }
        assert_eq!([&desk, &first, &home, &his, &press].map(|t| row(&w, t).title), ["Untitled", "Untitled", "Untitled", "Mine", "Fix the walrus press"], "{open}");
        let now = reg(&w, &desk).unwrap();
        assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Untitled", "Untitled"), "{open}: never the model's name in its place");
        assert_eq!(reg(&w, &press).unwrap().current_title, "Fix the walrus press", "{open}");
        assert_eq!(w.store.revision(), rev, "{open}");
    }
}

/// A job or a setting refused as its yes was weighed again is told with no
/// "What happened:" over it: known by its own words. And an opening cut so
/// that the asks are all that is left gives way whole, never to nothing.
#[test]
fn a_refused_job_and_an_opening_of_asks_alone_give_way_to_the_title_on_open() {
    let disk = Disk::new("refused");
    let mut w = disk.world();
    let launch = runnable_project(&mut w, "Spring launch");
    let job = "The job you asked for (`send Embargoed pangolin`) did not start: it could no longer be run as you asked it (quokka gone). Do not wait on its output; call `job_start` again once you\u{2026}";
    let change = "Your change (`role.update`) was not made: it could no longer be done as you asked it (the quokka is gone). Do not count on it; ask again once you have fixed what stopped it.";
    let asks = "Approved (its gated action may go ahead, within any note): - Embargoed pangolin (`ask_1`), for `deploy`; with: the quokka";
    let each: Vec<(ThreadId, String)> = [("Job desk", job), ("Role desk", change), ("Ask desk", asks)]
        .into_iter()
        .map(|(title, quoted)| {
            let thread = w.thread(Some(&launch), title);
            assert_eq!(w.hub(wants(&thread)).unwrap().output, Output::Started);
            disk.registered_as(&thread, "short_desc", title, quoted);
            (thread, title.to_owned())
        })
        .collect();
    // The member's, of a job of theirs.
    let own = w.thread(Some(&launch), "Own");
    w.ok(w.member(), send(&own, "The job you asked for (`make`) worked on the walrus"));
    for open in ["first", "again"] {
        disk.reopen(&mut w);
        for (thread, title) in &each {
            assert_unquoted(&w, thread);
            let now = reg(&w, thread).unwrap();
            assert_eq!((&now.current_title, &now.current_desc), (title, title), "{open}");
        }
        assert_eq!(reg(&w, &own).unwrap().current_desc, "The job you asked for (`make`) worked on the walrus", "{open}");
    }
}

/// What a told answer reads as in a registration, as an older build kept it.
fn told_line() -> String {
    format!("What happened: - The member answered your ask \u{201c}Embargoed parcel\u{201d}: - {QUESTION}: \"{ANSWERED}\"")
}

/// The details of the events that told of `thread`'s name and registration.
fn events_about(w: &World, thread: &ThreadId) -> Vec<serde_json::Value> {
    let told = [EventKind::ThreadRegistered, EventKind::ThreadRenamed];
    w.store.events_since(Revision::ZERO).unwrap().into_iter().filter(|e| told.contains(&e.kind) && e.row.id == thread.as_str()).map(|e| e.detail).collect()
}

/// A record on disk, for a test to write what an older build left in it and
/// open it again. Its folder goes as this is dropped.
struct Disk(std::path::PathBuf);

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Disk {
    fn new(tag: &str) -> Disk {
        let dir = std::env::temp_dir().join(format!("pill-unquote-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Disk(dir)
    }

    fn path(&self) -> std::path::PathBuf {
        self.0.join("record.db")
    }

    fn world(&self) -> World {
        World::with(pill_record::SqliteStore::open(self.path()).unwrap())
    }

    fn raw(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.path()).unwrap()
    }

    fn reopen(&self, w: &mut World) {
        w.store = pill_record::SqliteStore::open(self.path()).unwrap();
    }

    /// The event of `thread`'s registration as a build that did not say
    /// whose words it took wrote it.
    fn unmark(&self, thread: &ThreadId) {
        self.raw().execute("UPDATE events SET detail = json_remove(detail, '$.typed') WHERE row_id = ?1 AND kind = 'thread.registered'", [thread.as_str()]).unwrap();
    }

    /// Writes `text` over `was` wherever `thread`'s registration keeps
    /// `field`: its history, the search, the event, what it says now. As an
    /// older build did: it marked no event typed.
    fn registered_as(&self, thread: &ThreadId, field: &str, was: &str, text: &str) {
        self.unmark(thread);
        let raw = self.raw();
        let current = if field == "title" { "current_title" } else { "current_desc" };
        for sql in [
            format!("UPDATE thread_registry_fts SET {field} = ?3 WHERE thread_id = ?1 AND {field} = ?2"),
            format!("UPDATE thread_registry_history SET {field} = ?3 WHERE thread_id = ?1 AND {field} = ?2"),
            format!("UPDATE events SET detail = json_set(detail, '$.{field}', ?3) WHERE row_id = ?1 AND kind = 'thread.registered' AND json_extract(detail, '$.{field}') = ?2"),
        ] {
            assert!(raw.execute(&sql, [thread.as_str(), was, text]).unwrap() > 0, "{sql}");
        }
        raw.execute(&format!("UPDATE thread_registry SET {current} = ?3 WHERE thread_id = ?1 AND {current} = ?2"), [thread.as_str(), was, text]).unwrap();
    }
}
