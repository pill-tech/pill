//! Stories about a Home thread registering itself from the member's first
//! message: a thread outside every project is in the work registry from
//! its first turn, with what the member asked as its description, its
//! name kept as it is, and only as far as its readers may see it. A
//! project's thread registers the same way (`project_auto_register.rs`).
//!
//! Run with `cargo test -p pill-record --test projects home_auto_register::`.

use crate::common;

use common::*;
use pill_proto::attach::SendAttached;
use pill_proto::command::*;
use pill_proto::reads::*;
use pill_proto::*;

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn attached(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSendAttached(SendAttached {
        thread: thread.clone(),
        text: text.into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    })
}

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

fn home(w: &mut World) -> ThreadId {
    w.thread(None, "")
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

fn cancel(thread: &ThreadId, message: &str) -> Command {
    Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: message.into() })
}

fn edit(thread: &ThreadId, message: &str, text: &str) -> Command {
    Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: thread.clone(), message: message.into(), text: text.into(), mentions: None })
}

fn move_to(thread: &ThreadId, message: &str, to: u32) -> Command {
    Command::ThreadQueuedMove(QueuedMove { thread: thread.clone(), message: message.into(), to })
}

const SENDBLUE: &str = "dev.pill.sendblue";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// An iMessage line on the member's assistant, with his own address on it
/// or not yet.
fn assistant_line(w: &mut World, member_address: Option<ChannelAddress>) {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::Groups,
            addresses: vec!["phone".into(), "email".into(), "group_id".into()],
            voices: false,
            ..PluginOffers::default()
        },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address,
            ..ChannelAdd::default()
        }),
    );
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

/// A Home thread made where a turn may run, so the hub can start one.
fn runnable_home(w: &mut World) -> ThreadId {
    let office = w.place("The office machine", 4);
    let mut create = new_thread(None, "");
    create.place = Some(office);
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

#[test]
fn a_home_threads_first_message_registers_it_and_keeps_its_name_auto() {
    let mut w = World::new();
    let thread = home(&mut w);
    assert_eq!(row(&w, &thread).named_by, NamedBy::Auto);
    assert!(reg(&w, &thread).is_none(), "nothing said yet, nothing registered");

    let sent = w.ok(w.member(), send(&thread, "Plan the spring launch email campaign"));
    let now = reg(&w, &thread).expect("registered on its first message");
    assert_eq!(now.revision_count, 1);
    assert_eq!(now.current_title, "Plan the spring launch email campaign");
    assert_eq!(now.current_desc, "Plan the spring launch email campaign");
    assert!(now.focus_paths.is_empty());
    assert_eq!(now.project, None);
    assert_eq!(now.compartment, None);
    let revs = history(&w, &thread);
    assert_eq!(revs.len(), 1);
    assert_eq!((revs[0].seq, revs[0].reason), (1, RegReason::Initial));
    assert_eq!(revs[0].by, Actor::Hub, "written as the record's own, never the member's");

    // In the same step as the message, said once.
    let said = registered_events(&sent, &thread);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["seq"], 1);
    assert_eq!(said[0]["reason"], serde_json::json!(RegReason::Initial));
    assert_eq!(said[0]["changed"], true);
    assert_eq!(events_of(&sent.events, EventKind::ThreadMessageQueued).len(), 1);

    // Its name stays the one its words gave it, for the small model to better.
    let after = row(&w, &thread);
    assert_eq!(after.named_by, NamedBy::Auto);
    assert_eq!(after.title, "Plan the spring launch email campaign");
    let renames: Vec<_> = events_of(&sent.events, EventKind::ThreadRenamed)
        .into_iter()
        .filter(|e| e.detail["named_by"] != serde_json::json!(NamedBy::Auto))
        .collect();
    assert!(renames.is_empty(), "the registration renames nothing: {renames:?}");
}

