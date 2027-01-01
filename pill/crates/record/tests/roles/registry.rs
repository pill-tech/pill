//! Stories about the thread work registry: a thread says what it is doing
//! in a few strict characters, every change is kept, its lineage is the
//! record's own, its registration follows its thread wherever the thread
//! goes, and a running thread is reminded once an hour when it is stale.
//!
//! Run with `cargo test -p pill-record --test roles registry::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::*;
use pill_proto::*;
use pill_record::RegistrationSummary;

fn register(thread: &ThreadId, title: &str, desc: &str, paths: &[&str]) -> Command {
    Command::ThreadRegister(ThreadRegister {
        thread: Some(thread.clone()),
        title: title.into(),
        short_desc: desc.into(),
        focus_paths: Some(paths.iter().map(|p| p.to_string()).collect()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    })
}

fn reg(w: &World, thread: &ThreadId) -> ThreadRegistration {
    w.store.registration(thread).unwrap().expect("the thread is registered")
}

fn history(w: &World, thread: &ThreadId) -> Vec<ThreadRegRevision> {
    w.store.registration_history(thread).unwrap()
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn index(w: &World, by: &Actor, args: serde_json::Value) -> ThreadsIndex {
    let args: ThreadsIndexArgs = serde_json::from_value(args).unwrap();
    w.store.threads_index(by, &args, w.now).unwrap()
}

fn ids(index: &ThreadsIndex) -> Vec<ThreadId> {
    index.threads.iter().map(|t| t.thread.clone()).collect()
}

fn invalid(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::Invalid { .. })
}

fn helper_of(w: &mut World, project: &ProjectId, parent: &ThreadId, parent_as: ParentAs, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    let by = match parent_as {
        ParentAs::Helper => World::agent(parent),
        ParentAs::Handoff | ParentAs::Fork => w.member(),
    };
    made(&w.ok(by, Command::ThreadCreate(create)))
}

#[test]
fn what_a_thread_registers_is_counted_in_characters_and_a_long_description_is_cut() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);

    // 180 characters of two bytes each pass whole; 181 are cut to fit,
    // never mid-character, and the answer says so.
    let at_most = "é".repeat(MAX_REG_DESC_CHARS);
    let whole = w.ok(me.clone(), register(&worker, "Gateway pick", &at_most, &[]));
    assert!(matches!(&whole.output, Output::Registered { note: None, .. }), "{:?}", whole.output);
    assert_eq!(reg(&w, &worker).current_desc.chars().count(), 180);
    let over = w.ok(me.clone(), register(&worker, "Gateway pick", &format!("{at_most}é"), &[]));
    let Output::Registered { note: Some(note), .. } = &over.output else { panic!("{:?}", over.output) };
    assert!(note.contains("181") && note.contains("180"), "{note}");
    let cut = reg(&w, &worker).current_desc;
    assert!(cut.chars().count() <= MAX_REG_DESC_CHARS && cut.ends_with("é…"), "{cut}");
    // One whose 180th character falls inside a word is cut before that word.
    let words = "reading ".repeat(25);
    let over = w.ok(me.clone(), register(&worker, "Gateway pick", &words, &[]));
    assert!(matches!(&over.output, Output::Registered { note: Some(note), .. } if note.contains("180")), "{:?}", over.output);
    let cut = reg(&w, &worker).current_desc;
    let kept = cut.strip_suffix('…').expect("says it was cut").trim_end();
    assert!(cut.chars().count() <= MAX_REG_DESC_CHARS && kept.split(' ').all(|word| word == "reading"), "{cut}");
    // Titles: 80 pass whole; 81 are cut to fit (Hill-Climb 13A-2), the
    // answer saying so and naming the title kept; a refusal changes nothing.
    let whole = w.ok(me.clone(), register(&worker, &"日".repeat(80), "Short.", &[]));
    assert!(matches!(&whole.output, Output::Registered { note: None, .. }), "{:?}", whole.output);
    let over = w.ok(me.clone(), register(&worker, &"日".repeat(81), "Short.", &[]));
    let kept = format!("{}…", "日".repeat(79));
    let Output::Registered { note: Some(note), .. } = &over.output else { panic!("{:?}", over.output) };
    assert!(note.contains("`title`") && note.contains("81") && note.contains(&kept), "{note}");
    assert_eq!(reg(&w, &worker).current_title, kept);
    w.ok(me.clone(), register(&worker, &"日".repeat(80), "Short.", &[]));
    // A blank title or description on an update is left out: the registered
    // one stays.
    w.ok(me.clone(), register(&worker, " \n\t", "Short.", &[]));
    w.ok(me.clone(), register(&worker, "", "   ", &[]));
    assert_eq!(reg(&w, &worker).current_title, "日".repeat(80));
    assert_eq!(reg(&w, &worker).current_desc, "Short.");
    // Paths: at most 12, each at most 120, none empty; repeats dropped in order.
    let thirteen: Vec<String> = (0..13).map(|n| format!("crates/c{n}.rs")).collect();
    let thirteen: Vec<&str> = thirteen.iter().map(String::as_str).collect();
    assert!(invalid(&w.refused(me.clone(), register(&worker, "T", "D", &thirteen))));
    assert!(invalid(&w.refused(me.clone(), register(&worker, "T", "D", &[&"p".repeat(121)]))));
    assert!(invalid(&w.refused(me.clone(), register(&worker, "T", "D", &[" "]))));
    let mut note = register(&worker, "T", "D", &[]);
    if let Command::ThreadRegister(a) = &mut note {
        a.lineage_note = Some("n".repeat(121));
    }
    assert!(invalid(&w.refused(me.clone(), note)));
    // Breaks and tabs inside are one space; nothing outside.
    w.ok(
        me,
        register(&worker, "  Fix the\r\n gateway\tpick  ", "Restrict pick\n\nto eligible accounts. ", &["crates/a/src/lib.rs", " crates/a/src/lib.rs ", "crates/b/src/lib.rs"]),
    );
    let now = reg(&w, &worker);
    assert_eq!(now.current_title, "Fix the gateway pick");
    assert_eq!(now.current_desc, "Restrict pick to eligible accounts.");
    assert_eq!(now.focus_paths, ["crates/a/src/lib.rs", "crates/b/src/lib.rs"]);
}

#[test]
fn lineage_is_worked_out_from_the_threads_and_cannot_be_claimed() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    let helper = helper_of(&mut w, &launch, &worker, ParentAs::Helper, "Helper");
    let handoff = helper_of(&mut w, &launch, &helper, ParentAs::Handoff, "Handoff");
    for (thread, title) in [(&hive, "Hive"), (&worker, "Worker"), (&helper, "Helper"), (&handoff, "Handoff")] {
        w.ok(w.member(), register(thread, title, &format!("{title} does its part."), &[]));
    }

    let root = reg(&w, &hive).lineage;
    assert_eq!((root.root.clone(), root.parent.clone(), root.depth), (hive.clone(), None, 0));
    assert!(root.ancestors.is_empty());
    assert_eq!(root.origin_kind, "member");

    let of_worker = reg(&w, &worker).lineage;
    assert_eq!(of_worker.root, hive);
    assert_eq!(of_worker.parent, Some(hive.clone()));
    assert_eq!(of_worker.parent_as, None, "started from Hive, not a helper");
    assert_eq!((of_worker.ancestors.clone(), of_worker.depth), (vec![hive.clone()], 1));
    assert_eq!(of_worker.origin_kind, "thread");
    assert_eq!(of_worker.role, row(&w, &worker).role);

    let of_helper = reg(&w, &helper).lineage;
    assert_eq!((of_helper.parent.clone(), of_helper.parent_as), (Some(worker.clone()), Some(ParentAs::Helper)));
    assert_eq!((of_helper.ancestors.clone(), of_helper.depth), (vec![hive.clone(), worker.clone()], 2));

    let of_handoff = reg(&w, &handoff).lineage;
    assert_eq!(of_handoff.root, hive);
    assert_eq!((of_handoff.parent.clone(), of_handoff.parent_as), (Some(helper.clone()), Some(ParentAs::Handoff)));
    assert_eq!(of_handoff.ancestors, [hive.clone(), worker.clone(), helper.clone()]);
    assert_eq!(of_handoff.depth, 3);

    // What the agent says of its lineage is a note beside it, never its ids.
    let mut said = register(&helper, "Helper", "Helper does its part.", &[]);
    if let Command::ThreadRegister(a) = &mut said {
        a.lineage_note = Some("Spun off to split the pick tests".into());
    }
    w.ok(World::agent(&helper), said);
    let noted = reg(&w, &helper).lineage;
    assert_eq!(noted.note.as_deref(), Some("Spun off to split the pick tests"));
    assert_eq!(noted.ancestors, [hive.clone(), worker.clone()]);

    // Who may register whom: itself, those it started, Hive any of its
    // project's; a sibling none.
    let sibling = w.thread(Some(&launch), "Sibling");
    let no = w.refused(World::agent(&sibling), register(&worker, "Not mine", "Not mine.", &[]));
    assert!(matches!(no, Rejected::NotAllowed { .. }), "{no:?}");
    w.ok(World::agent(&worker), register(&handoff, "Handoff", "Registered by the thread two up.", &[]));
    w.ok(World::agent(&hive), register(&sibling, "Sibling", "Registered by Hive.", &[]));
    let other = w.project("Taxes");
    let elsewhere = w.thread(Some(&other), "Elsewhere");
    assert!(matches!(
        w.refused(World::agent(&hive), register(&elsewhere, "No", "Another project's Hive.", &[])),
        Rejected::NotAllowed { .. }
    ));
    // A thread with no thread named registers itself; the member must name one.
    let mut own = register(&sibling, "Sibling", "By itself.", &[]);
    if let Command::ThreadRegister(a) = &mut own {
        a.thread = None;
    }
    w.ok(World::agent(&sibling), own.clone());
    assert!(invalid(&w.refused(w.member(), own)));
}

#[test]
fn a_change_is_a_revision_and_the_same_fields_again_only_confirm() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);
    let first = w.ok(me.clone(), register(&worker, "Reach types", "Defining reach rows.", &["crates/proto/src/rows.rs"]));
    assert_eq!(first.output, Output::Registered { thread: worker.clone(), seq: 1, changed: true, note: None });
    assert_eq!(events_of(&first.events, EventKind::ThreadRegistered)[0].detail["reason"], "initial");
    let registered = reg(&w, &worker);
    assert_eq!(registered.revision_count, 1);
    assert_eq!(registered.registered_at, w.now);

    w.pass(20 * MINUTE);
    let again = w.ok(me.clone(), register(&worker, "Reach types", "Defining reach rows.", &["crates/proto/src/rows.rs"]));
    assert_eq!(again.output, Output::Registered { thread: worker.clone(), seq: 1, changed: false, note: None });
    let confirmed = reg(&w, &worker);
    assert_eq!(confirmed.verified_at, w.now);
    assert_eq!(confirmed.updated_at, registered.updated_at, "a confirmation is not an update");
    assert_eq!(history(&w, &worker).len(), 1, "no second revision of the same fields");

    w.pass(20 * MINUTE);
    let moved = w.ok(me.clone(), register(&worker, "Placement filter", "Replacing placement fallbacks.", &["crates/record/src/hub.rs"]));
    assert_eq!(moved.output, Output::Registered { thread: worker.clone(), seq: 2, changed: true, note: None });
    assert_eq!(events_of(&moved.events, EventKind::ThreadRegistered)[0].detail["reason"], "update");
    let all = history(&w, &worker);
    assert_eq!(all.iter().map(|r| (r.seq, r.title.as_str())).collect::<Vec<_>>(), [(1, "Reach types"), (2, "Placement filter")]);
    assert_eq!(all[1].reason, RegReason::Update);
    assert_eq!(all[0].by, me);
    let now = reg(&w, &worker);
    assert_eq!((now.revision_count, now.updated_at, now.registered_at), (2, w.now, registered.registered_at));

    // An hourly confirmation says so.
    let mut hourly = register(&worker, "Placement filter", "Now on the gateway too.", &[]);
    if let Command::ThreadRegister(a) = &mut hourly {
        a.reason = Some(RegReason::HourlyRefresh);
    }
    w.ok(me, hourly);
    assert_eq!(history(&w, &worker)[2].reason, RegReason::HourlyRefresh);

    // The words of the first revision still find the thread.
    let found = index(&w, &w.member(), serde_json::json!({ "query": "reach rows", "all_projects": true, "include_history": true }));
    assert_eq!(ids(&found), std::slice::from_ref(&worker));
    assert_eq!(found.threads[0].current.title, "Placement filter");
    assert_eq!(found.threads[0].history.iter().map(|r| r.seq).collect::<Vec<_>>(), [2, 1], "newest first");
    assert_eq!(found.threads[0].history_total, 3);
    // And a path it named only then.
    let by_path = index(&w, &w.member(), serde_json::json!({ "paths": ["crates/proto"], "all_projects": true }));
    assert_eq!(ids(&by_path), [worker]);
}

