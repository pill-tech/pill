//! Whose a thread is (`assistant::Owners::whose`) is told through its
//! whole chain of parents (helpers, handoffs, a routine's run through the
//! thread its proposal was accepted in), however deep. It used to stop 16
//! parents up (`PARENTS_MOST`) and call the thread work, so a helper 17 or
//! more deep under the owner's assistant, or under a contact's
//! conversation, was given to every thread of work: in the record's rows
//! (`assistant_held_from`, `Owners::scan`), the threads index and Memory
//! (`held_filter`, `passes`, `Owners::of`), merged drafts (`ask::
//! merge_target`'s `draft_sides`), the owner's tags (`channel::
//! tag_owners_own`), a contact's refusals (`ask_raise`, `outward.record`)
//! and a removed thread's hold (`Owners::through_removed`). Now each is
//! held at any depth, a chain under work is work at any depth, and a loop
//! in a damaged record ends as work without changing whose anything else
//! is.
//!
//! `itm_01M9P8KWWT7HVVEXNV99TZPSAP` (`#9632` follow-up, `#11924`).
//!
//! Run with `cargo test -p pill-record --test assistant assistant_owners_depth::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::ThreadsIndexArgs;
use pill_proto::*;
use serde_json::json;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const DANA_PHONE: &str = "+1 555 0123";
const GHOST: &str = "thr_01JD0000000000000000000000";
const WORD: &str = "quillfeather";
const CONTEXT: &str = "A thread asks so its work can go on: this ask is a test fixture.";

/// The depths every hold is asserted at: the last one the old walk
/// reached, the first it missed, the deepest a root is looked for through
/// (`ROOT_DEPTH`), and deeper still, as an older record may hold (no
/// command starts a thread past `ROOT_DEPTH`).
const DEPTHS: [usize; 4] = [16, 17, 64, 70];

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's assistant on iMessage, a Telegram line for his contact
/// later, an open project's worker and a Home thread.
struct Desk {
    w: World,
    mine: ThreadId,
    worker: ThreadId,
    home: ThreadId,
}

fn desk() -> Desk {
    desk_in(World::new())
}

fn desk_in(mut w: World) -> Desk {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "telegram".into(), kind: "chat".into(), ..ChannelAdd::default() }));
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread");
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print run");
    let home = w.thread(None, "Setting up");
    for (thread, title) in [(&mine, "His assistant"), (&worker, "Print run"), (&home, "Setting up")] {
        register(&mut w, thread, title);
    }
    assert!(no_owners_contact(&w), "the premise: no owner's contact yet");
    Desk { w, mine, worker, home }
}

fn no_owners_contact(w: &World) -> bool {
    w.store.all::<Contact>().unwrap().iter().all(|c| c.tier() != Tier::Owner)
}

fn register(w: &mut World, thread: &ThreadId, title: &str) {
    w.ok(
        w.member(),
        Command::ThreadRegister(ThreadRegister {
            thread: Some(thread.clone()),
            title: title.into(),
            short_desc: format!("{title}, by {WORD} light."),
            focus_paths: Some(Vec::new()),
            lineage_note: None,
            reason: None,
            expect_revision: None,
        }),
    );
}

/// A thread the member starts under `parent`, outside any project.
fn under(w: &mut World, parent: &ThreadId, title: &str, parent_as: ParentAs) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    create.origin = Some(ThreadOrigin::Thread { thread: parent.clone() });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// `deep` helpers, each of the one before, the first of `root`, outside
/// any project: the thread at depth `d` is `chain[d - 1]`. Those at
/// `registered` depths are registered, so Memory's search finds them.
fn chain(w: &mut World, root: &ThreadId, deep: usize, label: &str, registered: &[usize]) -> Vec<ThreadId> {
    let mut out: Vec<ThreadId> = Vec::with_capacity(deep);
    for depth in 1..=deep {
        let parent = out.last().unwrap_or(root).clone();
        let title = format!("{label} {depth}");
        let thread = under(w, &parent, &title, ParentAs::Helper);
        if registered.contains(&depth) {
            register(w, &thread, &title);
        }
        out.push(thread);
    }
    out
}