#[test]
fn a_message_with_attachments_registers_it_the_same_way_without_the_block() {
    let mut w = World::new();
    let thread = home(&mut w);
    let sent = w.ok(w.member(), attached(&thread, "Draft the onboarding checklist"));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!((now.revision_count, now.current_title.as_str()), (1, "Draft the onboarding checklist"));
    assert_eq!(now.current_desc, "Draft the onboarding checklist");
    assert_eq!(registered_events(&sent, &thread).len(), 1);
    assert_eq!(row(&w, &thread).named_by, NamedBy::Auto);

    // With something attached: the words only, never the block for the agent.
    let other = home(&mut w);
    let launch = w.project("Spring launch");
    let plans = w.discussion(&launch, "Launch plans");
    let mut with_ref = SendAttached {
        thread: other.clone(),
        text: "Compare with this".into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    };
    with_ref.refs.push(pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::Thread, id: plans.to_string() });
    w.ok(w.member(), Command::ThreadSendAttached(with_ref));
    let now = reg(&w, &other).expect("registered");
    assert_eq!(now.current_desc, "Compare with this", "neither the list nor the block for the agent");
    assert_eq!(now.current_title, "Compare with this");
    assert!(row(&w, &other).queued[0].text.contains("Attached:\n"), "the agent still reads what is attached");

    // Nothing but what is attached: sent, and nothing registered.
    let bare = home(&mut w);
    let mut only_ref = SendAttached {
        thread: bare.clone(),
        text: String::new(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    };
    only_ref.refs.push(pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::Thread, id: plans.to_string() });
    let sent = w.ok(w.member(), Command::ThreadSendAttached(only_ref));
    assert_eq!(events_of(&sent.events, EventKind::ThreadMessageQueued).len(), 1);
    assert!(row(&w, &bare).queued[0].text.starts_with("Attached:\n"));
    assert!(reg(&w, &bare).is_none(), "no words of the member's, nothing registered");
    assert!(found(&w, &w.member(), "Attached").is_empty());
}

#[test]
fn a_member_named_home_thread_registers_under_its_name_and_keeps_it() {
    let mut w = World::new();
    let short: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Taxes 2026"))));
    assert_eq!(row(&w, &short).named_by, NamedBy::Member);
    w.ok(w.member(), send(&short, "Gather every receipt from the year"));
    let now = reg(&w, &short).expect("registered");
    assert_eq!(now.current_title, "Taxes 2026");
    assert_eq!(now.current_desc, "Gather every receipt from the year");
    assert_eq!((row(&w, &short).title.as_str(), row(&w, &short).named_by), ("Taxes 2026", NamedBy::Member));

    // A name longer than a registration's title: the registration's is cut,
    // the thread's own is never touched.
    let long_name = format!("{} with a tail", "Quarterly planning for every team ".repeat(3));
    assert!(long_name.chars().count() > MAX_REG_TITLE_CHARS);
    let long: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, &long_name))));
    w.ok(w.member(), send(&long, "Start with the sales team"));
    let now = reg(&w, &long).expect("registered");
    assert_eq!(now.current_title.chars().count(), MAX_REG_TITLE_CHARS);
    assert!(now.current_title.ends_with('…'));
    assert!(now.current_title.starts_with("Quarterly planning for every team"));
    let kept = row(&w, &long);
    assert_eq!((kept.title.as_str(), kept.named_by), (long_name.as_str(), NamedBy::Member));
}

#[test]
fn what_is_registered_is_cleaned_to_one_line_and_cut_on_characters() {
    let mut w = World::new();
    // Breaks, tabs, runs of spaces and control characters are one space.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "  Fix the\r\n\r\n  login\tbug \u{0007}\u{0000} now  \n\nThen ship it."));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!(now.current_desc, "Fix the login bug now Then ship it.");
    assert!(!now.current_title.contains('\n') && !now.current_title.contains('\t'));
    assert!(!now.current_title.chars().any(char::is_control));

    // Long, in emoji and accents: at most 80 and 180 characters, cut with an
    // ellipsis and never inside a character.
    let thread = home(&mut w);
    let text = format!("{} {}", "🚀é日".repeat(50), "word ".repeat(40));
    w.ok(w.member(), send(&thread, &text));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!(now.current_desc.chars().count(), MAX_REG_DESC_CHARS);
    assert!(now.current_desc.ends_with('…'));
    assert!(now.current_desc.starts_with("🚀é日🚀é日"));
    assert!(now.current_title.chars().count() <= MAX_REG_TITLE_CHARS);
    assert!(now.current_title.starts_with("🚀é日"));

    // One long word: cut at 80 and 180.
    let thread = home(&mut w);
    let long = "A".repeat(300);
    w.ok(w.member(), send(&thread, &long));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!(now.current_title.chars().count(), MAX_REG_TITLE_CHARS);
    assert_eq!(now.current_desc.chars().count(), MAX_REG_DESC_CHARS);
    assert!(now.current_title.ends_with('…') && now.current_desc.ends_with('…'));

    // Nothing but control characters: the message is sent, nothing registered.
    let thread = home(&mut w);
    let sent = w.ok(w.member(), send(&thread, "\u{0000}\u{0007}\u{001b}"));
    assert_eq!(events_of(&sent.events, EventKind::ThreadMessageQueued).len(), 1);
    assert!(reg(&w, &thread).is_none());
    assert_eq!(row(&w, &thread).queued.len(), 1);

    // A first line of nothing but a control character: the title is the
    // words, never empty.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "\u{7}\nFix the login bug"));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str()), ("Fix the login bug", "Fix the login bug"));
    // A member's name of nothing but a control character: the same.
    let named: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "\u{7}"))));
    assert_eq!(row(&w, &named).named_by, NamedBy::Member);
    w.ok(w.member(), send(&named, "Fix the login bug"));
    assert_eq!(reg(&w, &named).expect("registered").current_title, "Fix the login bug");
}

