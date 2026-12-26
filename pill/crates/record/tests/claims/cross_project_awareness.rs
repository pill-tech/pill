//! HM-10: a project says what it is for (`project.set_description`), and
//! a thread of one project tells another open project's Hive what bears on
//! it (`discussion.create`, `thread.ask_peer`) without going through the
//! owner's assistant, never across a sealed wall.
//!
//! Run with `cargo test -p pill-record --test claims cross_project_awareness::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn seal(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    compartment
}

fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn describe(project: &ProjectId, description: Option<&str>) -> Command {
    Command::ProjectSetDescription(ProjectSetDescription { project: project.clone(), description: description.map(str::to_owned) })
}

fn description_of(w: &World, project: &ProjectId) -> Option<String> {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().description
}

fn reader_in(w: &mut World, project: &ProjectId, title: &str) -> ThreadId {
    let role = w.role(&format!("Reviewer of {title}"), |role| {
        role.scope = Scope::Project { project: project.clone() };
        role.reads_only = true;
    });
    w.thread_in(project, &role, title)
}

/// A refusal as words, the id it names said as `<id>`: what tells a
/// sealed project from one that is not there, if anything does.
fn said(refused: &Rejected, id: &str) -> String {
    serde_json::to_string(refused).unwrap().replace(id, "<id>")
}

fn discuss(project: &ProjectId, title: &str) -> Command {
    Command::DiscussionCreate(DiscussionCreate { project: project.clone(), title: title.into(), first_message: format!("{title}: it bears on your work."), mentions: vec![], from_thread: None })
}

fn ask(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadAskPeer(ThreadAskPeer { thread: thread.clone(), text: text.into(), blocking: false, wait: None })
}

/// Made with one, set, cleared, the same again skipped; trimmed; one line
/// of at most 300 characters with no control, reordering or invisible
/// mark; said in an event; kept in the row's JSON only when set.
#[test]
fn a_projects_description_is_one_safe_line_set_and_cleared() {
    let mut w = World::new();
    let made_with: ProjectId = made(&w.ok(w.member(), command("project.create", json!({ "name": "Spring launch", "description": "  Ships the spring campaign.  " }))));
    assert_eq!(description_of(&w, &made_with).as_deref(), Some("Ships the spring campaign."));
    let launch = w.project("Office move");
    assert_eq!(description_of(&w, &launch), None);
    let row = serde_json::to_value(w.store.find::<Project>(launch.as_str()).unwrap().unwrap()).unwrap();
    assert!(row.get("description").is_none(), "none is not kept: {row}");

    let set = w.ok(w.member(), describe(&launch, Some("Moves the office to the new building.")));
    assert_eq!(set.output, Output::Done);
    let event = events_of(&set.events, EventKind::ProjectDescriptionSet)[0];
    assert_eq!(event.detail["description"], json!("Moves the office to the new building."));
    assert_eq!(description_of(&w, &launch).as_deref(), Some("Moves the office to the new building."));
    // The same words again change nothing.
    let again = w.ok(w.member(), describe(&launch, Some(" Moves the office to the new building. ")));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert!(events_of(&again.events, EventKind::ProjectDescriptionSet).is_empty());

    // 300 characters is the most.
    let most = "d".repeat(PROJECT_DESCRIPTION_MAX);
    w.ok(w.member(), describe(&launch, Some(&most)));
    assert_eq!(description_of(&w, &launch), Some(most.clone()));
    let refused = w.refused(w.member(), describe(&launch, Some(&"d".repeat(PROJECT_DESCRIPTION_MAX + 1))));
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("at most 300 characters"), "{refused:?}");
    for unsafe_text in ["Two\nlines", "A tab\there", "Reordered \u{202E}txet", "Hidden\u{200B}mark", "Tag \u{E0041}", "Line\u{2028}separator"] {
        let refused = w.refused(w.member(), describe(&launch, Some(unsafe_text)));
        assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("one line"), "{unsafe_text:?}: {refused:?}");
        let refused = w.refused(w.member(), command("project.create", json!({ "name": "Unsafe", "description": unsafe_text })));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{unsafe_text:?}: {refused:?}");
    }
    assert_eq!(description_of(&w, &launch), Some(most), "nothing refused was kept");

    // Left out, or empty, it is cleared.
    let cleared = w.ok(w.member(), describe(&launch, None));
    assert_eq!(events_of(&cleared.events, EventKind::ProjectDescriptionSet)[0].detail["description"], json!(null));
    assert_eq!(description_of(&w, &launch), None);
    w.ok(w.member(), describe(&launch, Some("Back again.")));
    w.ok(w.member(), describe(&launch, Some("   ")));
    assert_eq!(description_of(&w, &launch), None);
    let skipped = w.ok(w.member(), describe(&launch, None));
    assert!(matches!(skipped.output, Output::Skipped { .. }), "{:?}", skipped.output);
}