/// Moves `thread` (started by [`under`], so its origin is a thread) under
/// `parent` in the rows themselves, as an older record may hold it, past
/// the depth no command starts a thread beyond. Its `parent_as` is kept.
fn relink(w: &World, path: &std::path::Path, thread: &ThreadId, parent: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let changed = raw
        .execute(
            "UPDATE r_thread SET body = json_set(body, '$.parent.thread', ?1, '$.origin.thread', ?1) WHERE id = ?2",
            [parent.as_str(), thread.as_str()],
        )
        .unwrap();
    assert_eq!(changed, 1, "{thread} moved under {parent}");
    drop(raw);
    assert_eq!(row_of(w, thread).parent.map(|p| p.thread), Some(parent.clone()), "the premise: {thread} is under {parent}");
}

/// [`chain`], `deep` helpers deep, where those past `ROOT_DEPTH` (which no
/// command starts) are held as an older record holds them: each started
/// under `root` and moved under the one before in the rows themselves.
fn chain_past_root_depth(w: &mut World, path: &std::path::Path, root: &ThreadId, deep: usize, label: &str, registered: &[usize]) -> Vec<ThreadId> {
    let mut out = chain(w, root, deep.min(ROOT_DEPTH), label, registered);
    for depth in ROOT_DEPTH + 1..=deep {
        let parent = out.last().unwrap_or(root).clone();
        let title = format!("{label} {depth}");
        let thread = under(w, root, &title, ParentAs::Helper);
        relink(w, path, &thread, &parent);
        if registered.contains(&depth) {
            register(w, &thread, &title);
        }
        out.push(thread);
    }
    out
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap_or_else(|| panic!("{thread} is there"))
}

fn index_of(w: &World, by: &ThreadId, set: impl FnOnce(&mut ThreadsIndexArgs)) -> Vec<ThreadId> {
    let mut args = ThreadsIndexArgs { all_projects: true, limit: 200, ..ThreadsIndexArgs::default() };
    set(&mut args);
    let found = w.store.threads_index(&World::agent(by), &args, w.now).unwrap_or_else(|why| panic!("{by}: {why}"));
    found.threads.into_iter().map(|e| e.thread).collect()
}

/// A thread of work is given `theirs` nowhere: not in the record's rows
/// (a scan of every thread), not by the threads index, not by Memory's
/// search, and not by Memory's gate on it by name (a point read).
fn kept_from(w: &World, reader: &ThreadId, theirs: &ThreadId, what: &str) {
    assert!(w.store.assistant_held_from(reader).unwrap().contains(theirs), "{what}: {reader} is given {theirs} in the record's rows");
    assert!(!index_of(w, reader, |_| {}).contains(theirs), "{what}: {reader} is given {theirs} by the index");
    let found = w.store.registry_search(&World::agent(reader), WORD, &RecallFilter::default(), 100).unwrap();
    assert!(found.iter().all(|h| &h.thread != theirs), "{what}: {reader} finds {theirs} in Memory");
    assert!(!w.store.recall_passes(&World::agent(reader), theirs, &RecallFilter::default()).unwrap(), "{what}: {reader} may read {theirs} by name");
}

/// The member finds `thread` by the word every registration here holds,
/// so what a reader is not given is there to be given.
fn member_finds(w: &World, thread: &ThreadId, what: &str) {
    let found = w.store.registry_search(&w.member(), WORD, &RecallFilter::default(), 100).unwrap();
    assert!(found.iter().any(|h| &h.thread == thread), "{what}: the member finds {thread}");
}