#[test]
fn a_second_message_before_the_first_turn_registers_nothing_more() {
    let mut w = World::new();
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Book the venue"));
    let second = w.ok(w.member(), send(&thread, "Actually, compare three venues first"));
    assert!(registered_events(&second, &thread).is_empty());
    let now = reg(&w, &thread).expect("registered");
    assert_eq!(now.revision_count, 1);
    assert_eq!(now.current_desc, "Book the venue");
    assert_eq!(history(&w, &thread).len(), 1);
}

#[test]
fn a_home_thread_that_has_had_a_turn_is_never_registered_by_a_message() {
    let mut w = World::new();
    // A turn running and none finished: a message in it registers nothing.
    let running = runnable_home(&mut w);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: running.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    assert!(row(&w, &running).turn.is_some());
    w.ok(w.member(), send(&running, "Keep going with the report"));
    assert!(reg(&w, &running).is_none());

    // A turn finished: its next message (turn 2 on) registers nothing.
    w.hub(Command::HubTurnEnded(OnThread { thread: running.clone() })).unwrap();
    let over = row(&w, &running);
    assert!(over.turn.is_none() && over.last_turn.is_some(), "{over:?}");
    w.ok(w.member(), send(&running, "One more thing about the report"));
    assert!(reg(&w, &running).is_none());
}

#[test]
fn a_home_thread_registered_when_made_keeps_what_it_was_made_with() {
    let mut w = World::new();
    let mut create = new_thread(None, "Garden plan");
    create.short_desc = Some("Planning the spring garden beds.".into());
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_eq!(reg(&w, &thread).unwrap().revision_count, 1);
    let sent = w.ok(w.member(), send(&thread, "Start with tomatoes"));
    assert!(registered_events(&sent, &thread).is_empty());
    let now = reg(&w, &thread).unwrap();
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Planning the spring garden beds."));
}

#[test]
fn the_agent_refines_what_the_first_message_registered() {
    let mut w = World::new();
    // Named from its words: the agent's registration names it.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Look into the flaky login test"));
    assert_eq!(reg(&w, &thread).unwrap().revision_count, 1);
    w.ok(World::agent(&thread), register(&thread, "Flaky login test", "Tracing a race in the session store.", &["src/session.rs"]));
    let now = reg(&w, &thread).unwrap();
    assert_eq!(now.revision_count, 2);
    assert_eq!(now.current_title, "Flaky login test");
    assert_eq!(now.current_desc, "Tracing a race in the session store.");
    assert_eq!(now.focus_paths, ["src/session.rs"]);
    assert_eq!(history(&w, &thread)[1].reason, RegReason::Update);
    assert_eq!(row(&w, &thread).title, "Flaky login test");

    // Named by the member: the agent's registration leaves the name be.
    let named: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "My login hunt"))));
    w.ok(w.member(), send(&named, "Look into the flaky login test"));
    w.ok(World::agent(&named), register(&named, "Flaky login test", "Tracing a race in the session store.", &["src/session.rs"]));
    let now = reg(&w, &named).unwrap();
    assert_eq!((now.revision_count, now.current_title.as_str()), (2, "Flaky login test"));
    let kept = row(&w, &named);
    assert_eq!((kept.title.as_str(), kept.named_by), ("My login hunt", NamedBy::Member));
}