/// HM-11b follow-up: `focus_paths` left out (or `null`) keeps the paths
/// registered, `[]` clears them and a list replaces them; a first
/// registration that leaves them out has none.
#[test]
fn focus_paths_left_out_stay_an_empty_list_clears_them_and_a_list_replaces_them() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);
    let sent = |args: serde_json::Value| Command::ThreadRegister(serde_json::from_value(args).unwrap());
    let paths = |w: &World| reg(w, &worker).focus_paths;

    // On the wire: left out and `null` are `None`, `[]` is `Some([])`.
    let Command::ThreadRegister(left_out) = sent(serde_json::json!({ "short_desc": "d" })) else { unreachable!() };
    let Command::ThreadRegister(null) = sent(serde_json::json!({ "short_desc": "d", "focus_paths": null })) else { unreachable!() };
    let Command::ThreadRegister(empty) = sent(serde_json::json!({ "short_desc": "d", "focus_paths": [] })) else { unreachable!() };
    assert_eq!((left_out.focus_paths, null.focus_paths, empty.focus_paths), (None, None, Some(Vec::new())));
    // And left out again when sent back: never a `null` or `[]` of its own.
    let wire = serde_json::to_value(ThreadRegister { focus_paths: None, ..sent_register(&worker) }).unwrap();
    assert!(wire.get("focus_paths").is_none(), "{wire}");
    let wire = serde_json::to_value(ThreadRegister { focus_paths: Some(Vec::new()), ..sent_register(&worker) }).unwrap();
    assert_eq!(wire["focus_paths"], serde_json::json!([]), "{wire}");

    // A first registration that leaves them out has none.
    w.ok(me.clone(), sent(serde_json::json!({ "thread": worker, "title": "Reach types", "short_desc": "Defining reach rows." })));
    assert!(paths(&w).is_empty());

    // A list replaces them.
    w.ok(me.clone(), register(&worker, "Reach types", "Defining reach rows.", &["crates/proto/src/rows.rs", "crates/proto/src/reach.rs"]));
    assert_eq!(paths(&w), ["crates/proto/src/rows.rs", "crates/proto/src/reach.rs"]);

    // Left out: the words move, the paths stay.
    let moved = w.ok(me.clone(), sent(serde_json::json!({ "thread": worker, "short_desc": "Now the reach filters." })));
    assert_eq!(moved.output, Output::Registered { thread: worker.clone(), seq: 3, changed: true, note: None });
    assert_eq!((reg(&w, &worker).current_desc, paths(&w)), ("Now the reach filters.".to_owned(), vec!["crates/proto/src/rows.rs".to_owned(), "crates/proto/src/reach.rs".to_owned()]));
    // `null` too; and the same words with them left out only confirm.
    let again = w.ok(me.clone(), sent(serde_json::json!({ "thread": worker, "short_desc": "Now the reach filters.", "focus_paths": null })));
    assert_eq!(again.output, Output::Registered { thread: worker.clone(), seq: 3, changed: false, note: None });
    assert_eq!(paths(&w).len(), 2);

    // Another list replaces them whole.
    w.ok(me.clone(), register(&worker, "Reach types", "Now the reach filters.", &["crates/record/src/reach.rs"]));
    assert_eq!(paths(&w), ["crates/record/src/reach.rs"]);

    // `[]` clears them.
    let cleared = w.ok(me.clone(), register(&worker, "Reach types", "Now the reach filters.", &[]));
    assert_eq!(cleared.output, Output::Registered { thread: worker.clone(), seq: 5, changed: true, note: None });
    assert!(paths(&w).is_empty());
    let all = history(&w, &worker);
    assert_eq!(all.iter().map(|r| r.focus_paths.len()).collect::<Vec<_>>(), [0, 2, 2, 1, 0]);

    // A path refused is refused whether or not paths were registered: only
    // those kept go unchecked.
    let refused = w.refused(me, register(&worker, "Reach types", "Now the reach filters.", &["crates/hub"]));
    assert!(invalid(&refused), "{refused:?}");
    assert!(paths(&w).is_empty());
}

/// Hill-Climb 5B: an update with no `short_desc` (or a blank one) keeps the
/// one registered, as it does its title; the first registration needs one.
#[test]
fn an_update_with_no_short_desc_keeps_the_one_registered() {
    let mut w = World::new();
    let loose = made::<ThreadId>(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Loose"))));
    assert!(w.store.registration(&loose).unwrap().is_none(), "the premise: not registered yet");
    let refused = w.refused(w.member(), register(&loose, "Loose ends", "", &[]));
    assert!(invalid(&refused) && refused.to_string().contains("short_desc needed on first register"), "{refused:?}");
    assert!(w.store.registration(&loose).unwrap().is_none());

    w.ok(w.member(), register(&loose, "Loose ends", "Tidying what is left.", &["docs/loose-ends.md"]));
    let sent: ThreadRegister = serde_json::from_value(serde_json::json!({ "thread": loose, "focus_paths": ["docs/more.md"] })).unwrap();
    w.pass(MINUTE);
    w.ok(w.member(), Command::ThreadRegister(sent));
    let now = reg(&w, &loose);
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), now.focus_paths.clone()), ("Loose ends", "Tidying what is left.", vec!["docs/more.md".to_owned()]));
    assert_eq!(history(&w, &loose).len(), 2);
    // A title alone keeps it, and the paths.
    let sent: ThreadRegister = serde_json::from_value(serde_json::json!({ "thread": loose, "title": "Loose ends, still" })).unwrap();
    w.ok(w.member(), Command::ThreadRegister(sent));
    let now = reg(&w, &loose);
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), now.focus_paths.clone()), ("Loose ends, still", "Tidying what is left.", vec!["docs/more.md".to_owned()]));
    // `null` and a blank keep it too; words replace it.
    let sent: ThreadRegister = serde_json::from_value(serde_json::json!({ "thread": loose, "short_desc": null, "title": "Looser ends" })).unwrap();
    w.ok(w.member(), Command::ThreadRegister(sent));
    assert_eq!((reg(&w, &loose).current_title.as_str(), reg(&w, &loose).current_desc.as_str()), ("Looser ends", "Tidying what is left."));
    w.ok(w.member(), register(&loose, " ", " \n", &[]));
    assert_eq!(reg(&w, &loose).current_desc, "Tidying what is left.");
    w.ok(w.member(), register(&loose, "", "All tidy.", &[]));
    assert_eq!((reg(&w, &loose).current_title.as_str(), reg(&w, &loose).current_desc.as_str()), ("Looser ends", "All tidy."));
}

fn sent_register(thread: &ThreadId) -> ThreadRegister {
    let Command::ThreadRegister(a) = register(thread, "T", "d", &[]) else { unreachable!() };
    a
}

#[test]
fn the_members_name_for_a_thread_is_never_written_over() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let named = w.thread(Some(&launch), "First name");
    let free = w.thread(Some(&launch), "First name");
    w.ok(w.member(), Command::ThreadRename(ThreadRename { thread: named.clone(), title: "The member's name".into() }));

    w.ok(World::agent(&named), register(&named, "Agent work title", "What the agent does.", &[]));
    w.ok(World::agent(&free), register(&free, "Agent work title", "What the agent does.", &[]));
    assert_eq!(row(&w, &named).title, "The member's name");
    assert_eq!(row(&w, &named).named_by, NamedBy::Member);
    assert_eq!(reg(&w, &named).current_title, "Agent work title");
    assert_eq!(row(&w, &free).title, "Agent work title");
    assert_eq!(row(&w, &free).named_by, NamedBy::Hive);
}

#[test]
fn a_registration_follows_its_thread_through_archive_move_and_links() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    let outcome = w.outcome(&launch, "Ship it");
    let loose = made::<ThreadId>(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Loose"))));
    w.ok(w.member(), register(&loose, "Loose ends", "Tidying what is left.", &["docs/loose-ends.md"]));
    assert_eq!(reg(&w, &loose).state, "asleep");

    // Archived: finished; back: not.
    w.pass(MINUTE);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: loose.clone() }));
    let done = reg(&w, &loose);
    assert_eq!((done.state.as_str(), done.finished_at), ("archived", Some(w.now)));
    w.pass(MINUTE);
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: loose.clone() }));
    let back = reg(&w, &loose);
    assert_eq!((back.state.as_str(), back.finished_at), ("asleep", None));

    // Moved into a project, then to another: the project goes with it, its
    // history's too.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: loose.clone(), project: Some(launch.clone()) }));
    assert_eq!(reg(&w, &loose).project, Some(launch.clone()));
    assert_eq!(reg(&w, &loose).lineage.role, row(&w, &loose).role, "a discussion with Hive now");
    w.ok(w.member(), Command::ThreadLink(ThreadLink { thread: loose.clone(), outcome: outcome.clone(), on: true }));
    assert_eq!(reg(&w, &loose).lineage.outcomes, std::slice::from_ref(&outcome));
    let linked = index(&w, &w.member(), serde_json::json!({ "outcome": outcome, "project": launch }));
    assert_eq!(ids(&linked), std::slice::from_ref(&loose));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: loose.clone(), project: Some(taxes.clone()) }));
    assert_eq!(reg(&w, &loose).project, Some(taxes.clone()));
    assert!(reg(&w, &loose).lineage.outcomes.is_empty(), "its links were to the project it left");
    let there = index(&w, &w.member(), serde_json::json!({ "project": taxes, "query": "tidying" }));
    assert_eq!(ids(&there), std::slice::from_ref(&loose), "found by its words in the project it is in now");
    assert!(ids(&index(&w, &w.member(), serde_json::json!({ "project": launch }))).is_empty());

    // Its project put in a compartment: the copy says so.
    let client = made::<CompartmentId>(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A".into(), sealed: false }),
    ));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: taxes.clone(), compartment: Some(client.clone()) }));
    assert_eq!(reg(&w, &loose).compartment, Some(client));

    // Removed: finished, and in nobody's index.
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: loose.clone() }.into()));
    let removed = reg(&w, &loose);
    assert_eq!(removed.state, "removed");
    assert!(removed.finished_at.is_some());
    assert!(ids(&index(&w, &w.member(), serde_json::json!({ "all_projects": true }))).is_empty());
}

#[test]
fn a_thread_made_with_its_registration_has_it_in_the_same_step() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut create = new_thread(Some(&launch), "Gateway pick");
    create.role = Some(workhorse.clone());
    create.short_desc = Some("Restrict pick to eligible accounts.".into());
    create.focus_paths = vec!["crates/gateway/src/pick.rs".into()];
    let made_now = w.ok(World::agent(&hive), Command::ThreadCreate(create.clone()));
    let thread: ThreadId = made(&made_now);
    assert_eq!(events_of(&made_now.events, EventKind::ThreadRegistered).len(), 1);
    let now = reg(&w, &thread);
    assert_eq!((now.current_title.as_str(), now.revision_count), ("Gateway pick", 1));
    assert_eq!(now.focus_paths, ["crates/gateway/src/pick.rs"]);
    assert_eq!(now.lineage.parent, Some(hive.clone()));
    assert_eq!(history(&w, &thread)[0].reason, RegReason::Initial);

    // A title over 80 made with its registration is cut at a word, never
    // refused (Hill-Climb 13A-2): the registration and the thread's title
    // the cut one, within 80.
    let mut long = new_thread(Some(&launch), "Hill-Climb Wave 13A-2: board_read channel and threads assertion, title word-clip and more");
    assert!(long.title.chars().count() > MAX_REG_TITLE_CHARS);
    long.role = Some(workhorse.clone());
    long.short_desc = Some("Ergonomics wave.".into());
    let long_made: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(long)));
    let now = reg(&w, &long_made);
    assert!(now.current_title.chars().count() <= MAX_REG_TITLE_CHARS && now.current_title.ends_with("title…"), "{}", now.current_title);
    assert_eq!(w.store.find::<Thread>(long_made.as_str()).unwrap().unwrap().title, now.current_title);

    // A registration that does not pass refuses the thread whole.
    let before = w.store.all::<Thread>().unwrap().len();
    create.short_desc = Some("x".repeat(181));
    assert!(invalid(&w.refused(World::agent(&hive), Command::ThreadCreate(create.clone()))));
    create.short_desc = None;
    assert!(invalid(&w.refused(World::agent(&hive), Command::ThreadCreate(create.clone()))), "paths go with a description");
    create.focus_paths.clear();
    create.title = String::new();
    create.short_desc = Some("No title.".into());
    assert!(invalid(&w.refused(World::agent(&hive), Command::ThreadCreate(create))));
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before);
}