fn draft(recipient: &str, text: &str) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: recipient.into(), text: text.into(), quoted: String::new(), then: None, messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn question(text: &str) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Text { question: text.into(), multiline: false, initial: String::new(), placeholder: String::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn raise(thread: Option<&ThreadId>, title: &str, part: NewPart) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: thread.cloned(),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: pill_proto::ask::Brief { context: CONTEXT.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("{other:?}"),
    }
}

/// A `To send` draft the member raises for `thread`.
fn draft_for(w: &mut World, thread: &ThreadId, recipient: &str, text: &str) -> Ask {
    raised(&w.ok(w.member(), raise(Some(thread), "To send", draft(recipient, text))))
}

/// Two drafts to `to` a minute apart, `first`'s then `second`'s: whether
/// the second was merged into the first.
fn merged(w: &mut World, first: &ThreadId, second: &ThreadId, to: &str) -> bool {
    let a = draft_for(w, first, to, "See you at six.");
    w.pass(MINUTE);
    let b = draft_for(w, second, to, "Bring the keys.");
    if a.id == b.id {
        assert_eq!(w.ask(&a.id).parts.len(), 2, "{to}: one ask holds both");
        return true;
    }
    assert!(w.ask(&a.id).merged.is_empty() && w.ask(&b.id).merged.is_empty(), "{to}: neither took the other");
    false
}

/// A contact on the iMessage line and their own conversation, opened by
/// their first message.
fn contact(w: &mut World, name: &str, phone: &str, seq: Millis) -> ThreadId {
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses: vec![Address { channel: "iMessage".into(), address: phone.into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", phone), format!("Hi, it's {name}"), seq))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(row_of(w, &conversation).contact_conversation(), "{name}'s own conversation");
    conversation
}

/// A workspace routine proposed in `thread`, its proposal accepted there.
fn proposed_from(w: &mut World, thread: &ThreadId, name: &str) -> RoutineId {
    let proposal = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Check the gate".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let applied = w.ok(World::agent(thread), Command::RoutinePropose(proposal));
    let Output::Raised { ask } = &applied.output else { panic!("a proposal is asked: {:?}", applied.output) };
    // Asked of the thread at the top of a helper's starters, where there
    // is one to decide; else of the member.
    let answerer = match &w.ask(&ask.id).for_hive {
        Some(top) => World::agent(top),
        None => w.member(),
    };
    w.ok(answerer, Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
    let routine = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == name).expect("accepted");
    assert_eq!((routine.assistant.as_ref(), routine.proposed_in.as_ref()), (None, Some(thread)), "the premise: no assistant owner, proposed there");
    routine.id
}

/// A run of a routine: the thread it opens for itself.
fn routine_run(w: &mut World, routine: &RoutineId, title: &str) -> ThreadId {
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    made(&w.ok(Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, title))))
}

fn outward_record() -> Command {
    command("outward.record", json!({ "kind": "booking", "counterparty": "Harbour Hotel", "summary": "Booked the room" }))
}