#[test]
fn a_contacts_conversation_is_never_registered_by_a_message_and_sees_no_home_thread() {
    let mut w = World::new();
    assistant_line(&mut w, Some(at("phone", "+15550100")));
    let place = w.place("Guests", 4);
    let home_thread = home(&mut w);
    w.ok(w.member(), send(&home_thread, "Research zebrafish aquarium heaters"));
    assert!(reg(&w, &home_thread).is_some());

    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", "+15550142"), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == "+15550142").unwrap().id;
    let contact: ContactId = made(&w.ok(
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
    ));
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", "+15550142"), "Can you book dinner?", 2)));
    let talk = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact))
        .expect("their conversation");
    assert_eq!(talk.project, None);
    assert!(talk.turn.is_none() && talk.last_turn.is_none());
    // A contact's conversation is registered when it is made, as theirs; no
    // message in it, the contact's or the member's, writes over that.
    let made_as = reg(&w, &talk.id).expect("registered when made");
    assert_eq!(made_as.revision_count, 1);
    assert!(made_as.current_desc.contains("Maya"), "{}", made_as.current_desc);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", "+15550142"), "Also a table for four?", 3)));
    w.ok(w.member(), send(&talk.id, "Book the Italian place for two"));
    let now = reg(&w, &talk.id).unwrap();
    assert_eq!(
        (now.revision_count, &now.current_title, &now.current_desc, &now.focus_paths),
        (made_as.revision_count, &made_as.current_title, &made_as.current_desc, &made_as.focus_paths),
        "a contact's conversation is never registered from a message"
    );
    assert_eq!(history(&w, &talk.id).len(), 1);

    // The contact's conversation sees none of the member's Home threads.
    let theirs = World::agent(&talk.id);
    for args in [serde_json::json!({ "all_projects": true }), serde_json::json!({}), serde_json::json!({ "query": "zebrafish" })] {
        assert!(!index(&w, &theirs, args.clone()).contains(&home_thread), "{args}");
    }
    assert!(found(&w, &theirs, "zebrafish").is_empty());
    assert!(found(&w, &theirs, "heaters").is_empty());
}

#[test]
fn the_members_own_assistant_thread_is_never_registered_by_a_message() {
    let mut w = World::new();
    // Before he is a contact of his own: the thread carries no tag yet.
    assistant_line(&mut w, None);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread");
    let untagged = row(&w, &mine);
    assert!(untagged.project.is_none() && untagged.assistant.is_none(), "{untagged:?}");
    assert!(untagged.turn.is_none() && untagged.last_turn.is_none());
    assert!(reg(&w, &mine).is_none());
    w.ok(w.member(), send(&mine, "Remind me to call the bank"));
    assert!(reg(&w, &mine).is_none(), "his assistant thread is never registered as a Home thread");

    // Once he is on a line, it is tagged as his: still nothing.
    w.ok(w.member(), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: "+15550100".into() }));
    let tagged = row(&w, &mine);
    assert!(tagged.assistant.is_some(), "{tagged:?}");
    assert!(tagged.turn.is_none() && tagged.last_turn.is_none());
    w.ok(w.member(), send(&mine, "And to pay the rent"));
    assert!(reg(&w, &mine).is_none());
}

#[test]
fn messages_to_a_home_thread_not_from_the_member_register_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.discussion(&launch, "Launch talk");

    // An agent writing to a Home thread, or the hub: nothing.
    let thread = home(&mut w);
    w.ok(World::agent(&worker), send(&thread, "Here is a handoff"));
    assert!(reg(&w, &thread).is_none());
    w.hub(send(&thread, "From the hub")).expect("the hub writes in a thread");
    assert!(reg(&w, &thread).is_none());
    assert_eq!(row(&w, &thread).queued.len(), 2);
}