fn running(w: &mut World, project: &ProjectId, title: &str) -> ThreadId {
    let thread = w.thread(Some(project), title);
    let started = w
        .hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false }))
        .unwrap();
    assert_eq!(started.output, Output::Started);
    thread
}

fn steered(events: &[Event], thread: &ThreadId) -> Vec<String> {
    events_of(events, EventKind::ThreadSteered)
        .into_iter()
        .filter(|e| e.row.id == thread.as_str())
        .map(|e| e.detail["text"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_running_thread_is_reminded_once_an_hour_and_an_idle_one_never_woken() {
    let mut w = World::new();
    let office = w.place("The office machine", 4);
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: launch.clone(),
            threads: Some(vec![PlaceSwitch { place: office, on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    let busy = running(&mut w, &launch, "Busy");
    w.ok(World::agent(&busy), register(&busy, "Gateway pick", "Restricting pick.", &[]));
    // No title and nothing waiting: nothing to register it from as its
    // first turn starts, so it stays unregistered.
    let unregistered = running(&mut w, &launch, "");
    assert!(w.store.registration(&unregistered).unwrap().is_none());
    let idle = w.thread(Some(&launch), "Idle");
    w.ok(World::agent(&idle), register(&idle, "Idle work", "Waiting on the member.", &[]));
    let snoozed = running(&mut w, &launch, "Snoozed");
    w.ok(World::agent(&snoozed), register(&snoozed, "Snoozed", "Snoozed for a day.", &[]));
    w.ok(w.member(), Command::ThreadSnooze(ThreadSnooze { thread: snoozed.clone(), until: Some(w.now + DAY) }));
    let outside = made::<ThreadId>(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Outside"))));

    w.pass(59 * MINUTE);
    assert!(steered(&w.tick(), &busy).is_empty(), "not before the hour");
    w.pass(MINUTE);
    let at_hour = w.tick();
    let told = steered(&at_hour, &busy);
    assert_eq!(told.len(), 1);
    // A reminder is only for the turn it is steered into (B67): a turn that
    // ends first never carries it into the next.
    let nudge = events_of(&at_hour, EventKind::ThreadSteered).into_iter().find(|e| e.row.id == busy.as_str()).unwrap();
    assert_eq!((&nudge.detail["ephemeral"], &nudge.detail["kind"]), (&serde_json::json!(true), &serde_json::json!("registry_nudge")));
    // The hub's own words, never a block `thread.send_attached` wrote
    // (#44299 M1): stamped plain, so the runner hands it on as plain.
    assert_eq!(nudge.detail["attached"], serde_json::json!(false), "{}", nudge.detail);
    assert!(told[0].contains("Gateway pick") && told[0].contains("thread_register"), "{}", told[0]);
    let nudged: Vec<&Event> = events_of(&at_hour, EventKind::ThreadRegistryNudged);
    assert!(nudged.iter().any(|e| e.row.id == busy.as_str() && e.detail["delivery"] == "steer" && e.detail["registered"] == true));
    let reminded = steered(&at_hour, &unregistered);
    assert!(reminded.len() == 1 && reminded[0].contains("not registered yet"), "{reminded:?}");
    for quiet in [&idle, &snoozed, &outside] {
        assert!(steered(&at_hour, quiet).is_empty(), "{quiet} is not woken");
    }
    assert_eq!(w.store.registry_nudged_at(&busy).unwrap(), Some(w.now));
    assert_eq!(reg(&w, &busy).last_nudged_at, Some(w.now));

    // Not again within the hour, and not again an hour later while the
    // same turn has not answered the one it was told (B75).
    w.pass(5 * MINUTE);
    assert!(steered(&w.tick(), &busy).is_empty());
    w.pass(55 * MINUTE);
    assert!(steered(&w.tick(), &busy).is_empty(), "at two hours, the first is still unanswered");

    // Registering again sets the hour going again.
    w.pass(10 * MINUTE);
    w.ok(World::agent(&busy), register(&busy, "Gateway pick", "Restricting pick.", &[]));
    w.pass(55 * MINUTE);
    assert!(steered(&w.tick(), &busy).is_empty(), "fresh since the confirmation");
    w.pass(5 * MINUTE);
    assert_eq!(steered(&w.tick(), &busy).len(), 1);

    // The idle thread, quiet and holding nothing, is not told before its
    // next turn either (HM-1); holding a claim on open work, it is.
    assert_eq!(w.store.registry_preamble(&idle, w.now).unwrap(), None, "quiet: not reminded");
    let gateway = w.outcome(&launch, "Gateway");
    let (pick, _) = w.file(w.member(), item_under(&gateway, "Restrict pick"));
    w.claim(&idle, &pick, HOUR).unwrap();
    let note = w.store.registry_preamble(&idle, w.now).unwrap().expect("stale, and at work");
    assert!(note.stamp && note.text.contains("Idle work"), "{note:?}");
    w.hub(Command::HubRegistryNudged(RegistryNudged { thread: idle.clone(), delivery: NudgeDelivery::Preamble })).unwrap();
    assert_eq!(w.store.registry_preamble(&idle, w.now).unwrap(), None, "not twice in the hour");
    // A project thread with no registration is told nothing before its
    // first turn: it registers itself from its first message.
    let fresh = w.thread(Some(&launch), "Fresh");
    assert_eq!(w.store.registry_preamble(&fresh, w.now).unwrap(), None, "no register-first");
    // Made an hour ago and still unregistered: quiet, it is not reminded;
    // holding a claim, it is, once.
    w.pass(HOUR);
    assert_eq!(w.store.registry_preamble(&fresh, w.now).unwrap(), None, "quiet: not reminded");
    let (route, _) = w.file(w.member(), item_under(&gateway, "Route pick"));
    w.claim(&fresh, &route, HOUR).unwrap();
    let late = w.store.registry_preamble(&fresh, w.now).unwrap().expect("an hour unregistered");
    assert!(late.stamp && late.text.contains("not registered yet"), "{late:?}");
    w.hub(Command::HubRegistryNudged(RegistryNudged { thread: fresh.clone(), delivery: NudgeDelivery::Preamble })).unwrap();
    assert_eq!(w.store.registry_preamble(&fresh, w.now).unwrap(), None, "reminded once: not twice in the hour");
    assert_eq!(w.store.registry_preamble(&outside, w.now).unwrap(), None, "outside projects: nothing");
    // The stale filter finds those overdue.
    let stale = index(&w, &w.member(), serde_json::json!({ "project": launch, "stale_only": true }));
    assert!(ids(&stale).contains(&idle) && !ids(&stale).contains(&snoozed) && !ids(&stale).contains(&fresh), "{:?}", ids(&stale));
}

/// B75: a turn that runs for hours (wedged, or just long) is steered one
/// unanswered check-in, never one an hour stacked behind it; a new turn may
/// be reminded again, and so may the same turn once it has answered.
#[test]
fn a_long_running_turn_holds_at_most_one_unanswered_check_in() {
    let mut w = World::new();
    let office = w.place("The office machine", 4);
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: launch.clone(),
            threads: Some(vec![PlaceSwitch { place: office, on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    let busy = running(&mut w, &launch, "Busy");
    w.ok(World::agent(&busy), register(&busy, "Gateway pick", "Restricting pick.", &[]));
    let first_turn = row(&w, &busy).turn.expect("running a turn");

    w.pass(HOUR);
    assert_eq!(steered(&w.tick(), &busy).len(), 1, "told once at the hour");
    // Twelve more hours, ticking every ten minutes: nothing stacks.
    for _ in 0..72 {
        w.pass(10 * MINUTE);
        assert!(steered(&w.tick(), &busy).is_empty(), "no second check-in on the same unanswered turn");
    }
    assert_eq!(row(&w, &busy).turn.as_ref(), Some(&first_turn), "still the same turn");

    // Answered in the same turn: an hour later it may be told again, once.
    w.ok(World::agent(&busy), register(&busy, "Gateway pick", "Restricting pick.", &[]));
    w.pass(HOUR);
    assert_eq!(steered(&w.tick(), &busy).len(), 1, "answered, so the next hour reminds again");
    w.pass(HOUR);
    assert!(steered(&w.tick(), &busy).is_empty(), "and not stacked after it");

    // The turn ends and a new one begins: the new turn may be reminded.
    w.hub(Command::HubTurnEnded(OnThread { thread: busy.clone() })).unwrap();
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: busy.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let second_turn = row(&w, &busy).turn.expect("running again");
    assert_ne!(second_turn, first_turn);
    w.pass(MINUTE);
    let told = steered(&w.tick(), &busy);
    assert_eq!(told.len(), 1, "a fresh turn is reminded: {told:?}");
    w.pass(HOUR);
    assert!(steered(&w.tick(), &busy).is_empty(), "once per turn while unanswered");
}

/// Review 1, M2: a turn that opened with the reminder before its message
/// (the hub stamps it as the turn starts) has been told: while it leaves it
/// unanswered it is never steered another, however long it runs. Once it
/// answers, the hour runs again from there.
#[test]
fn a_turn_opened_with_the_reminder_is_not_steered_another_while_unanswered() {
    let mut w = World::new();
    let office = w.place("The office machine", 4);
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: launch.clone(),
            threads: Some(vec![PlaceSwitch { place: office, on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    let busy = running(&mut w, &launch, "Busy");
    w.ok(World::agent(&busy), register(&busy, "Gateway pick", "Restricting pick.", &[]));
    w.hub(Command::HubTurnEnded(OnThread { thread: busy.clone() })).unwrap();
    // At work within the hour: another turn runs and ends half way.
    w.pass(HOUR / 2);
    let again = w.hub(Command::HubTurnWanted(TurnWanted { thread: busy.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(again.output, Output::Started);
    w.hub(Command::HubTurnEnded(OnThread { thread: busy.clone() })).unwrap();

    // An hour on, stale: its next turn opens with the reminder, stamped.
    w.pass(HOUR / 2);
    assert!(w.store.registry_preamble(&busy, w.now).unwrap().is_some_and(|note| note.stamp), "stale before its turn");
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: busy.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let since = row(&w, &busy).running_since.expect("running");
    w.hub(Command::HubRegistryNudged(RegistryNudged { thread: busy.clone(), delivery: NudgeDelivery::Preamble })).unwrap();
    assert!(w.store.registry_nudged_at(&busy).unwrap().is_some_and(|at| at >= since), "stamped as the turn runs");

    // Six hours on, still unanswered: never a steer on top.
    for hour in 1..=6 {
        w.pass(HOUR);
        assert!(steered(&w.tick(), &busy).is_empty(), "hour {hour}: the turn was told when it opened");
    }

    // It answers; an hour after, one reminder again, and not two.
    w.ok(World::agent(&busy), register(&busy, "Gateway pick", "Restricting pick.", &[]));
    w.pass(HOUR);
    assert_eq!(steered(&w.tick(), &busy).len(), 1, "answered, so the next hour reminds again");
    w.pass(HOUR);
    assert!(steered(&w.tick(), &busy).is_empty());
}

#[test]
fn a_thread_gone_on_from_a_past_session_brings_its_timeline_to_that_session() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let from = "past:nod_01JD0000000000000000000001:/sessions:abc".to_owned();
    let mut create = new_thread(Some(&launch), "Went on");
    create.origin = Some(ThreadOrigin::Import { from: from.clone() });
    create.short_desc = Some("Carrying on the old session.".into());
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(w.member(), register(&thread, "Went further", "Now on the exporter.", &[]));
    let found = w.store.registry_from_sessions(&[from.clone(), "past:other".into()]).unwrap();
    assert_eq!(found.len(), 1);
    let (origin, id, history) = &found[0];
    assert_eq!((origin, id), (&from, &thread));
    let timeline: Vec<&str> = history.history.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(timeline, ["Went on", "Went further"]);
    assert_eq!(history.current.short_desc, "Now on the exporter.");
    assert_eq!(reg(&w, &thread).lineage.origin_kind, "import");
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment = made::<CompartmentId>(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true }),
    ));
    w.ok(
        w.member(),
        Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }),
    );
    project
}

fn registered(w: &mut World, mut create: ThreadCreate, desc: &str) -> ThreadId {
    create.short_desc = Some(desc.into());
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn missing_thread() -> ThreadId {
    ThreadId::parse(&format!("thr_01JD{}99", "0".repeat(20))).unwrap()
}

#[test]
fn an_agent_names_no_parent_and_no_origin_but_its_own() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let peer = w.thread(Some(&launch), "Peer");
    let audit = sealed_project(&mut w, "Client A");
    let secret = w.discussion(&audit, "Secret");
    let member = match w.member() {
        Actor::Member { member } => member,
        other => panic!("{other:?}"),
    };
    let before = w.store.all::<Thread>().unwrap().len();
    let me = World::agent(&worker);
    let mut tries: Vec<(&str, ThreadCreate)> = Vec::new();
    for (what, parent) in [("a peer of its project", &peer), ("a sealed thread elsewhere", &secret)] {
        for parent_as in [ParentAs::Helper, ParentAs::Handoff] {
            let mut create = new_thread(Some(&launch), "Spoofed parent");
            create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
            tries.push((what, create));
        }
    }
    for origin in [
        ThreadOrigin::Thread { thread: peer.clone() },
        ThreadOrigin::Thread { thread: secret.clone() },
        ThreadOrigin::Import { from: "past:nod_01JD0000000000000000000001:/sessions:abc".into() },
        ThreadOrigin::Member { member: member.clone() },
        ThreadOrigin::Hub { why: "nothing".into(), hidden: false, scope: None },
    ] {
        let mut create = new_thread(Some(&launch), "Spoofed origin");
        create.origin = Some(origin);
        tries.push(("an origin not its own", create));
    }
    for (what, create) in tries {
        let refused = w.refused(me.clone(), Command::ThreadCreate(create.clone()));
        assert!(invalid(&refused), "{what}: {create:?} → {refused:?}");
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "nothing was made");

    // Under itself and from itself, as before.
    let mut own = new_thread(Some(&launch), "Its own helper");
    own.parent = Some(ThreadParent { thread: worker.clone(), parent_as: ParentAs::Helper });
    own.origin = Some(ThreadOrigin::Thread { thread: worker.clone() });
    own.short_desc = Some("Helping the worker.".into());
    let helper: ThreadId = made(&w.ok(me.clone(), Command::ThreadCreate(own)));
    let lineage = reg(&w, &helper).lineage;
    assert_eq!((lineage.parent, lineage.parent_as), (Some(worker.clone()), Some(ParentAs::Helper)));
    assert_eq!(row(&w, &helper).origin, ThreadOrigin::Thread { thread: worker.clone() });
    // The member still names any of them.
    let mut by_member = new_thread(Some(&launch), "Member's");
    by_member.parent = Some(ThreadParent { thread: peer.clone(), parent_as: ParentAs::Handoff });
    by_member.origin = Some(ThreadOrigin::Thread { thread: peer.clone() });
    w.ok(w.member(), Command::ThreadCreate(by_member));
}

#[test]
fn a_lineage_names_no_thread_its_reader_may_not_see_and_no_filter_tells() {
    let mut w = World::new();
    let design = w.project("Design");
    let client = sealed_project(&mut w, "Client A");
    let audit = registered(&mut w, new_thread(Some(&client), "Client A audit"), "Auditing client A.");
    // Crossed: an open project's thread under a sealed parent.
    let mut crossed = new_thread(Some(&design), "Crossed");
    crossed.parent = Some(ThreadParent { thread: audit.clone(), parent_as: ParentAs::Helper });
    let crossed = registered(&mut w, crossed, "Open project, sealed parent.");
    // Started from Crossed in its own project, so Crossed is its starter;
    // with no parent its work is the open project's alone.
    let mut from_crossed = new_thread(Some(&design), "Followed on");
    from_crossed.origin = Some(ThreadOrigin::Thread { thread: crossed.clone() });
    let followed = registered(&mut w, from_crossed, "Following on in design.");
    let viewer = w.discussion(&design, "Viewer");

    // The member reads the lineage whole.
    let whole = reg(&w, &followed).lineage;
    assert_eq!(whole.ancestors, [audit.clone(), crossed.clone()]);
    assert_eq!((whole.root.clone(), whole.parent.clone(), whole.depth), (audit.clone(), Some(crossed.clone()), 2));

    // An open thread sees the thread, and nothing of its sealed lineage.
    let open = World::agent(&viewer);
    let seen = index(&w, &open, serde_json::json!({ "all_projects": true }));
    assert_eq!(ids(&seen), std::slice::from_ref(&followed));
    let lineage = &seen.threads[0].lineage;
    assert!(lineage.ancestors.is_empty(), "{lineage:?}");
    assert_eq!((lineage.root.clone(), lineage.parent.clone(), lineage.parent_as, lineage.depth), (followed.clone(), None, None, 0));
    let text = serde_json::to_string(&seen).unwrap();
    assert!(!text.contains(audit.as_str()) && !text.contains(crossed.as_str()), "{text}");
    // Memory's copy too.
    let history = w.store.work_history(&open, &followed).unwrap().expect("remembered");
    assert!(history.lineage.ancestors.is_empty() && history.lineage.parent.is_none());
    assert_eq!(history.lineage.root, followed);
    let hits = w.store.registry_search(&open, "following", &RecallFilter::default(), 10).unwrap();
    assert_eq!(hits.len(), 1);
    let text = serde_json::to_string(&hits).unwrap();
    assert!(!text.contains(audit.as_str()) && !text.contains(crossed.as_str()), "{text}");

    // A lineage filter naming a thread it may not see reads exactly as one
    // naming no thread: no oracle of what is there.
    let missing = missing_thread();
    for key in ["ancestor_of", "root_thread", "parent_thread", "descendant_of"] {
        for hidden in [&audit, &crossed] {
            let naming = |id: &ThreadId| {
                let mut args = serde_json::Map::new();
                args.insert(key.to_owned(), serde_json::json!(id));
                serde_json::Value::Object(args)
            };
            let there = index(&w, &open, naming(hidden));
            let not_there = index(&w, &open, naming(&missing));
            assert_eq!(serde_json::to_value(&there).unwrap(), serde_json::to_value(&not_there).unwrap(), "{key} {hidden}");
            assert!(there.threads.is_empty(), "{key} {hidden}: {:?}", ids(&there));
        }
    }
    // Of a thread it sees, the ancestors it may see: none.
    assert!(ids(&index(&w, &open, serde_json::json!({ "ancestor_of": followed }))).is_empty());
    // The member: a missing thread has no ancestors, the same empty page.
    assert!(ids(&index(&w, &w.member(), serde_json::json!({ "ancestor_of": missing }))).is_empty());
    assert_eq!(ids(&index(&w, &w.member(), serde_json::json!({ "ancestor_of": followed }))).len(), 2);

    // Crossed reading sees no sealed thread and no open one.
    let crossing = World::agent(&crossed);
    for args in [
        serde_json::json!({ "all_projects": true }),
        serde_json::json!({}),
        serde_json::json!({ "all_projects": true, "query": "auditing" }),
        serde_json::json!({ "relation": "ancestors" }),
        serde_json::json!({ "relation": "tree" }),
        serde_json::json!({ "project": client }),
    ] {
        assert!(ids(&index(&w, &crossing, args.clone())).is_empty(), "{args}");
    }
    assert!(w.store.registry_search(&crossing, "auditing", &RecallFilter::default(), 10).unwrap().is_empty());
    assert!(w.store.registry_search(&crossing, "following", &RecallFilter::default(), 10).unwrap().is_empty());
    assert_eq!(w.store.work_history(&crossing, &audit).unwrap_err(), Rejected::not_found(RowRef::new(RowKind::Thread, audit.as_str())));
    assert_eq!(w.store.recall_gate(&crossing, &followed).unwrap_err(), Rejected::not_found(RowRef::new(RowKind::Thread, followed.as_str())));
}

#[test]
fn the_threads_under_a_thread_that_moves_are_worked_out_again() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    // Not registered itself: its move still moves the lineage under it.
    let starter = w.discussion(&launch, "Starter");
    let mut from_starter = new_thread(Some(&launch), "Started");
    from_starter.origin = Some(ThreadOrigin::Thread { thread: starter.clone() });
    let started = registered(&mut w, from_starter, "Started from the starter.");
    let mut helper = new_thread(Some(&launch), "Helper");
    helper.parent = Some(ThreadParent { thread: started.clone(), parent_as: ParentAs::Helper });
    let helper = registered(&mut w, helper, "Helping the started one.");
    let before = (reg(&w, &started).lineage, reg(&w, &helper).lineage);
    assert_eq!((before.0.root.clone(), before.0.parent.clone(), before.0.depth), (starter.clone(), Some(starter.clone()), 1));
    assert_eq!(before.1.ancestors, [starter.clone(), started.clone()]);

    // The starter leaves for another project: no longer a starter of the
    // project's threads.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: starter.clone(), project: Some(taxes.clone()) }));
    let now = reg(&w, &started).lineage;
    assert_eq!((now.root.clone(), now.parent.clone(), now.depth), (started.clone(), None, 0));
    assert!(now.ancestors.is_empty());
    let under = reg(&w, &helper).lineage;
    assert_eq!((under.root.clone(), under.parent.clone(), under.depth), (started.clone(), Some(started.clone()), 1));
    assert_eq!(under.ancestors, std::slice::from_ref(&started));
    // The columns the filters read moved with it.
    let member = w.member();
    let by_root = |w: &World, root: &ThreadId| {
        let mut found = ids(&index(w, &member, serde_json::json!({ "root_thread": root })));
        found.sort();
        found
    };
    assert!(by_root(&w, &starter).is_empty());
    let mut both = vec![started.clone(), helper.clone()];
    both.sort();
    assert_eq!(by_root(&w, &started), both);

    // Back: its threads are under it again.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: starter.clone(), project: Some(launch.clone()) }));
    assert_eq!(reg(&w, &started).lineage.ancestors, std::slice::from_ref(&starter));
    assert_eq!(reg(&w, &helper).lineage.ancestors, [starter.clone(), started.clone()]);
    assert_eq!(by_root(&w, &starter), both);
}

#[test]
fn no_agent_moves_a_sealed_thread_out_to_bring_its_history_where_it_is_seen() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outsider = w.thread(Some(&launch), "Outsider");
    let audit = sealed_project(&mut w, "Client A");
    let secret = w.discussion(&audit, "Secret");
    w.ok(w.member(), register(&secret, "Client A ledger", "Reconciling the sealed ledger.", &[]));
    let neighbour = w.thread(Some(&audit), "Neighbour");
    let other_talk = w.discussion(&audit, "Another talk with Hive");
    let out = |thread: &ThreadId, project: Option<&ProjectId>| {
        Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() })
    };
    let before = history(&w, &secret).len();
    // A thread of an open project does not see the sealed thread: it is
    // told it is not there (`#5942 N3`). An unrelated thread beside it sees
    // it but does not answer for it. Neither moves anything.
    for to in [None, Some(&launch)] {
        let refused = w.refused(World::agent(&outsider), out(&secret, to));
        assert!(
            matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thread && row.id == secret.as_str()),
            "an open project's thread to {to:?}: {refused:?}"
        );
        // An open project is not there at all for sealed work (strict
        // two-way walls, `#7457` Lead 3).
        let refused = w.refused(World::agent(&neighbour), out(&secret, to));
        match to {
            None => assert!(matches!(refused, Rejected::NotAllowed { .. }), "an unrelated thread of its project to {to:?}: {refused:?}"),
            Some(open) => assert!(
                matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == open.as_str()),
                "an unrelated thread of its project to {to:?}: {refused:?}"
            ),
        }
    }
    // Neither the thread itself nor its project's Hive takes it out of
    // the sealed compartment: only the member does.
    for (who, by) in [("the thread itself", &secret), ("its project's Hive", &other_talk)] {
        let refused = w.refused(World::agent(by), out(&secret, None));
        assert!(matches!(refused, Rejected::MembersOnly { .. }), "{who}: {refused:?}");
    }
    assert_eq!(row(&w, &secret).project, Some(audit.clone()), "it stayed where it was");
    // Nothing of it reached the outsider meanwhile.
    let seen = index(&w, &World::agent(&outsider), serde_json::json!({ "all_projects": true }));
    assert!(!ids(&seen).contains(&secret), "{:?}", ids(&seen));
    // An open project's discussion (its Hive) moves no thread out to Home,
    // not even itself (`#7145`): there it would manage any thread it sees.
    // The member moves it out.
    let open_talk = w.discussion(&launch, "Open talk");
    let refused = w.refused(World::agent(&open_talk), out(&open_talk, None));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("out to Home")), "{refused:?}");
    assert_eq!(row(&w, &open_talk).project, Some(launch.clone()));
    w.ok(w.member(), out(&open_talk, None));
    assert_eq!(row(&w, &open_talk).project, None);
    // The member moves the sealed thread out; its history goes with it.
    w.ok(w.member(), out(&secret, None));
    assert_eq!(row(&w, &secret).project, None);
    assert!(history(&w, &secret).len() >= before);
}

/// A long description is cut at a word, not refused; an update may leave
/// the title out and keeps the one registered; a first registration may
/// not.
#[test]
fn an_update_may_leave_its_title_out_and_a_long_description_is_cut_at_a_word() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let fresh = w.thread(Some(&launch), "Fresh");
    let me = World::agent(&worker);
    let untitled = |thread: &ThreadId, desc: &str| {
        let mut command = register(thread, "-", desc, &[]);
        if let Command::ThreadRegister(a) = &mut command {
            a.title = String::new();
        }
        command
    };

    // Never registered (its first turn has not started): a title is needed.
    assert!(w.store.registration(&fresh).unwrap().is_none());
    let no = w.refused(World::agent(&fresh), untitled(&fresh, "Starting."));
    assert!(invalid(&no) && no.to_string().contains("`title`"), "{no}");

    w.ok(me.clone(), register(&worker, "Reach types", "Defining reach rows.", &["crates/proto/src/rows.rs"]));
    let kept = w.ok(me.clone(), untitled(&worker, "Defining reach rows and their checks."));
    assert!(matches!(kept.output, Output::Registered { seq: 2, changed: true, note: None, .. }), "{:?}", kept.output);
    let now = reg(&w, &worker);
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Reach types", "Defining reach rows and their checks."));

    // 181 characters of words: cut at the last whole word, with a note.
    let words = format!("{} tails", "word ".repeat(35));
    assert_eq!(words.chars().count(), 181);
    let cut = w.ok(me.clone(), untitled(&worker, &words));
    let Output::Registered { note: Some(note), .. } = &cut.output else { panic!("{:?}", cut.output) };
    assert!(note.contains("`short_desc`") && note.contains("181"), "{note}");
    let now = reg(&w, &worker);
    assert!(now.current_desc.chars().count() <= MAX_REG_DESC_CHARS, "{}", now.current_desc);
    assert!(now.current_desc.ends_with("word…"), "{}", now.current_desc);
    assert_eq!(now.current_title, "Reach types");
    let said = serde_json::to_value(&cut.output).unwrap();
    assert_eq!(said["note"], serde_json::json!(note));
    assert!(serde_json::to_value(&kept.output).unwrap().get("note").is_none(), "no note when nothing was cut");

    // A blank title on an update is left out too: the registered one stays.
    for blank in ["", "  ", "\n\t"] {
        w.ok(me.clone(), register(&worker, blank, "Still here.", &[]));
        assert_eq!(reg(&w, &worker).current_title, "Reach types", "{blank:?}");
    }
    assert_eq!(reg(&w, &worker).current_desc, "Still here.");
    // A first registration with a blank title is refused, as with none.
    let no = w.refused(World::agent(&fresh), register(&fresh, " ", "Starting.", &[]));
    assert!(invalid(&no) && no.to_string().contains("`title`"), "{no}");
}

/// `threads.index` gives 20 threads and no earlier revisions when it names
/// neither; `next_cursor` reads on, and a `limit` or `include_history`
/// named is kept.
#[test]
fn the_index_gives_twenty_threads_without_history_by_default() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let mut threads = Vec::new();
    for n in 0..25 {
        let thread = w.thread(Some(&launch), &format!("Worker {n}"));
        w.ok(World::agent(&thread), register(&thread, &format!("Task {n}"), "First take.", &[]));
        w.pass(MINUTE);
        w.ok(World::agent(&thread), register(&thread, &format!("Task {n}"), "Second take.", &[]));
        threads.push(thread);
    }
    let member = w.member();
    let first = index(&w, &member, serde_json::json!({ "all_projects": true }));
    assert_eq!(first.threads.len(), 20);
    assert!(first.threads.iter().all(|t| t.history.is_empty() && t.history_total == 2));
    let cursor = first.next_cursor.clone().expect("a cursor to read on");
    let rest = index(&w, &member, serde_json::json!({ "all_projects": true, "cursor": cursor }));
    assert_eq!(rest.threads.len(), 5);
    assert!(rest.next_cursor.is_none());

    let named = index(&w, &member, serde_json::json!({ "all_projects": true, "limit": 25, "include_history": true }));
    assert_eq!(named.threads.len(), 25);
    assert!(named.next_cursor.is_none());
    assert!(named.threads.iter().all(|t| t.history.len() == 1), "earlier revisions when asked");
}