/// Every helper deep under the owner's assistant, untagged before he has a
/// contact, is his at 16, 17, 64 and 70 parents up: held from an open
/// project's worker and a Home thread in the record's rows (a scan), the
/// index, Memory's search and its gate by name (point reads); his own as
/// the hub's sight tells it; attributed to his assistant; and it reads all
/// his own, his assistant thread too. Once he has a contact every one of
/// them is tagged his.
#[test]
fn the_owners_deep_helpers_are_his_at_every_depth() {
    let dir = std::env::temp_dir().join(format!("pill-owners-depth-every-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let Desk { mut w, mine, worker, home } = desk_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let deepest = *DEPTHS.iter().max().unwrap();
    let helpers = chain_past_root_depth(&mut w, &path, &mine, deepest, "His errand", &DEPTHS);
    let held_from_work = w.store.assistant_held_from_work().unwrap();
    for depth in DEPTHS {
        let his = &helpers[depth - 1];
        let what = format!("{depth} deep under his assistant");
        let row = row_of(&w, his);
        assert_eq!((row.assistant.as_ref(), row.project.as_ref()), (None, None), "{what}: the premise: untagged, outside any project");
        member_finds(&w, his, &what);
        assert!(w.store.assistant_is_owners(&row).unwrap(), "{what}: his own");
        for reader in [&worker, &home] {
            kept_from(&w, reader, his, &what);
        }
        assert!(held_from_work.contains(his), "{what}: given to work that is no thread");
        assert_eq!(w.store.attribution(&Actor::Hub, his).unwrap().unwrap().context, SessionContext::MessageAssistant, "{what}");
        assert!(w.store.assistant_held_from(his).unwrap().is_empty(), "{what}: held from something of his");
        assert!(w.store.recall_passes(&World::agent(his), &mine, &RecallFilter::default()).unwrap(), "{what}: reads his assistant thread");
        assert!(!w.store.assistant_held_from(&mine).unwrap().contains(his), "{what}: his assistant reads it");
    }

    // His contact: every helper of his tagged his, however deep.
    w.ok(w.member(), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "telegram".into(), handle: "@alex_r".into() }));
    let you = w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).expect("his contact");
    for (n, his) in helpers.iter().enumerate() {
        let tag = row_of(&w, his).assistant.unwrap_or_else(|| panic!("{} deep: tagged his", n + 1));
        assert_eq!((tag.contact_id, tag.contact_tier), (you.id.clone(), Tier::Owner), "{} deep", n + 1);
    }
    for depth in DEPTHS {
        for reader in [&worker, &home] {
            kept_from(&w, reader, &helpers[depth - 1], &format!("{depth} deep, tagged"));
        }
    }
    assert!(row_of(&w, &home).assistant.is_none() && row_of(&w, &worker).assistant.is_none(), "work is never tagged his");
}

/// A draft from a helper deep under the owner's assistant is never merged
/// with a Home thread's to the same person, whichever came first, and is
/// merged with his assistant's own: one conversation.
#[test]
fn drafts_from_a_deep_helper_of_the_owners_assistant_stay_in_his_conversation() {
    let Desk { mut w, mine, home, .. } = desk();
    let helpers = chain(&mut w, &mine, 64, "His errand", &[]);
    for (depth, names) in [(17, ["Robin", "Kai", "Sam"]), (64, ["Lee", "Ana", "Bo"])] {
        let his = helpers[depth - 1].clone();
        assert!(!merged(&mut w, &his, &home, names[0]), "{depth} deep, then home: merged");
        assert!(!merged(&mut w, &home, &his, names[1]), "home, then {depth} deep: merged");
        assert!(merged(&mut w, &mine, &his, names[2]), "his assistant, then {depth} deep: one conversation, not merged");
    }
}

/// A workspace routine (no assistant owner) proposed in a helper 16 deep
/// under the owner's assistant is his: its run (17 parents up, through the
/// thread it was proposed in) and a helper of the run (18) are his, held
/// from threads of work, and their drafts never merge with Home's.
#[test]
fn a_routine_proposed_deep_in_the_owners_assistant_runs_as_his() {
    let Desk { mut w, mine, worker, home } = desk();
    let helpers = chain(&mut w, &mine, 16, "His errand", &[]);
    let routine = proposed_from(&mut w, &helpers[15], "Gate check");
    let run = routine_run(&mut w, &routine, "Gate check run");
    let after = under(&mut w, &run, "After the gate check", ParentAs::Helper);
    for (thread, title) in [(&run, "Gate check run"), (&after, "After the gate check")] {
        register(&mut w, thread, title);
        let row = row_of(&w, thread);
        assert!(row.assistant.is_none() && row.project.is_none(), "the premise: untagged, outside any project: {row:?}");
        member_finds(&w, thread, title);
        assert!(w.store.assistant_is_owners(&row).unwrap(), "{title}: his own");
        for reader in [&worker, &home] {
            kept_from(&w, reader, thread, title);
        }
        assert!(w.store.assistant_held_from(thread).unwrap().is_empty(), "{title}: held from something of his");
    }
    assert!(matches!(row_of(&w, &run).origin, ThreadOrigin::Routine { .. }), "the premise: a routine's run");
    assert!(!merged(&mut w, &run, &home, "Cy"), "the run, then home: merged");
    assert!(!merged(&mut w, &home, &after, "Di"), "home, then the run's helper: merged");
    assert!(merged(&mut w, &mine, &after, "Ed"), "his assistant and the run's helper: one conversation");
}