#[test]
fn a_message_taken_back_takes_its_registration_with_it() {
    let mut w = World::new();
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Book the zeppelin hangar"));
    let rev1 = history(&w, &thread);
    assert_eq!(rev1.len(), 1);
    assert_eq!((rev1[0].by.clone(), rev1[0].reason), (Actor::Hub, RegReason::Initial), "written as the record's own");
    assert_eq!(found(&w, &w.member(), "zeppelin"), vec![thread.clone()]);

    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), cancel(&thread, &first));
    assert!(reg(&w, &thread).is_none());
    assert!(history(&w, &thread).is_empty());
    assert!(found(&w, &w.member(), "zeppelin").is_empty(), "no word of it is left to find");
    assert!(!index(&w, &w.member(), serde_json::json!({ "all_projects": true })).contains(&thread));

    // Of two waiting, the first taken back: the second is what it says.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Alpha walrus plan"));
    w.ok(w.member(), send(&thread, "Beta narwhal plan"));
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), cancel(&thread, &first));
    let now = reg(&w, &thread).expect("registered from what still waits");
    assert_eq!((now.revision_count, now.current_desc.as_str(), now.current_title.as_str()), (1, "Beta narwhal plan", "Beta narwhal plan"));
    assert_eq!(history(&w, &thread).len(), 1);
    assert!(found(&w, &w.member(), "walrus").is_empty());
    assert_eq!(found(&w, &w.member(), "narwhal"), vec![thread.clone()]);
}

#[test]
fn an_edited_or_moved_first_message_moves_its_registration() {
    let mut w = World::new();
    // Edited: what it says is the new words, and only them.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Book the zeppelin hangar"));
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), edit(&thread, &first, "Compare three quokka cafes"));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Compare three quokka cafes"));
    assert_eq!(now.current_title, "Compare three quokka cafes");
    assert_eq!(history(&w, &thread).len(), 1);
    assert!(found(&w, &w.member(), "zeppelin").is_empty());
    assert_eq!(found(&w, &w.member(), "quokka"), vec![thread.clone()]);
    // An edit to a message after the first changes nothing.
    w.ok(w.member(), send(&thread, "Also a gelato place"));
    let second = queued_ids(&w, &thread)[1].clone();
    let edited = w.ok(w.member(), edit(&thread, &second, "Also a sorbet place"));
    assert!(registered_events(&edited, &thread).is_empty());
    assert_eq!(reg(&w, &thread).unwrap().current_desc, "Compare three quokka cafes");

    // Moved: the message first in line now is what it says.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Alpha walrus plan"));
    w.ok(w.member(), send(&thread, "Beta narwhal plan"));
    let second = queued_ids(&w, &thread)[1].clone();
    w.ok(w.member(), move_to(&thread, &second, 0));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Beta narwhal plan"));
    assert_eq!(history(&w, &thread).len(), 1);
    assert!(found(&w, &w.member(), "walrus").is_empty());
    assert_eq!(found(&w, &w.member(), "narwhal"), vec![thread.clone()]);

    // A first message of no words edited into some: registered now.
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "\u{0}\u{7}"));
    assert!(reg(&w, &thread).is_none());
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), edit(&thread, &first, "Sort the photo library"));
    assert_eq!(reg(&w, &thread).expect("registered").current_desc, "Sort the photo library");
}

#[test]
fn a_registration_someone_gave_is_never_taken_back_with_a_message() {
    let mut w = World::new();
    // Given when the member made it.
    let mut create = new_thread(None, "Garden plan");
    create.short_desc = Some("Planning the spring garden beds.".into());
    let made_with: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(w.member(), send(&made_with, "Start with tomatoes"));
    let first = queued_ids(&w, &made_with)[0].clone();
    w.ok(w.member(), edit(&made_with, &first, "Start with peppers"));
    w.ok(w.member(), cancel(&made_with, &first));
    let now = reg(&w, &made_with).expect("still registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Planning the spring garden beds."));
    assert!(matches!(history(&w, &made_with)[0].by, Actor::Member { .. }));

    // Refined by its agent after the first message.
    let refined = home(&mut w);
    w.ok(w.member(), send(&refined, "Look into the flaky login test"));
    w.ok(World::agent(&refined), register(&refined, "Flaky login test", "Tracing a race in the session store.", &[]));
    let first = queued_ids(&w, &refined)[0].clone();
    w.ok(w.member(), cancel(&refined, &first));
    let now = reg(&w, &refined).expect("still registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (2, "Tracing a race in the session store."));
    assert_eq!(history(&w, &refined).len(), 2);
}