/// Each thread listed carries its own project's name, however the rows of
/// several projects alternate, and one outside any project none; the same
/// to the member and to a thread, whose own project is read before the rest.
#[test]
fn the_index_names_each_threads_own_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    let mut wanted = Vec::new();
    for (n, project) in [Some(&launch), Some(&taxes), None, Some(&launch), None, Some(&taxes)].into_iter().enumerate() {
        let thread = made::<ThreadId>(&w.ok(w.member(), Command::ThreadCreate(new_thread(project, &format!("Worker {n}")))));
        w.ok(w.member(), register(&thread, &format!("Task {n}"), "Under way.", &[]));
        w.pass(MINUTE);
        let name = project.map(|p| if *p == launch { "Spring launch" } else { "Taxes" });
        wanted.push((thread, name.map(str::to_owned)));
    }
    wanted.reverse();
    let asker = World::agent(&wanted[0].0);
    for by in [w.member(), asker] {
        let listed = index(&w, &by, serde_json::json!({ "all_projects": true, "include_self": true }));
        let named: Vec<_> = listed.threads.into_iter().map(|t| (t.thread, t.project_name)).collect();
        assert_eq!(named, wanted, "{by:?}");
    }
}

// ------------------------------------------- what registering never tells

/// The owner's iMessage line with the assistant on it, a place to run on,
/// the owner's assistant thread, and a Trusted contact's conversation.
fn assistant_threads(w: &mut World) -> (ThreadId, ThreadId) {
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
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some("dev.pill.sendblue".into()),
            assistant: true,
            member_address: Some(owner_phone.clone()),
            ..ChannelAdd::default()
        }),
    );
    let place = w.place("Guests", 4);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner_phone, "hi", 1)));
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
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya, "are you there?", 2)));
    }
    let theirs = conversation(w).expect("Maya's conversation").id;
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    (mine, theirs)
}