/// An untagged helper 17 or 64 deep under a contact's conversation is
/// theirs: held from threads of work, never his own; its `ask_raise` and
/// `outward.record` are refused as a contact's conversation's; its drafts
/// are never merged with Home's or the owner's assistant's.
#[test]
fn untagged_deep_helpers_of_a_contacts_conversation_stay_theirs() {
    let Desk { mut w, mine, worker, home } = desk();
    let dana = contact(&mut w, "Dana", DANA_PHONE, 2);
    let helpers = chain(&mut w, &dana, 64, "Dana's errand", &[17, 64]);
    let names = [["Fay", "Gus", "Hal", "Ivy"], ["Jo", "Kit", "Lou", "Max"]];
    for (n, depth) in [17, 64].into_iter().enumerate() {
        let theirs = helpers[depth - 1].clone();
        let what = format!("{depth} deep under Dana's conversation");
        let row = row_of(&w, &theirs);
        assert_eq!((row.assistant.as_ref(), row.project.as_ref()), (None, None), "{what}: the premise: untagged, outside any project");
        assert!(!row.contact_conversation(), "{what}: the premise: told by its parents alone");
        member_finds(&w, &theirs, &what);
        assert!(!w.store.assistant_is_owners(&row).unwrap(), "{what}: not his");
        for reader in [&worker, &home] {
            kept_from(&w, reader, &theirs, &what);
        }
        let refused = w.refused(World::agent(&theirs), raise(None, "Which one?", question("Which one?")));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: `ask_raise` from a contact's conversation: {refused:?}");
        let refused = w.refused(World::agent(&theirs), outward_record());
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: `outward.record` from a contact's conversation: {refused:?}");
        let [a, b, c, d] = names[n];
        assert!(!merged(&mut w, &theirs, &home, a), "{what}, then home: merged");
        assert!(!merged(&mut w, &home, &theirs, b), "home, then {what}: merged");
        assert!(!merged(&mut w, &theirs, &mine, c), "{what}, then his assistant: merged");
        assert!(!merged(&mut w, &mine, &theirs, d), "his assistant, then {what}: merged");
    }
}