#[test]
fn a_registered_home_thread_is_seen_only_where_its_readers_may_see_it() {
    let mut w = World::new();
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Research zebrafish aquarium heaters"));
    assert!(reg(&w, &thread).is_some());

    let design = w.project("Design");
    let open_viewer = w.discussion(&design, "Open viewer");
    let home_viewer = home(&mut w);
    let client = sealed_project(&mut w, "Client A");
    let sealed_viewer = w.discussion(&client, "Sealed viewer");

    // The member, another Home thread and an open project's thread see it.
    assert!(index(&w, &w.member(), serde_json::json!({ "all_projects": true })).contains(&thread));
    for viewer in [&home_viewer, &open_viewer] {
        let by = World::agent(viewer);
        let listed = index(&w, &by, serde_json::json!({ "all_projects": true }));
        assert!(listed.contains(&thread), "{viewer}: {listed:?}");
        let queried = index(&w, &by, serde_json::json!({ "all_projects": true, "query": "zebrafish" }));
        assert_eq!(queried, vec![thread.clone()], "{viewer}");
        assert_eq!(found(&w, &by, "zebrafish"), vec![thread.clone()], "{viewer}");
        assert_eq!(found(&w, &by, "heaters"), vec![thread.clone()], "{viewer}");
    }

    // A thread in a sealed compartment sees none of it.
    let sealed = World::agent(&sealed_viewer);
    for args in [
        serde_json::json!({ "all_projects": true }),
        serde_json::json!({ "all_projects": true, "query": "zebrafish" }),
        serde_json::json!({}),
    ] {
        assert!(!index(&w, &sealed, args.clone()).contains(&thread), "{args}");
    }
    assert!(found(&w, &sealed, "zebrafish").is_empty());
    assert!(found(&w, &sealed, "heaters").is_empty());
}

/// A place with one slot, taken by a turn running there.
fn full_place(w: &mut World) -> PlaceId {
    let place = w.place("One slot", 1);
    let busy = home_on(w, &place);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: busy, person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    place
}

/// A Home thread that runs at `place`.
fn home_on(w: &mut World, place: &PlaceId) -> ThreadId {
    let mut create = new_thread(None, "");
    create.place = Some(place.clone());
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A Home thread whose first turn waits in the queue (its place is full):
/// the turn has its id, and has not started.
fn wanted_but_waiting(w: &mut World, thread: &ThreadId) {
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "{:?}", wanted.output);
    let waiting = row(w, thread);
    assert_eq!(waiting.state, ThreadState::Queued);
    assert!(waiting.turn.is_some() && waiting.last_turn.is_none(), "{waiting:?}");
}

#[test]
fn a_first_turn_waiting_in_the_queue_has_not_started() {
    let mut w = World::new();
    let slot = full_place(&mut w);
    // Taken back while its first turn waits: gone, every word of it.
    let thread = home_on(&mut w, &slot);
    w.ok(w.member(), send(&thread, "Book the zeppelin hangar"));
    wanted_but_waiting(&mut w, &thread);
    assert!(reg(&w, &thread).is_some());
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), cancel(&thread, &first));
    assert!(reg(&w, &thread).is_none());
    assert!(history(&w, &thread).is_empty());
    assert!(found(&w, &w.member(), "zeppelin").is_empty());

    // Edited while it waits: only the new words.
    let thread = home_on(&mut w, &slot);
    w.ok(w.member(), send(&thread, "Book the zeppelin hangar"));
    wanted_but_waiting(&mut w, &thread);
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), edit(&thread, &first, "Compare three quokka cafes"));
    let now = reg(&w, &thread).expect("registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Compare three quokka cafes"));
    assert_eq!(history(&w, &thread).len(), 1);
    assert!(found(&w, &w.member(), "zeppelin").is_empty());
    assert_eq!(found(&w, &w.member(), "quokka"), vec![thread.clone()]);

    // No words at first, edited into some while it waits: registered.
    let thread = home_on(&mut w, &slot);
    w.ok(w.member(), send(&thread, "\u{0}\u{7}"));
    wanted_but_waiting(&mut w, &thread);
    assert!(reg(&w, &thread).is_none());
    let first = queued_ids(&w, &thread)[0].clone();
    w.ok(w.member(), edit(&thread, &first, "Sort the photo library"));
    assert_eq!(reg(&w, &thread).expect("registered").current_desc, "Sort the photo library");
}