/// A registration of `thread` in each shape a probe might try: well formed,
/// with an empty title, and with a description one character too long. A
/// thread the caller may not see is refused before its fields are read.
fn shapes(thread: &ThreadId) -> [(&'static str, Command); 3] {
    let over = "d".repeat(MAX_REG_DESC_CHARS + 1);
    [
        ("well formed", register(thread, "Probe", "Is it there?", &[])),
        ("an empty title", register(thread, " ", "Is it there?", &[])),
        ("a description too long", register(thread, "Probe", &over, &[])),
    ]
}

/// `kept` is refused as no thread, naming the id it was given, word for
/// word as `missing` is, however the refusal is written out.
fn reads_as_missing(kept: &Rejected, kept_id: &ThreadId, missing: &Rejected, missing_id: &ThreadId, what: &str) {
    assert_eq!(*kept, Rejected::not_found(RowRef::new(RowKind::Thread, kept_id.as_str())), "{what}");
    assert_eq!(*missing, Rejected::not_found(RowRef::new(RowKind::Thread, missing_id.as_str())), "{what}: the missing id");
    let written = |r: &Rejected, id: &ThreadId| {
        format!("{r} | {r:?} | {}", serde_json::to_string(r).unwrap()).replace(id.as_str(), "<id>")
    };
    assert_eq!(written(kept, kept_id), written(missing, missing_id), "{what}: a kept thread and a missing one read apart");
}

/// Every one of `callers` registering each of `kept` is refused word for
/// word as registering an id that names no thread, in every shape, and
/// nothing of the kept thread's registration changes. A caller whose own
/// row is gone is refused as itself not there (`setting::guard`), the
/// same answer whatever it names.
fn none_tell(w: &mut World, callers: &[(&str, &ThreadId)], kept: &[(&str, &ThreadId)]) {
    let missing = missing_thread();
    for (who, caller) in callers {
        let caller_gone = w.store.find::<Thread>(caller.as_str()).unwrap().is_none();
        for (whose, thread) in kept {
            let before = history(w, thread).len();
            for ((shape, probe), (_, gone)) in shapes(thread).into_iter().zip(shapes(&missing)) {
                let refused = w.refused(World::agent(caller), probe);
                let gone = w.refused(World::agent(caller), gone);
                let what = format!("{who} registering {whose}, {shape}");
                if caller_gone {
                    let itself = Rejected::not_found(RowRef::new(RowKind::Thread, caller.as_str()));
                    assert_eq!((&refused, &gone), (&itself, &itself), "{what}: refused as itself not there");
                } else {
                    reads_as_missing(&refused, thread, &gone, &missing, &what);
                }
            }
            assert_eq!(history(w, thread).len(), before, "{who} changed {whose}'s registration");
        }
    }
}

/// #5967 S1: `thread.register` is no oracle. A thread that may not see a
/// sealed compartment's thread, the owner's assistant thread or a
/// contact's conversation is refused registering one exactly as it is
/// refused registering an id that names no thread, with registration
/// fields good or bad: an open project's worker, a Home thread, an open
/// project's Hive, and a caller whose own row is gone (which fails closed
/// as itself not there, whatever it names).
#[test]
fn registering_a_thread_the_caller_may_not_see_reads_as_one_not_there() {
    let mut w = World::new();
    let (mine, theirs) = assistant_threads(&mut w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    let home = w.thread(None, "Home plans");
    let audit = sealed_project(&mut w, "Client A");
    let _audit_hive = w.hive(&audit);
    let secret = w.thread(Some(&audit), "Ledger");
    w.ok(w.member(), register(&secret, "Client A ledger", "Reconciling the sealed ledger.", &[]));
    let gone = w.thread(Some(&launch), "Gone");
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: gone.clone() }.into()));
    assert!(w.store.find::<Thread>(gone.as_str()).unwrap().is_none(), "the premise: its row is gone");

    none_tell(
        &mut w,
        &[("an open project's worker", &worker), ("a Home thread", &home), ("an open project's Hive", &hive), ("a removed caller", &gone)],
        &[("a sealed thread", &secret), ("the owner's assistant", &mine), ("a contact's conversation", &theirs)],
    );
}

/// A thread its open-project ancestor started, once moved into a sealed
/// compartment, is not there to that ancestor; a thread the caller sees
/// but does not answer for is still refused as not its to register.
#[test]
fn a_helper_moved_into_a_sealed_compartment_is_not_there_to_its_open_ancestor() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let _hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    // A helper of the worker outside projects (no project's role to keep
    // it in one), started by the member.
    let mut create = new_thread(None, "Helper");
    create.parent = Some(ThreadParent { thread: worker.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let audit = sealed_project(&mut w, "Client A");
    let _audit_hive = w.hive(&audit);
    // Before the move, the worker registers the thread it started.
    w.ok(World::agent(&worker), register(&helper, "Helper", "Registered by the thread that started it.", &[]));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: helper.clone(), project: Some(audit.clone()) }));
    assert_eq!(row(&w, &helper).project, Some(audit.clone()), "the premise: moved into the sealed project");
    none_tell(&mut w, &[("its open ancestor", &worker)], &[("its helper, now sealed", &helper)]);

    // Seen, but not its own: not allowed, as before.
    let sibling = w.thread(Some(&launch), "Sibling");
    let no = w.refused(World::agent(&sibling), register(&worker, "Not mine", "Not mine.", &[]));
    assert!(matches!(no, Rejected::NotAllowed { .. }), "{no:?}");
    let other = w.project("Taxes");
    let elsewhere = w.thread(Some(&other), "Elsewhere");
    let no = w.refused(World::agent(&worker), register(&elsewhere, "Not mine", "Another project's.", &[]));
    assert!(matches!(no, Rejected::NotAllowed { .. }), "{no:?}");
}