/// The member, the hub and the project's own Hive set it. A worker or a
/// reader of the project, another project's Hive or worker, and a thread
/// outside projects are refused, and change nothing. A project across a
/// sealed wall (either way), and any project from a straddler (its own
/// too), reads word for word as one that is not there.
#[test]
fn only_the_member_and_the_projects_own_hive_describe_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("Office move");
    let client = w.project("Client audit");
    seal(&mut w, &client, "Client");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Draft the post");
    let reader = reader_in(&mut w, &launch, "Review the post");
    let other_hive = w.hive(&office);
    let other_worker = w.thread(Some(&office), "Pack the boxes");
    let outside = w.thread(None, "Plan the week");
    let sealed_hive = w.hive(&client);
    let straddler = helper_of(&mut w, &sealed_hive, Some(&launch), "Spring launch, from the audit");

    let set = w.ok(World::agent(&hive), describe(&launch, Some("Ships the spring campaign.")));
    assert_eq!(set.output, Output::Done);
    assert_eq!(description_of(&w, &launch).as_deref(), Some("Ships the spring campaign."));
    w.hub(describe(&launch, Some("Set by the hub."))).unwrap();
    assert_eq!(description_of(&w, &launch).as_deref(), Some("Set by the hub."));

    for (who, by) in [("its worker", &worker), ("its reader", &reader), ("another project's Hive", &other_hive), ("another project's worker", &other_worker), ("a thread outside projects", &outside)] {
        let refused = w.refused(World::agent(by), describe(&launch, Some("Not theirs to say.")));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}: {refused:?}");
        assert!(refused.to_string().contains("the member or the project's own Hive"), "{who}: {refused}");
        assert_eq!(w.store.all::<Ask>().unwrap().len(), 0, "{who}: nothing asked of the member");
    }
    assert_eq!(description_of(&w, &launch).as_deref(), Some("Set by the hub."), "nothing refused was kept");

    // A sealed project from open work, an open one from sealed work, and
    // any from a straddler: as a project that is not there.
    let missing: ProjectId = IdGen::new().id(42);
    let as_missing = |w: &mut World, by: &ThreadId| said(&w.refused(World::agent(by), describe(&missing, Some("Who is there?"))), missing.as_str());
    for (who, by, project) in [("an open Hive, a sealed project", &hive, &client), ("a sealed Hive, an open project", &sealed_hive, &launch), ("a straddler, its own project", &straddler, &launch), ("a straddler, a sealed project", &straddler, &client)] {
        let refused = w.refused(World::agent(by), describe(project, Some("Who is there?")));
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Project), "{who}: {refused:?}");
        assert_eq!(said(&refused, project.as_str()), as_missing(&mut w, by), "{who}: told apart from a missing project");
    }
    assert_eq!(description_of(&w, &client), None);
    // The sealed project's own Hive describes its own.
    w.ok(World::agent(&sealed_hive), describe(&client, Some("Audits the client's books.")));
    assert_eq!(description_of(&w, &client).as_deref(), Some("Audits the client's books."));
}