#[test]
fn a_first_turn_running_keeps_its_registration_whatever_waits() {
    let mut w = World::new();
    let thread = runnable_home(&mut w);
    w.ok(w.member(), send(&thread, "Write the quarterly report"));
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    assert_eq!(row(&w, &thread).state, ThreadState::Running);
    w.ok(w.member(), send(&thread, "Add charts to it"));
    let ids = queued_ids(&w, &thread);
    let follow_up = ids.last().unwrap().clone();
    let cancelled = w.ok(w.member(), cancel(&thread, &follow_up));
    assert!(registered_events(&cancelled, &thread).is_empty());
    for message in ids.iter().filter(|m| **m != follow_up) {
        w.ok(w.member(), edit(&thread, message, "Something else entirely"));
    }
    let now = reg(&w, &thread).expect("still registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Write the quarterly report"));
    assert_eq!(history(&w, &thread).len(), 1);
}

#[test]
fn what_waits_first_with_no_words_is_passed_over_as_when_it_was_sent() {
    let mut w = World::new();
    let slot = full_place(&mut w);
    let elsewhere = w.thread(None, "Notes");
    let thread = home_on(&mut w, &slot);
    // Nothing but a reference, then words, then more.
    let only_ref = SendAttached {
        thread: thread.clone(),
        text: String::new(),
        notes: Vec::new(),
        refs: vec![pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::Thread, id: elsewhere.to_string() }],
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    };
    w.ok(w.member(), Command::ThreadSendAttached(only_ref));
    assert!(reg(&w, &thread).is_none());
    w.ok(w.member(), send(&thread, "Plan B"));
    w.ok(w.member(), send(&thread, "extra"));
    assert_eq!(reg(&w, &thread).expect("registered").current_desc, "Plan B");
    let ids = queued_ids(&w, &thread);
    assert_eq!(ids.len(), 3);

    // Editing the last before any turn: still Plan B, untouched.
    let edited = w.ok(w.member(), edit(&thread, &ids[2], "extra, edited"));
    assert!(registered_events(&edited, &thread).is_empty());
    // Taken back while the first turn waits: still Plan B.
    wanted_but_waiting(&mut w, &thread);
    let cancelled = w.ok(w.member(), cancel(&thread, &ids[2]));
    assert!(registered_events(&cancelled, &thread).is_empty());
    let now = reg(&w, &thread).expect("still registered");
    assert_eq!((now.revision_count, now.current_desc.as_str()), (1, "Plan B"));
    assert_eq!(history(&w, &thread).len(), 1);
    assert_eq!(found(&w, &w.member(), "Plan"), vec![thread.clone()]);
}

fn moved_into(w: &mut World, thread: &ThreadId, project: &ProjectId) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) }));
    assert_eq!(row(w, thread).project.as_ref(), Some(project));
}

#[test]
fn a_home_thread_moved_into_a_project_keeps_its_registration_and_is_not_told_to_register() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let every = w.store.registry_nudge_ms();
    assert!(every > 0);

    // Registered at Home from its first message, its turn run, then moved:
    // its registration goes with it, and nothing tells it to register.
    let thread = runnable_home(&mut w);
    w.ok(w.member(), send(&thread, "Jot this down"));
    assert!(w.store.registry_preamble(&thread, w.now).unwrap().is_none(), "Home is never told to register");
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    let moved = w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(launch.clone()) }));
    assert!(registered_events(&moved, &thread).is_empty(), "a move writes no registration of its own");
    assert_eq!(row(&w, &thread).project.as_ref(), Some(&launch));
    let now = reg(&w, &thread).expect("still registered");
    assert_eq!((now.project.as_ref(), now.revision_count, now.current_desc.as_str()), (Some(&launch), 1, "Jot this down"));
    assert_eq!(history(&w, &thread)[0].by, Actor::Hub);
    assert!(w.store.registry_preamble(&thread, w.now).unwrap().is_none(), "no register-first in the project");
    assert!(index(&w, &w.member(), serde_json::json!({ "project": launch })).contains(&thread));

    // Moved in, it is one of the project's discussions: an hour on, and at
    // work again, it is never reminded (HM-1).
    w.pass(every);
    assert!(w.store.registry_preamble(&thread, w.now).unwrap().is_none(), "a discussion is not reminded");
    w.ok(w.member(), send(&thread, "And the launch photos"));
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    assert!(w.store.registry_preamble(&thread, w.now).unwrap().is_none(), "a discussion at work is not reminded either");

    // Once it registers itself in the project: nothing until the hour.
    w.ok(World::agent(&thread), register(&thread, "Launch notes", "Collecting launch notes.", &["docs/launch/notes.md"]));
    assert_eq!(reg(&w, &thread).unwrap().revision_count, 2);
    assert!(w.store.registry_preamble(&thread, w.now).unwrap().is_none());

    // Unregistered at Home (no words), moved, then written in before its
    // first turn: registered as a project thread is.
    let quiet = home(&mut w);
    moved_into(&mut w, &quiet, &launch);
    assert!(reg(&w, &quiet).is_none());
    assert!(w.store.registry_preamble(&quiet, w.now).unwrap().is_none(), "never told to register first");
    w.ok(w.member(), send(&quiet, "Gather the launch photos"));
    let now = reg(&w, &quiet).expect("registered in the project");
    assert_eq!((now.project.as_ref(), now.current_desc.as_str()), (Some(&launch), "Gather the launch photos"));

    // Registered by the member when made, then moved: nothing.
    let mut create = new_thread(None, "Garden plan");
    create.short_desc = Some("Planning the spring garden beds.".into());
    let given: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    moved_into(&mut w, &given, &launch);
    assert!(w.store.registry_preamble(&given, w.now).unwrap().is_none());
}