/// A helper 17 or 64 deep under the owner's assistant, removed (and every
/// helper between them, removed with the shallower one), is still told his
/// through its removed parents (`Owners::through_removed`) and by its own
/// removed row: the hand-off it left behind stays his (`#12567`), held from
/// threads of work, and a thread of work started from it outside any project
/// names none of them to a thread of work in its lineage; the index
/// filtered by a removed one finds what a filter naming no thread finds.
#[test]
fn a_removed_deep_helper_of_the_owners_assistant_stays_held() {
    let dir = std::env::temp_dir().join(format!("pill-owners-depth-removed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let Desk { mut w, mine, worker, home } = desk_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let helpers = chain(&mut w, &mine, 64, "His errand", &[17, 64]);
    let after_17 = under(&mut w, &helpers[16], "After 17", ParentAs::Handoff);
    // A hand-off under the helper 64 deep is 65 deep, which no command
    // starts: held as an older record holds it.
    let after_64 = under(&mut w, &mine, "After 64", ParentAs::Handoff);
    relink(&w, &path, &after_64, &helpers[63]);
    // Work started from each helper outside any project, with no parent:
    // work by its own row, its lineage alone naming the helpers above it.
    let work_17 = started_by(&mut w, &helpers[16], "Work 17");
    let work_64 = started_by(&mut w, &helpers[63], "Work 64");
    for (thread, title) in [(&after_17, "After 17"), (&after_64, "After 64"), (&work_17, "Work 17"), (&work_64, "Work 64")] {
        register(&mut w, thread, title);
    }
    // The deeper first; then the shallower, and every helper under it.
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: helpers[63].clone() }.into()));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: helpers[16].clone() }.into()));
    for gone in &helpers[16..] {
        assert!(w.store.find::<Thread>(gone.as_str()).unwrap().is_none(), "the premise: {gone} is removed");
    }
    for after in [&after_17, &after_64] {
        let row = row_of(&w, after);
        assert_eq!(row.parent, None, "the premise: the hand-off stands alone");
        assert!(w.store.assistant_is_owners(&row).unwrap(), "the hand-off stays his");
        for reader in [&worker, &home] {
            kept_from(&w, reader, after, "his hand-off, alone");
            assert!(!matches!(w.store.work_history(&World::agent(reader), after), Ok(Some(_))), "{reader} is given the history of {after}");
        }
    }
    for (work, by) in [(&work_17, &helpers[16]), (&work_64, &helpers[63])] {
        let row = row_of(&w, work);
        assert_eq!((row.parent.as_ref(), row.project.as_ref(), row.assistant.as_ref()), (None, None, None), "the premise: work outside any project");
        assert!(!w.store.assistant_is_owners(&row).unwrap(), "the premise: work");
        let whole = w.store.work_history(&w.member(), work).unwrap().expect("remembered").lineage;
        assert!(whole.ancestors.contains(by), "the premise: the member reads the removed helper in its lineage: {whole:?}");
    }

    let ghost = ThreadId::parse(GHOST).unwrap();
    let all: Vec<&ThreadId> = std::iter::once(&mine).chain(helpers.iter()).collect();
    for reader in [&worker, &home] {
        for (depth, removed) in [(17, &helpers[16]), (64, &helpers[63])] {
            let named = index_of(&w, reader, |a| a.descendant_of = Some(removed.clone()));
            let missing = index_of(&w, reader, |a| a.descendant_of = Some(ghost.clone()));
            assert!(missing.is_empty(), "{reader}: no thread's descendants found {missing:?}");
            assert_eq!(named, missing, "{reader}: the helper removed {depth} deep tells itself from no thread");
            let named = index_of(&w, reader, |a| a.ancestor_of = Some(removed.clone()));
            assert!(named.is_empty(), "{reader}: the ancestors of the helper removed {depth} deep: {named:?}");
        }
        for work in [&work_17, &work_64] {
            let lineage = w.store.work_history(&World::agent(reader), work).unwrap().expect("remembered").lineage;
            let said = serde_json::to_string(&lineage).unwrap();
            for his in &all {
                assert!(!said.contains(his.as_str()), "{reader}: the lineage of {work} names {his}: {said}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread the member starts from `by` (its origin), outside any project,
/// with no parent.
fn started_by(w: &mut World, by: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.origin = Some(ThreadOrigin::Thread { thread: by.clone() });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// The positive control: helpers 17 and 64 deep under a Home thread are
/// work, as they always were: not his, given to threads of work, found in
/// the index, free to record an outward action, and their drafts merged
/// with Home's.
#[test]
fn deep_helpers_of_a_home_thread_are_still_work() {
    let Desk { mut w, worker, home, .. } = desk();
    let other_home = w.thread(None, "Tidying");
    let helpers = chain(&mut w, &home, 64, "Home errand", &[17, 64]);
    let held_from_work = w.store.assistant_held_from_work().unwrap();
    for (depth, to) in [(17, "Ned"), (64, "Oli")] {
        let work = helpers[depth - 1].clone();
        let what = format!("{depth} deep under a Home thread");
        assert!(!w.store.assistant_is_owners(&row_of(&w, &work)).unwrap(), "{what}: not his");
        assert!(!held_from_work.contains(&work), "{what}: held from work");
        for reader in [&worker, &other_home] {
            assert!(!w.store.assistant_held_from(reader).unwrap().contains(&work), "{what}: held from {reader}");
            assert!(w.store.recall_passes(&World::agent(reader), &work, &RecallFilter::default()).unwrap(), "{what}: {reader} may not read it by name");
        }
        assert!(index_of(&w, &other_home, |_| {}).contains(&work), "{what}: another Home thread finds it in the index");
        w.ok(World::agent(&work), outward_record());
        assert!(merged(&mut w, &home, &work, to), "home, then {what}: one conversation");
    }
}

/// A loop in a damaged record (a thread its own parent, two each other's,
/// twenty in a ring and one under it, a routine proposed in its own run)
/// ends: each thread on or under one is work, and the owner's own read in
/// the same scan are still his.
#[test]
fn loops_in_a_damaged_record_end_and_change_nothing_else() {
    let dir = std::env::temp_dir().join(format!("pill-owners-depth-loops-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let Desk { mut w, mine, worker, home } = desk_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let his = chain(&mut w, &mine, 20, "His errand", &[17, 20]);
    let own = under(&mut w, &home, "Own parent", ParentAs::Helper);
    let pair_a = under(&mut w, &home, "Pair a", ParentAs::Helper);
    let pair_b = under(&mut w, &pair_a, "Pair b", ParentAs::Helper);
    let ring = chain(&mut w, &home, 20, "Ring", &[]);
    let tail = under(&mut w, &ring[5], "Under the ring", ParentAs::Helper);
    let routine = proposed_from(&mut w, &home, "Looping check");
    let run = routine_run(&mut w, &routine, "Looping run");
    let run_helper = under(&mut w, &run, "Under the looping run", ParentAs::Helper);

    let raw = rusqlite::Connection::open(&path).unwrap();
    let reparent = |thread: &ThreadId, parent: &ThreadId| {
        let changed = raw
            .execute("UPDATE r_thread SET body = json_set(body, '$.parent.thread', ?1) WHERE id = ?2", [parent.as_str(), thread.as_str()])
            .unwrap();
        assert_eq!(changed, 1, "{thread} reparented");
    };
    reparent(&own, &own);
    reparent(&pair_a, &pair_b);
    reparent(&ring[0], &ring[19]);
    let changed = raw.execute("UPDATE r_routine SET body = json_set(body, '$.proposed_in', ?1) WHERE id = ?2", [run.as_str(), routine.as_str()]).unwrap();
    assert_eq!(changed, 1, "the routine's proposal moved into its own run");
    drop(raw);
    assert_eq!(row_of(&w, &own).parent.map(|p| p.thread), Some(own.clone()), "the premise: its own parent");
    assert_eq!(w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().proposed_in, Some(run.clone()), "the premise: proposed in its own run");

    let looped: Vec<&ThreadId> = [&own, &pair_a, &pair_b, &tail, &run, &run_helper].into_iter().chain(ring.iter()).collect();
    for thread in &looped {
        assert!(!w.store.assistant_is_owners(&row_of(&w, thread)).unwrap(), "{thread}: a loop is no one's");
        assert!(w.store.recall_passes(&World::agent(&worker), thread, &RecallFilter::default()).unwrap(), "{thread}: held from work");
    }
    let from_worker = w.store.assistant_held_from(&worker).unwrap();
    let from_work = w.store.assistant_held_from_work().unwrap();
    let from_a_loop = w.store.assistant_held_from(&ring[3]).unwrap();
    for held in [&from_worker, &from_work, &from_a_loop] {
        for thread in &looped {
            assert!(!held.contains(*thread), "{thread}: a loop held from work");
        }
        for thread in std::iter::once(&mine).chain(his.iter()) {
            assert!(held.contains(thread), "{thread}: his own given to work beside a loop");
        }
    }
    for depth in [17, 20] {
        kept_from(&w, &worker, &his[depth - 1], &format!("{depth} deep, beside the loops"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