/// Review 1 P2-1: a sealed thread is a caller too. Client A's sealed thread
/// and client B's, each in its own sealed compartment, cannot tell the
/// other's thread from an id that names no thread; nor can an open
/// project's worker, a Home thread or the owner's assistant tell client
/// A's. The sealed thread is no wiser about the threads outside its
/// compartment: an open project's, a Home thread, the owner's assistant or
/// a contact's conversation all read as not there.
#[test]
fn a_sealed_thread_cannot_tell_another_compartments_thread_from_one_not_there() {
    let mut w = World::new();
    let (mine, theirs) = assistant_threads(&mut w);
    let launch = w.project("Spring launch");
    let _hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    let home = w.thread(None, "Home plans");
    let audit = sealed_project(&mut w, "Client A");
    let _audit_hive = w.hive(&audit);
    let secret = w.thread(Some(&audit), "Ledger");
    w.ok(w.member(), register(&secret, "Client A ledger", "Reconciling the sealed ledger.", &[]));
    let merger = sealed_project(&mut w, "Client B");
    let _merger_hive = w.hive(&merger);
    let other = w.thread(Some(&merger), "Deal room");
    w.ok(w.member(), register(&other, "Client B deal room", "The sealed merger.", &[]));
    assert_ne!(
        w.store.find::<Project>(audit.as_str()).unwrap().unwrap().compartment,
        w.store.find::<Project>(merger.as_str()).unwrap().unwrap().compartment,
        "the premise: two compartments",
    );

    none_tell(
        &mut w,
        &[
            ("another compartment's sealed thread", &other),
            ("an open project's worker", &worker),
            ("a Home thread", &home),
            ("the owner's assistant", &mine),
        ],
        &[("a sealed thread", &secret)],
    );
    none_tell(
        &mut w,
        &[("a sealed thread", &secret)],
        &[
            ("another compartment's sealed thread", &other),
            ("an open project's worker", &worker),
            ("a Home thread", &home),
            ("the owner's assistant", &mine),
            ("a contact's conversation", &theirs),
        ],
    );
}

/// Review 1 Note 2 (b): a thread a sealed thread started, once the member
/// moves it into an open project, is not there to that sealed ancestor.
#[test]
fn a_helper_moved_out_into_an_open_project_is_not_there_to_its_sealed_ancestor() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let _hive = w.hive(&launch);
    let audit = sealed_project(&mut w, "Client A");
    let _audit_hive = w.hive(&audit);
    let secret = w.thread(Some(&audit), "Ledger");
    // A helper of the sealed thread started by the member: a discussion
    // with the sealed project's Hive, whose role leaves with the project
    // (one in the sealed thread's own Workhorse role could not move out).
    let mut create = new_thread(Some(&audit), "Ledger helper");
    create.parent = Some(ThreadParent { thread: secret.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    // Before the move, the sealed thread registers the thread it started.
    w.ok(World::agent(&secret), register(&helper, "Ledger helper", "Registered by the sealed thread that started it.", &[]));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: helper.clone(), project: Some(launch.clone()) }));
    assert_eq!(row(&w, &helper).project, Some(launch.clone()), "the premise: moved into the open project");
    none_tell(&mut w, &[("its sealed ancestor", &secret)], &[("its helper, now in an open project", &helper)]);
}

/// Who may register a thread still does: itself, a thread it started in
/// its own reach, its project's Hive in an open and in a sealed project,
/// the owner's assistant itself and its helper, and the member or the hub
/// any thread at all. The owner's assistant's helper is not there to work.
#[test]
fn who_may_register_a_thread_still_does_sealed_or_assistant() {
    let mut w = World::new();
    let (mine, theirs) = assistant_threads(&mut w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    let helper = helper_of(&mut w, &launch, &worker, ParentAs::Helper, "Helper");
    let home = w.thread(None, "Home plans");
    let audit = sealed_project(&mut w, "Client A");
    let audit_hive = w.hive(&audit);
    let secret = w.thread(Some(&audit), "Ledger");
    let secret_helper = helper_of(&mut w, &audit, &secret, ParentAs::Helper, "Ledger helper");

    for (who, by) in [("a worker", &worker), ("a Home thread", &home), ("a sealed thread", &secret), ("the owner's assistant", &mine)] {
        w.ok(World::agent(by), register(by, "Itself", &format!("{who} registers itself."), &[]));
    }
    w.ok(World::agent(&worker), register(&helper, "Helper", "By the worker that started it.", &[]));
    w.ok(World::agent(&secret), register(&secret_helper, "Ledger helper", "By the sealed thread that started it.", &[]));
    w.ok(World::agent(&hive), register(&worker, "Worker", "By its project's Hive.", &[]));
    w.ok(World::agent(&audit_hive), register(&secret, "Ledger", "By its sealed project's Hive.", &[]));
    w.ok(World::agent(&audit_hive), register(&secret_helper, "Ledger helper", "By its sealed project's Hive.", &[]));

    // The owner's assistant registers a helper it started.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: mine.clone(), text: "look into the bill".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: mine.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let wanted = HelperWanted { id: None, parent: mine.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let his_helper: ThreadId = made(&w.hub(Command::HubHelperWanted(wanted)).unwrap());
    w.ok(World::agent(&mine), register(&his_helper, "Bill helper", "By the owner's assistant.", &[]));
    none_tell(&mut w, &[("a Home thread", &home), ("an open project's worker", &worker)], &[("the owner's assistant's helper", &his_helper)]);

    // The member and the hub, any of them.
    for thread in [&secret, &mine, &theirs, &his_helper, &worker] {
        w.ok(w.member(), register(thread, "By the member", "The member registers any thread.", &[]));
        w.hub(register(thread, "By the hub", "The hub registers any thread.", &[])).unwrap();
    }
}

/// HM-8b: the hub keeps a Discussion's summary current with an update that
/// names no title. Only its description moves: the thread's title, who
/// named it, the registered title, its paths and lineage note stay as they
/// were, whoever named the thread.
#[test]
fn the_hubs_untitled_update_moves_only_the_description() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let named = w.thread(Some(&launch), "First name");
    let free = w.thread(Some(&launch), "First name");
    let mut first = register(&named, "Agent work title", "What the agent does.", &["crates/hub/src/runner.rs"]);
    if let Command::ThreadRegister(a) = &mut first {
        a.lineage_note = Some("Started for the launch".into());
    }
    w.ok(World::agent(&named), first);
    w.ok(World::agent(&free), register(&free, "Agent work title", "What the agent does.", &["docs/plan.md"]));
    // The member names one; the other is renamed by the hub (the small
    // model's name) after it registered, so its title and registration
    // differ.
    w.ok(w.member(), Command::ThreadRename(ThreadRename { thread: named.clone(), title: "The member's name".into() }));
    w.ok(Actor::Hub, Command::ThreadRename(ThreadRename { thread: free.clone(), title: "A model's name".into() }));
    let before_free = row(&w, &free);
    assert_eq!((before_free.title.as_str(), before_free.named_by, before_free.title_by_hub), ("A model's name", NamedBy::Hive, true));

    w.pass(5 * MINUTE);
    for (thread, paths) in [(&named, vec!["crates/hub/src/runner.rs"]), (&free, vec!["docs/plan.md"])] {
        let update = Command::ThreadRegister(ThreadRegister {
            thread: Some(thread.clone()),
            title: String::new(),
            short_desc: "Now pricing the annual plan.".into(),
            focus_paths: Some(paths.iter().map(|p| p.to_string()).collect()),
            lineage_note: None,
            reason: Some(RegReason::Update),
            expect_revision: None,
        });
        let done = w.ok(Actor::Hub, update);
        assert!(matches!(done.output, Output::Registered { seq: 2, changed: true, .. }), "{:?}", done.output);
        assert!(events_of(&done.events, EventKind::ThreadRenamed).is_empty(), "never a rename");
        let now = reg(&w, thread);
        assert_eq!(now.current_desc, "Now pricing the annual plan.");
        assert_eq!(now.current_title, "Agent work title", "the registered title stays");
        assert_eq!(now.focus_paths, paths, "its paths stay");
        assert_eq!(now.updated_at, w.now);
        let last = history(&w, thread).pop().unwrap();
        assert_eq!((last.by, last.reason), (Actor::Hub, RegReason::Update));
    }
    assert_eq!(reg(&w, &named).lineage.note.as_deref(), Some("Started for the launch"), "its lineage note stays");
    assert_eq!((row(&w, &named).title.as_str(), row(&w, &named).named_by), ("The member's name", NamedBy::Member));
    let after_free = row(&w, &free);
    assert_eq!((after_free.title.as_str(), after_free.named_by, after_free.title_by_hub), (before_free.title.as_str(), before_free.named_by, true), "not renamed back, nor taken as Hive's");

    // A thread's own untitled update still names its thread as before.
    w.ok(World::agent(&free), register(&free, "", "Back on the plan.", &["docs/plan.md"]));
    let back = row(&w, &free);
    assert_eq!((back.title.as_str(), back.named_by, back.title_by_hub), ("Agent work title", NamedBy::Hive, false), "the title it registered itself");
}

/// A thread's title, who named it, and whether that was the hub.
fn named(w: &World, thread: &ThreadId) -> (String, NamedBy, bool) {
    let row = row(w, thread);
    (row.title, row.named_by, row.title_by_hub)
}

fn rename(thread: &ThreadId, title: &str) -> Command {
    Command::ThreadRename(ThreadRename { thread: thread.clone(), title: title.into() })
}

/// A thread with no title, named and registered by the record from its
/// first words.
fn untitled(w: &mut World, project: &ProjectId, words: &str) -> ThreadId {
    let thread = w.thread(Some(project), "");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: words.into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = row(w, &thread);
    assert_eq!((row.named_by, row.title_by_hub), (NamedBy::Auto, false));
    thread
}

/// A title the hub gives (its Naming model's, or its first turn's) is kept
/// as Hive's, which every build reads, and marked the hub's: by a rename or
/// a titled registration of its own. It still reaches the registration the
/// record wrote, and an untitled update of the hub's leaves it the hub's.
/// An agent's rename is Hive's and a member's his, which the hub never
/// renames; neither is marked.
#[test]
fn a_title_the_hub_gives_is_marked_the_hubs() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = untitled(&mut w, &launch, "Plan the walrus launch party");
    assert_eq!(reg(&w, &worker).current_title, "Plan the walrus launch party");

    // The small model's name: the hub's, and its untouched registration
    // takes it, in place.
    let renamed = w.ok(Actor::Hub, rename(&worker, "Walrus party"));
    assert_eq!(named(&w, &worker), ("Walrus party".into(), NamedBy::Hive, true));
    assert_eq!(events_of(&renamed.events, EventKind::ThreadRenamed)[0].detail, serde_json::json!({ "title": "Walrus party", "named_by": "hive" }));
    assert_eq!((reg(&w, &worker).current_title.as_str(), history(&w, &worker).len()), ("Walrus party", 1));

    // The hub's untitled update of its description renames nothing.
    w.pass(MINUTE);
    let mut update = register(&worker, "", "Booking the walrus.", &[]);
    if let Command::ThreadRegister(a) = &mut update {
        a.reason = Some(RegReason::Update);
    }
    w.ok(Actor::Hub, update);
    assert_eq!(reg(&w, &worker).current_desc, "Booking the walrus.");
    assert_eq!(named(&w, &worker), ("Walrus party".into(), NamedBy::Hive, true));

    // A titled registration of the hub's names it as the hub too, the same
    // title again or not.
    for _ in 0..2 {
        w.ok(Actor::Hub, register(&worker, "Walrus booking", "Booking the walrus.", &[]));
        assert_eq!(named(&w, &worker), ("Walrus booking".into(), NamedBy::Hive, true));
    }

    // An agent's own name, by either way, is Hive's alone.
    w.ok(World::agent(&worker), rename(&worker, "Walrus cake"));
    assert_eq!(named(&w, &worker), ("Walrus cake".into(), NamedBy::Hive, false));
    w.ok(Actor::Hub, rename(&worker, "Walrus party"));
    assert_eq!(named(&w, &worker), ("Walrus party".into(), NamedBy::Hive, true));
    w.ok(World::agent(&worker), register(&worker, "Walrus invites", "Inviting the walrus.", &[]));
    assert_eq!(named(&w, &worker), ("Walrus invites".into(), NamedBy::Hive, false));

    // The member's is his, over the hub's too: neither a rename nor a
    // registration of the hub's takes it.
    w.ok(Actor::Hub, rename(&worker, "Walrus party"));
    w.ok(w.member(), rename(&worker, "My walrus"));
    assert_eq!(named(&w, &worker), ("My walrus".into(), NamedBy::Member, false));
    let refused = w.refused(Actor::Hub, rename(&worker, "Walrus party"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    w.ok(Actor::Hub, register(&worker, "Walrus booking", "Booking the walrus.", &[]));
    assert_eq!(named(&w, &worker), ("My walrus".into(), NamedBy::Member, false));
}

/// Review 1 P2-2: an agent registering what it does with no title chooses
/// none: over the hub's name for the thread, or the one its first words
/// gave it (the registration's cut longer than the thread's), the thread
/// keeps its title and who gave it, at the first such update and the next.
#[test]
fn an_untitled_registration_never_makes_a_title_nobody_chose_the_threads_own() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hubs = untitled(&mut w, &launch, "Plan the walrus launch party");
    w.ok(Actor::Hub, rename(&hubs, "Walrus party"));
    // A name of the hub's longer than a registered title may be.
    let long_name = format!("Walrus {}", "party ".repeat(20));
    let long_hubs = untitled(&mut w, &launch, "Plan the walrus gala");
    w.ok(Actor::Hub, rename(&long_hubs, &long_name));
    assert_ne!(reg(&w, &long_hubs).current_title, row(&w, &long_hubs).title, "the premise: cut");
    let words = untitled(&mut w, &launch, "Plan the walrus launch party with the agency, the printers and everyone who signs off on the budget");
    assert_ne!(reg(&w, &words).current_title, row(&w, &words).title, "the premise: cut at two lengths");

    for thread in [&hubs, &long_hubs, &words] {
        let (before, titled) = (named(&w, thread), reg(&w, thread).current_title);
        for (n, desc) in ["Booking the walrus.", "Inviting the walrus.", "Thanking the walrus."].iter().enumerate() {
            w.pass(MINUTE);
            let done = w.ok(World::agent(thread), register(thread, "", desc, &["docs/walrus.md"]));
            assert!(matches!(done.output, Output::Registered { changed: true, .. }), "{:?}", done.output);
            assert!(events_of(&done.events, EventKind::ThreadRenamed).is_empty(), "update {n}: never a rename");
            assert_eq!(named(&w, thread), before, "update {n}");
            assert_eq!((reg(&w, thread).current_title, reg(&w, thread).current_desc.as_str()), (titled.clone(), *desc));
        }
    }
    assert_eq!(named(&w, &hubs), ("Walrus party".into(), NamedBy::Hive, true));
    assert_eq!(named(&w, &words).1, NamedBy::Auto, "the small model still names it");
}