/// A worker of one open project opens a discussion with another open
/// project's Hive, and asks that Hive directly; a reader does neither, a
/// project's own threads still ask its Hive with an ask, and nothing
/// crosses a sealed wall either way, refused as a project or thread not
/// there.
#[test]
fn a_worker_tells_another_projects_hive_what_bears_on_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("Office move");
    let client = w.project("Client audit");
    seal(&mut w, &client, "Client");
    let worker = w.thread(Some(&launch), "Book the venue");
    let reader = reader_in(&mut w, &launch, "Review the venue");
    let office_hive = w.hive(&office);
    let office_worker = w.thread(Some(&office), "Pack the boxes");
    let sealed_hive = w.hive(&client);
    let sealed_worker = w.thread(Some(&client), "Check the ledger");

    // A discussion opened there, linked back to the worker.
    let opened = w.ok(World::agent(&worker), discuss(&office, "The venue moves on the 12th"));
    let started: ThreadId = made(&opened);
    let row = w.store.find::<Thread>(started.as_str()).unwrap().unwrap();
    assert_eq!(row.project.as_ref(), Some(&office));
    assert!(matches!(&row.origin, ThreadOrigin::Thread { thread } if thread == &worker), "{:?}", row.origin);
    // And its Hive asked directly.
    let asked = w.ok(World::agent(&worker), ask(&office_hive, "Does the move clash with the venue?"));
    assert!(matches!(asked.output, Output::PeerAsked { .. }), "{:?}", asked.output);

    // A reader flags it to its own Hive instead.
    let refused = w.refused(World::agent(&reader), discuss(&office, "Seen in review"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("only reads"), "{refused:?}");
    let refused = w.refused(World::agent(&reader), ask(&office_hive, "Seen in review"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("ask.raise"), "{refused:?}");

    // Its own Hive is still asked with an ask.
    let refused = w.refused(World::agent(&office_worker), ask(&office_hive, "May I widen the scope?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("use ask.raise"), "{refused:?}");

    // Never across a sealed wall, either way: as no project, no thread.
    let missing: ProjectId = IdGen::new().id(42);
    for (who, by, project) in [("open into sealed", &worker, &client), ("sealed into open", &sealed_worker, &office), ("a reader into sealed", &reader, &client)] {
        let refused = w.refused(World::agent(by), discuss(project, "Across the wall"));
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Project), "{who}: {refused:?}");
        let as_missing = said(&w.refused(World::agent(by), discuss(&missing, "Across the wall")), missing.as_str());
        assert_eq!(said(&refused, project.as_str()), as_missing, "{who}: told apart from a missing project");
    }
    let nobody: ThreadId = IdGen::new().id(43);
    for (who, by, hive) in [("open asks sealed", &worker, &sealed_hive), ("sealed asks open", &sealed_worker, &office_hive)] {
        let refused = w.refused(World::agent(by), ask(hive, "Across the wall"));
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thread), "{who}: {refused:?}");
        let as_missing = said(&w.refused(World::agent(by), ask(&nobody, "Across the wall")), nobody.as_str());
        assert_eq!(said(&refused, hive.as_str()), as_missing, "{who}: told apart from a missing thread");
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

/// A discussion is a new Hive of its project: a project's own worker never
/// opens one there (its question for its Hive is an ask), and nothing is
/// made; its own Hive does, and a worker of another open project does.
#[test]
fn a_projects_own_worker_asks_its_hive_rather_than_opening_a_discussion() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("Office move");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Book the venue");
    let threads = w.store.all::<Thread>().unwrap().len();
    let refused = w.refused(World::agent(&worker), discuss(&launch, "A second Hive"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("use ask.raise"), "{refused:?}");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "nothing was made");
    // A helper the worker starts, in the project (in the worker's role),
    // is refused alike.
    let mut start = new_thread(Some(&launch), "Book the venue, the caterer");
    start.parent = Some(ThreadParent { thread: worker.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(start)));
    assert!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().role.is_some(), "a worker's helper takes a role");
    let refused = w.refused(World::agent(&helper), discuss(&launch, "A second Hive"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("use ask.raise"), "{refused:?}");
    // Its own Hive opens one there; the worker opens one in another project.
    let opened: ThreadId = made(&w.ok(World::agent(&hive), discuss(&launch, "Plan the next wave")));
    assert_eq!(w.store.find::<Thread>(opened.as_str()).unwrap().unwrap().project.as_ref(), Some(&launch));
    let elsewhere: ThreadId = made(&w.ok(World::agent(&worker), discuss(&office, "The venue moves on the 12th")));
    assert_eq!(w.store.find::<Thread>(elsewhere.as_str()).unwrap().unwrap().project.as_ref(), Some(&office));
}

/// A contact's conversation never opens a discussion, asks a Hive or
/// describes a project; a routine's run never describes one; and a thread
/// that only reads, in a project or outside every project, asks no Hive
/// directly.
#[test]
fn a_contact_a_routine_and_a_reader_reach_no_hive_and_describe_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let contact = contact_conversation(&mut w);
    for (what, command) in [
        ("discussion.create", discuss(&launch, "Hello from Maya")),
        ("thread.ask_peer", ask(&hive, "Hello from Maya")),
        ("project.set_description", describe(&launch, Some("Maya's words."))),
    ] {
        let refused = w.refused(World::agent(&contact), command);
        // A trusted contact shares the hive mind (Assistant Hive Mind S2):
        // it may ask its circle's threads, and a Hive is none of them, read
        // as no thread at all.
        let hidden = what == "thread.ask_peer" && matches!(refused, Rejected::NotFound { .. });
        assert!(hidden || matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
    }
    assert_eq!(description_of(&w, &launch), None);

    let create = json!({ "scope": { "kind": "project", "project": launch }, "name": "Nightly", "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
    let routine: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let refused = w.refused(Actor::Routine { routine }, describe(&launch, Some("Said by a routine.")));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(description_of(&w, &launch), None);

    // A thread that only reads, outside every project, asks no Hive
    // directly either (as it opens no discussion).
    // (A helper outside projects of a project's reader reads only too.)
    let in_project = reader_in(&mut w, &launch, "Audit the books");
    let reader = helper_of(&mut w, &in_project, None, "Read the books");
    assert!(w.store.find::<Thread>(reader.as_str()).unwrap().unwrap().project.is_none());
    let refused = w.refused(World::agent(&reader), ask(&hive, "Seen in the books"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("ask.raise"), "{refused:?}");
    let refused = w.refused(World::agent(&reader), discuss(&launch, "Seen in the books"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("only reads"), "{refused:?}");
    // The owner's thread outside projects that writes still asks it.
    let outside = w.thread(None, "Plan the week");
    let asked = w.ok(World::agent(&outside), ask(&hive, "What ships this week?"));
    assert!(matches!(asked.output, Output::PeerAsked { .. }), "{:?}", asked.output);
}