#[test]
fn a_contacts_conversation_registered_by_the_hub_is_never_told_to_register() {
    let mut w = World::new();
    assistant_line(&mut w, Some(at("phone", "+15550100")));
    w.place("Guests", 4);
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Ana".into(),
            addresses: vec![Address { channel: "imessage".into(), address: "+15550199".into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", "+15550199"), "Hi", 1))).unwrap();
    let talk: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let theirs = row(&w, &talk);
    assert!(theirs.assistant.is_some() && matches!(theirs.origin, ThreadOrigin::Channel { .. }), "{theirs:?}");
    let revs = history(&w, &talk);
    assert_eq!((revs.len(), revs[0].by.clone(), revs[0].reason), (1, Actor::Hub, RegReason::Initial));
    assert!(revs[0].focus_paths.is_empty());
    moved_into(&mut w, &talk, &launch);
    assert!(w.store.registry_preamble(&talk, w.now).unwrap().is_none(), "a contact's conversation registers as theirs");
    // It reads as untouched, yet a name the hub or the member gives it never
    // renames its registration: it is not one the record wrote from words.
    w.hub(Command::ThreadRename(ThreadRename { thread: talk.clone(), title: "Ana, renamed".into() })).unwrap();
    assert_eq!(reg(&w, &talk).unwrap().current_title, revs[0].title);
}

/// The small model's name for a Home thread, and the member's after it,
/// follow into the registration the record wrote from his first message,
/// in place; one his thread's agent gave is never renamed so.
#[test]
fn a_home_threads_new_name_follows_into_its_untouched_registration() {
    let mut w = World::new();
    let thread = home(&mut w);
    w.ok(w.member(), send(&thread, "Look into zebrafish aquarium heaters"));
    let before = reg(&w, &thread).unwrap();
    w.pass(60_000);
    w.hub(Command::ThreadRename(ThreadRename { thread: thread.clone(), title: "Aquarium heaters".into() })).unwrap();
    let now = reg(&w, &thread).unwrap();
    assert_eq!((now.current_title.as_str(), now.current_desc.as_str(), now.revision_count), ("Aquarium heaters", "Look into zebrafish aquarium heaters", 1));
    assert_eq!((now.registered_at, now.updated_at, now.verified_at), (before.registered_at, before.updated_at, before.verified_at));
    assert_eq!(history(&w, &thread)[0].title, "Aquarium heaters");
    w.ok(w.member(), Command::ThreadRename(ThreadRename { thread: thread.clone(), title: "Heater shopping".into() }));
    assert_eq!(reg(&w, &thread).unwrap().current_title, "Heater shopping");
    assert_eq!(found(&w, &w.member(), "shopping"), vec![thread.clone()]);

    // Registered by its agent: the member's name is the thread's alone.
    let refined = home(&mut w);
    w.ok(w.member(), send(&refined, "Look into the flaky login test"));
    w.ok(World::agent(&refined), register(&refined, "Flaky login test", "Tracing a race in the session store.", &[]));
    w.ok(w.member(), Command::ThreadRename(ThreadRename { thread: refined.clone(), title: "Login race".into() }));
    assert_eq!(reg(&w, &refined).unwrap().current_title, "Flaky login test");
}