/// #60355: the same where the agent registers with no title before the
/// small model answers. Its registration, no longer the record's, keeps
/// the first words the hub's name does not reach; they are no title anyone
/// gave, so the next untitled update never names the thread back by them.
/// A title the agent does give is one, and still is once the hub renames
/// the thread: an untitled update then names it back.
#[test]
fn an_untitled_registration_before_the_hub_names_a_thread_never_takes_its_name_back() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let chosen = |w: &World, thread: &ThreadId| w.store.has_non_hub_registration_title(thread).unwrap();
    let words = "Plan the walrus launch party";
    let worker = untitled(&mut w, &launch, words);
    assert!(!chosen(&w, &worker), "the record's alone");
    w.pass(MINUTE);
    w.ok(World::agent(&worker), register(&worker, "", "Booking the walrus.", &[]));
    assert!(w.store.registration_summary(&worker).unwrap().has_non_hub_revision, "the premise: its own now");
    assert_eq!((named(&w, &worker), chosen(&w, &worker)), ((words.into(), NamedBy::Auto, false), false));

    w.ok(Actor::Hub, rename(&worker, "Walrus party"));
    assert_eq!(reg(&w, &worker).current_title, words, "the premise: the hub's name does not reach it");
    for desc in ["Inviting the walrus.", "Thanking the walrus."] {
        w.pass(MINUTE);
        let done = w.ok(World::agent(&worker), register(&worker, "", desc, &[]));
        assert!(events_of(&done.events, EventKind::ThreadRenamed).is_empty(), "{desc}");
        assert_eq!((named(&w, &worker), chosen(&w, &worker)), (("Walrus party".into(), NamedBy::Hive, true), false), "{desc}");
    }

    // A title it gives is its own, through an untitled update, the hub's
    // rename and another.
    w.ok(World::agent(&worker), register(&worker, "Walrus invites", "Inviting the walrus.", &[]));
    assert_eq!((named(&w, &worker), chosen(&w, &worker)), (("Walrus invites".into(), NamedBy::Hive, false), true));
    w.ok(World::agent(&worker), register(&worker, "", "Counting the walruses.", &[]));
    w.ok(Actor::Hub, rename(&worker, "Walrus party"));
    assert_eq!((named(&w, &worker), chosen(&w, &worker)), (("Walrus party".into(), NamedBy::Hive, true), true));
    w.ok(World::agent(&worker), register(&worker, "", "Thanking the walruses.", &[]));
    assert_eq!(named(&w, &worker), ("Walrus invites".into(), NamedBy::Hive, false));

    // Never registered, and first registered by an agent.
    let fresh = w.thread(Some(&launch), "First name");
    assert!(!chosen(&w, &fresh));
    w.ok(World::agent(&fresh), register(&fresh, "Agent work title", "What the agent does.", &[]));
    assert!(chosen(&w, &fresh));
}

/// An agent registering under the very title its thread already has
/// chooses it: the thread's own from then on, whether the hub or its first
/// words gave it, with no rename told, for nothing it reads as changed.
#[test]
fn registering_under_the_title_it_has_makes_it_the_threads_own_without_a_rename() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hubs = untitled(&mut w, &launch, "Plan the walrus launch party");
    w.ok(Actor::Hub, rename(&hubs, "Walrus party"));
    let words = untitled(&mut w, &launch, "Plan the walrus gala");
    for (thread, title) in [(&hubs, "Walrus party"), (&words, "Plan the walrus gala")] {
        let done = w.ok(World::agent(thread), register(thread, title, "Booking the walrus.", &[]));
        assert!(events_of(&done.events, EventKind::ThreadRenamed).is_empty(), "{title}");
        assert_eq!(named(&w, thread), (title.into(), NamedBy::Hive, false));
        // Its own still at an untitled update after.
        w.ok(World::agent(thread), register(thread, "", "Inviting the walrus.", &[]));
        assert_eq!(named(&w, thread), (title.into(), NamedBy::Hive, false));
    }
    // The member's stays his.
    let his = w.thread(Some(&launch), "My walrus");
    w.ok(w.member(), rename(&his, "My walrus"));
    w.ok(World::agent(&his), register(&his, "My walrus", "Booking the walrus.", &[]));
    assert_eq!(named(&w, &his), ("My walrus".into(), NamedBy::Member, false));
}

fn finish(thread: &ThreadId, title: &str, desc: &str, paths: &[&str], expect: Option<u32>) -> Command {
    let mut command = register(thread, title, desc, paths);
    if let Command::ThreadRegister(a) = &mut command {
        a.reason = Some(RegReason::Finish);
        a.expect_revision = expect;
    }
    command
}

/// HM-11b (HM-11 Review 1 R1): saying it finished is a revision of its
/// own, even with every field the same, so the latest reason says so; said
/// again it is only a confirmation. Either honours `expect_revision`, and
/// the index still finds the thread once.
#[test]
fn a_finish_with_the_same_fields_is_a_revision_once_and_then_a_confirmation() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);
    w.ok(me.clone(), register(&worker, "Quokka ledger", "Reconciling the quokka ledger.", &["crates/ledger/src/quokka.rs"]));
    let before = reg(&w, &worker);
    assert_eq!(before.revision_count, 1);

    // A compare-and-set against a revision it is not at is refused, and
    // writes nothing.
    w.pass(10 * MINUTE);
    let stale = w.refused(me.clone(), finish(&worker, "Quokka ledger", "Reconciling the quokka ledger.", &["crates/ledger/src/quokka.rs"], Some(0)));
    assert!(matches!(&stale, Rejected::Invalid { reason } if reason.contains(REGISTRATION_MOVED)), "{stale:?}");
    assert_eq!(reg(&w, &worker), before);

    // The same fields, finished: a revision of its own.
    let done = w.ok(me.clone(), finish(&worker, "Quokka ledger", "Reconciling the quokka ledger.", &["crates/ledger/src/quokka.rs"], Some(1)));
    assert_eq!(done.output, Output::Registered { thread: worker.clone(), seq: 2, changed: true, note: None });
    let registered = events_of(&done.events, EventKind::ThreadRegistered);
    assert_eq!((registered[0].detail["reason"].as_str(), registered[0].detail["changed"].as_bool()), (Some("finish"), Some(true)));
    let finished = reg(&w, &worker);
    assert_eq!((finished.revision_count, finished.updated_at, finished.verified_at), (2, w.now, w.now));
    assert_eq!(finished.registered_at, before.registered_at);
    assert_eq!((finished.current_title.as_str(), finished.current_desc.as_str()), ("Quokka ledger", "Reconciling the quokka ledger."));
    let all = history(&w, &worker);
    assert_eq!(all.iter().map(|r| (r.seq, r.reason)).collect::<Vec<_>>(), [(1, RegReason::Initial), (2, RegReason::Finish)]);
    assert_eq!(all[1].by, me);
    assert_eq!(all[1].focus_paths, ["crates/ledger/src/quokka.rs"]);

    // Said again: a confirmation, never a third revision, and a stale
    // compare-and-set is still refused.
    w.pass(10 * MINUTE);
    assert!(invalid(&w.refused(me.clone(), finish(&worker, "Quokka ledger", "Reconciling the quokka ledger.", &["crates/ledger/src/quokka.rs"], Some(1)))));
    let again = w.ok(me.clone(), finish(&worker, "Quokka ledger", "Reconciling the quokka ledger.", &["crates/ledger/src/quokka.rs"], Some(2)));
    assert_eq!(again.output, Output::Registered { thread: worker.clone(), seq: 2, changed: false, note: None });
    let confirmed = reg(&w, &worker);
    assert_eq!((confirmed.revision_count, confirmed.updated_at, confirmed.verified_at), (2, finished.updated_at, w.now), "a confirmation is not an update");
    assert_eq!(history(&w, &worker).len(), 2);
    let summary = w.store.registration_summary(&worker).unwrap();
    assert_eq!(summary, RegistrationSummary { has_non_hub_revision: true, has_non_hub_desc: true, latest_reason: Some(RegReason::Finish) });

    // The index finds it once by its words, with both revisions.
    let found = index(&w, &w.member(), serde_json::json!({ "query": "quokka ledger", "all_projects": true, "include_history": true }));
    assert_eq!(ids(&found), std::slice::from_ref(&worker));
    assert_eq!((found.threads[0].current.seq, found.threads[0].current.reason), (2, RegReason::Finish));
    assert_eq!(found.threads[0].history.iter().map(|r| (r.seq, r.reason)).collect::<Vec<_>>(), [(1, RegReason::Initial)], "the revisions before the current one");
    assert_eq!(found.threads[0].history_total, 2);

    // Back at work it updates as before; a finish after that is a revision
    // again.
    w.pass(10 * MINUTE);
    w.ok(me.clone(), register(&worker, "Quokka ledger", "Reopened: one more quokka column.", &["crates/ledger/src/quokka.rs"]));
    let reopened = w.ok(me, finish(&worker, "Quokka ledger", "Reopened: one more quokka column.", &["crates/ledger/src/quokka.rs"], None));
    assert_eq!(reopened.output, Output::Registered { thread: worker.clone(), seq: 4, changed: true, note: None });
    assert_eq!(history(&w, &worker).iter().map(|r| r.reason).collect::<Vec<_>>(), [RegReason::Initial, RegReason::Finish, RegReason::Update, RegReason::Finish]);
}

/// What a finished thread that confirms its registration with its kept
/// `focus_paths` left out is told.
const STILL_FINISHED: &str = "still finished: pass focus_paths to hold them again";

/// A finished thread woken for more edits that registers the same title and
/// description without its `focus_paths` stays finished, its paths holding
/// nothing: the answer says how to hold them again, and doing so reopens
/// it. Nothing is said where it would be no news (not finished, or saying
/// again that it is), no use (the hourly re-confirmation never reopens one)
/// or about nothing (no paths kept, or just cleared).
#[test]
fn a_finished_thread_confirming_without_its_paths_is_told_how_to_hold_them_again() {
    const PATH: &str = "crates/ledger/src/quokka.rs";
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);
    let desc = "Reconciling the quokka ledger.";
    let said = |w: &mut World, desc: &str, paths: Option<&[&str]>, reason: Option<RegReason>| {
        let Command::ThreadRegister(a) = register(&worker, "Quokka ledger", desc, paths.unwrap_or_default()) else { unreachable!() };
        let command = Command::ThreadRegister(ThreadRegister { focus_paths: paths.and(a.focus_paths.clone()), reason, ..a });
        w.pass(MINUTE);
        match w.ok(me.clone(), command).output {
            Output::Registered { seq, changed, note, .. } => (seq, changed, note),
            other => panic!("not a registration: {other:?}"),
        }
    };
    let told = || Some(STILL_FINISHED.to_owned());

    // Under way, its paths left out: they hold work back already.
    assert_eq!(said(&mut w, desc, Some(&[PATH]), None), (1, true, None));
    assert_eq!(said(&mut w, desc, None, None), (1, false, None), "not finished");

    // Finished: told, but for a reason giving them would not reopen it under.
    assert_eq!(said(&mut w, desc, None, Some(RegReason::Finish)), (2, true, None));
    for (reason, note) in [(None, told()), (Some(RegReason::Update), told()), (Some(RegReason::Finish), None), (Some(RegReason::HourlyRefresh), None)] {
        assert_eq!(said(&mut w, desc, None, reason), (2, false, note), "{reason:?}");
    }

    // Doing as told reopens it, and there is nothing more to say.
    assert_eq!(said(&mut w, desc, Some(&[PATH]), None), (3, true, None));
    assert_eq!(said(&mut w, desc, None, None), (3, false, None), "reopened");

    // A description cut to fit, said again: the cut and the hint both.
    let long = "quokka ".repeat(40);
    let (_, changed, cut) = said(&mut w, &long, None, Some(RegReason::Finish));
    let cut = cut.expect("the cut is said");
    assert!(changed && !cut.contains(STILL_FINISHED), "{cut}");
    assert_eq!(said(&mut w, &long, None, None), (4, false, Some(format!("{cut}; {STILL_FINISHED}"))));

    // Its paths cleared, then finished: none kept to hold.
    assert_eq!(said(&mut w, desc, Some(&[]), Some(RegReason::Finish)), (5, true, None));
    assert_eq!(said(&mut w, desc, None, None), (5, false, None), "no paths kept");
}

/// HM-11b follow-up (Audit M4): a thread whose very first registration says
/// it finished, naming no paths, is at revision 1 with `finish` its reason,
/// not `initial`. A `lineage_note` changed alone is no revision, so it
/// leaves `finish` standing; a changed description moves it on.
#[test]
fn a_first_registration_may_say_finish_and_only_changed_fields_move_it_on() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);
    assert!(w.store.registration(&worker).unwrap().is_none(), "the premise: never registered");
    let said = |desc: &str, reason: Option<RegReason>, note: Option<&str>| {
        Command::ThreadRegister(ThreadRegister {
            thread: Some(worker.clone()),
            title: "Numbat audit".into(),
            short_desc: desc.into(),
            focus_paths: None,
            lineage_note: note.map(str::to_owned),
            reason,
            expect_revision: None,
        })
    };
    let latest = |w: &World| w.store.registration_summary(&worker).unwrap().latest_reason;

    let first = w.ok(me.clone(), said("Audited the numbat rows.", Some(RegReason::Finish), None));
    assert_eq!(first.output, Output::Registered { thread: worker.clone(), seq: 1, changed: true, note: None });
    assert_eq!(history(&w, &worker).iter().map(|r| (r.seq, r.reason)).collect::<Vec<_>>(), [(1, RegReason::Finish)]);
    assert_eq!(latest(&w), Some(RegReason::Finish));
    assert!(reg(&w, &worker).focus_paths.is_empty());

    w.pass(MINUTE);
    let noted = w.ok(me.clone(), said("Audited the numbat rows.", None, Some("asked for by the ledger")));
    assert_eq!(noted.output, Output::Registered { thread: worker.clone(), seq: 1, changed: false, note: None });
    assert_eq!(latest(&w), Some(RegReason::Finish));

    w.pass(MINUTE);
    let moved = w.ok(me, said("Auditing the numbat columns.", None, None));
    assert_eq!(moved.output, Output::Registered { thread: worker.clone(), seq: 2, changed: true, note: None });
    assert_eq!(latest(&w), Some(RegReason::Update));
}

/// HM-11b (HM-11 Review 1 M4): a registration's summary is read without
/// its history, and says what its history says: who wrote a revision and
/// the latest reason, for a thread never registered, the hub's alone, an
/// agent's update and its finish.
#[test]
fn a_registrations_summary_says_what_its_whole_history_says() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let summary_of = |w: &World| w.store.registration_summary(&worker).unwrap();
    let from_history = |w: &World| {
        let all = history(w, &worker);
        let wrote = |i: usize| i == 0 || all[i - 1].short_desc != all[i].short_desc;
        RegistrationSummary {
            has_non_hub_revision: all.iter().any(|r| r.by != Actor::Hub),
            has_non_hub_desc: all.iter().enumerate().any(|(i, r)| r.by != Actor::Hub && wrote(i)),
            latest_reason: all.last().map(|r| r.reason),
        }
    };
    assert_eq!(summary_of(&w), RegistrationSummary::default(), "never registered");
    assert_eq!(summary_of(&w), from_history(&w));

    w.ok(Actor::Hub, register(&worker, "Wombat export", "The hub's words for it.", &[]));
    assert_eq!(summary_of(&w), RegistrationSummary { has_non_hub_revision: false, has_non_hub_desc: false, latest_reason: Some(RegReason::Initial) });
    assert_eq!(summary_of(&w), from_history(&w));

    // Paths alone, then a title alone: the hub's words, kept, are its own.
    for (title, paths) in [("", &["crates/export/src/lib.rs"][..]), ("Wombat rows", &["crates/export/src/rows.rs"][..])] {
        w.pass(MINUTE);
        w.ok(World::agent(&worker), register(&worker, title, "", paths));
        assert_eq!(history(&w, &worker).last().map(|r| (r.by.clone(), r.short_desc.clone())), Some((World::agent(&worker), "The hub's words for it.".to_owned())));
        assert_eq!(summary_of(&w), RegistrationSummary { has_non_hub_revision: true, has_non_hub_desc: false, latest_reason: Some(RegReason::Update) }, "{title}");
        assert_eq!(summary_of(&w), from_history(&w));
    }

    w.pass(MINUTE);
    w.ok(World::agent(&worker), register(&worker, "Wombat export", "Exporting wombat rows.", &["crates/export/src/lib.rs"]));
    assert_eq!(summary_of(&w), RegistrationSummary { has_non_hub_revision: true, has_non_hub_desc: true, latest_reason: Some(RegReason::Update) });
    assert_eq!(summary_of(&w), from_history(&w));

    // A later revision of the hub's keeps what the agent wrote.
    w.pass(MINUTE);
    let mut hub_update = register(&worker, "", "The hub's summary, kept current.", &[]);
    if let Command::ThreadRegister(a) = &mut hub_update {
        a.reason = Some(RegReason::Update);
    }
    w.ok(Actor::Hub, hub_update);
    assert_eq!(summary_of(&w), RegistrationSummary { has_non_hub_revision: true, has_non_hub_desc: true, latest_reason: Some(RegReason::Update) });
    assert_eq!(summary_of(&w), from_history(&w));

    w.pass(MINUTE);
    w.ok(World::agent(&worker), finish(&worker, "Wombat export", "The hub's summary, kept current.", &["crates/export/src/lib.rs"], None));
    assert_eq!(summary_of(&w), RegistrationSummary { has_non_hub_revision: true, has_non_hub_desc: true, latest_reason: Some(RegReason::Finish) });
    assert_eq!(summary_of(&w), from_history(&w));
}

/// HM-11b (Audit P2-1, and its follow-up): the hourly check-in names the
/// paths a thread registered, after its unchanged opening, and says that
/// left out they stay, `[]` clears them and which new ones are taken. A
/// thread re-confirming from the reminder with its title and description
/// alone keeps them; one with none is told the same, naming none.
#[test]
fn the_hourly_check_in_names_the_registered_paths_and_that_leaving_them_out_keeps_them() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    let me = World::agent(&worker);
    w.ok(me.clone(), register(&worker, "Gateway pick", "Choosing the gateway.", &["crates/hub/src/gateway.rs", "crates/proto/src/lib.rs"]));
    let text = pill_record::registry_reminder(Some(&reg(&w, &worker)));
    assert!(text.starts_with("Hourly check-in: your thread registration is over an hour old (`Gateway pick` — `Choosing the gateway.`)."), "{text}");
    assert!(text.contains("Its focus paths: `crates/hub/src/gateway.rs`, `crates/proto/src/lib.rs`."), "{text}");
    assert!(text.ends_with("if it is still current: `focus_paths` left out stay, `[]` clears them; new ones are specific files or leaf folders at least 4 levels deep (not a 4-level `src` or `lib`)."), "{text}");

    // Re-confirmed from the reminder with title and description alone: only
    // a confirmation, the paths still there. Once it said it finished, that
    // stays its latest reason through such a confirmation too.
    let reconfirm = |reason: Option<RegReason>| {
        let Command::ThreadRegister(a) = register(&worker, "Gateway pick", "Choosing the gateway.", &[]) else { unreachable!() };
        Command::ThreadRegister(ThreadRegister { focus_paths: None, reason, ..a })
    };
    for (reason, seq, changed, latest, note) in [
        (Some(RegReason::HourlyRefresh), 1, false, RegReason::Initial, None),
        (Some(RegReason::Finish), 2, true, RegReason::Finish, None),
        (Some(RegReason::HourlyRefresh), 2, false, RegReason::Finish, None),
        (Some(RegReason::Update), 2, false, RegReason::Finish, Some(STILL_FINISHED)),
        (None, 2, false, RegReason::Finish, Some(STILL_FINISHED)),
    ] {
        w.pass(MINUTE);
        let said = w.ok(me.clone(), reconfirm(reason));
        assert_eq!(said.output, Output::Registered { thread: worker.clone(), seq, changed, note: note.map(str::to_owned) });
        assert_eq!(reg(&w, &worker).focus_paths, ["crates/hub/src/gateway.rs", "crates/proto/src/lib.rs"]);
        assert_eq!(w.store.registration_summary(&worker).unwrap().latest_reason, Some(latest));
    }

    // `[]` clears them.
    w.pass(MINUTE);
    w.ok(me.clone(), register(&worker, "Gateway pick", "Choosing the gateway.", &[]));
    assert!(reg(&w, &worker).focus_paths.is_empty());
    let text = pill_record::registry_reminder(Some(&reg(&w, &worker)));
    assert_eq!(
        text,
        "Hourly check-in: your thread registration is over an hour old (`Gateway pick` — `Choosing the gateway.`). Call `thread_register` to update it if your focus shifted, or re-confirm it with the same fields if it is still current: `focus_paths` left out stay, `[]` clears them; new ones are specific files or leaf folders at least 4 levels deep (not a 4-level `src` or `lib`)."
    );
}

/// Memory's search held to a range finds a thread by its one revision in
/// it, however many of its others say the words outside it; a range none
/// of them went on in finds nothing.
#[test]
fn a_range_finds_a_busy_thread_by_its_one_revision_in_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let busy = registered(&mut w, new_thread(Some(&launch), "Giraffe census"), "Counting the giraffe herd.");
    let first = reg(&w, &busy).registered_at;
    for n in 0..30 {
        w.pass(HOUR);
        w.ok(w.member(), register(&busy, &format!("Giraffe count {n}"), "Counting the giraffe herd again.", &[]));
    }
    let search = |after: Option<Millis>, before: Option<Millis>| {
        let range = TimeRange { after, before };
        w.store.registry_search_in(&w.member(), "giraffe", &RecallFilter::default(), &range, 5).unwrap()
    };
    let early = search(None, Some(first + 1));
    assert_eq!(early.len(), 1);
    assert_eq!((early[0].thread.clone(), early[0].matched.title.as_str()), (busy.clone(), "Giraffe census"));
    assert_eq!(early[0].timeline.len(), 31, "its whole timeline comes with it");
    // The revision under way in a range, though written before it.
    let tenth = history(&w, &busy)[10].at;
    let during = search(Some(tenth + 1), Some(tenth + 2));
    assert_eq!(during.len(), 1);
    assert_eq!(during[0].matched.title, "Giraffe count 9");
    assert!(search(None, Some(first)).is_empty(), "before it was registered");
    assert_eq!(search(None, None).len(), 1, "once, with no range");
}
