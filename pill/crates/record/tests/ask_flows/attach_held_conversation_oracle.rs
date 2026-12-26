//! A reference a message carries (`thread.send_attached`) never resolves
//! through a conversation the assistant holds from the receiving thread or
//! from a sending one (`assistant::holds_from`: a contact's conversation,
//! the owner's assistant thread and the rest of his own, from a thread of
//! work). A reference to such a thread, or to a page, an ask, a task or a
//! routine it owns, is refused as one that is not there, word for word what
//! a ghost id of the same kind is, and nothing is queued: its title and its
//! project's name never reach the receiver. As `page.read`
//! (`registry::Viewer::sees_id`) and `setting::Viewer::sees_other` keep it.
//! The member, the owner's assistant and its own helpers still resolve them.
//! A routine is judged as `setting::Viewer::sees_routine` judges it, by the
//! receiver and by a sending thread each; a task by its project and by the
//! thread that owes it.
//!
//! `#9009 L2`, `itm_01M9NF2JHVGGQNV7NX232RXS4F`.
//!
//! One exception, the owner's (`ask_01M9RAFCNYK2XMJW6RDE45NQXX`,
//! `allow_home_owner`): the member attaching one of the assistant's
//! conversations to an open Home thread lets that thread read it
//! (`Thread::granted_threads`), and it alone: never what it owns, never a
//! write to it, never across a sealed compartment, never by a thread's
//! message, and never for a thread in a project. A message refused leaves
//! no grant; moving the thread into a project takes them all.
//! `itm_01M9RAES2R3W2SF7KX5CB74S1W`.
//!
//! Run with `cargo test -p pill-record --test ask_flows attach_held_conversation_oracle::`.

use crate::common;

use common::*;
use pill_proto::attach::{RefKind, Reference, SendAttached};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn ghost(kind: RefKind) -> &'static str {
    match kind {
        RefKind::Thread => "thr_01JD0000000000000000000000",
        RefKind::Page => "pag_01JD0000000000000000000000",
        RefKind::Ask => "ask_01JD0000000000000000000000",
        RefKind::Item => "itm_01JD0000000000000000000000",
        RefKind::Routine => "rtn_01JD0000000000000000000000",
        other => panic!("no ghost for {other:?}"),
    }
}

fn row_kind(kind: RefKind) -> RowKind {
    match kind {
        RefKind::Thread => RowKind::Thread,
        RefKind::Page => RowKind::Page,
        RefKind::Ask => RowKind::Ask,
        RefKind::Item => RowKind::Item,
        RefKind::Routine => RowKind::Routine,
        other => panic!("no row kind for {other:?}"),
    }
}

fn carrying(to: &ThreadId, kind: RefKind, id: &str) -> Command {
    Command::ThreadSendAttached(SendAttached {
        thread: to.clone(),
        text: "Have a look at this".into(),
        notes: Vec::new(),
        refs: vec![Reference { kind, id: id.into() }],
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

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn queued(w: &World, thread: &ThreadId) -> usize {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there").queued.len()
}

/// A held reference and a ghost of the same kind read the same, word for
/// word once each names the id it was given, and neither queues anything.
fn read_alike(w: &mut World, by: &Actor, to: &ThreadId, kind: RefKind, held: &str, what: &str) {
    let before = queued(w, to);
    let kept = w.refused(by.clone(), carrying(to, kind, held));
    let missing = w.refused(by.clone(), carrying(to, kind, ghost(kind)));
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (&kept, &missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as nothing");
    };
    assert_eq!(kept_row.kind, row_kind(kind), "{what}: {kept:?}");
    assert_eq!(missing_row.kind, row_kind(kind), "{what}: {missing:?}");
    assert_eq!(kept_row.id, held, "{what}: the refusal names another row than the one given");
    assert_eq!(missing_row.id, ghost(kind), "{what}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(held, "<id>"),
        format!("{missing} | {missing:?}").replace(ghost(kind), "<id>"),
        "{what}: a held reference and a missing one read apart"
    );
    assert_eq!(queued(w, to), before, "{what}: a message was queued");
}

/// The reference resolves: the message is sent, carrying its title.
fn resolves(w: &mut World, by: &Actor, to: &ThreadId, kind: RefKind, id: &str, title: &str, what: &str) {
    let before = queued(w, to);
    let sent = w.send(by.clone(), carrying(to, kind, id)).unwrap_or_else(|why| panic!("{what}: {why}"));
    assert!(matches!(sent.output, Output::Done), "{what}: {:?}", sent.output);
    let row = w.store.find::<Thread>(to.as_str()).unwrap().expect("the thread is there");
    assert_eq!(row.queued.len(), before + 1, "{what}: nothing was queued");
    let said = serde_json::to_string(&row.queued.last()).unwrap();
    assert!(said.contains(title), "{what}: the message does not carry {title:?}: {said}");
}

struct Held {
    kind: RefKind,
    id: String,
    title: &'static str,
    what: &'static str,
}

struct Setup {
    w: World,
    /// Where the record is kept, for what only a write behind its back sets
    /// (a routine's `last_thread`, a project's task owed by a conversation).
    _dir: TempDir,
    /// An open project's worker, a peer of it, the project's Hive; two
    /// threads outside any project.
    worker: ThreadId,
    peer: ThreadId,
    hive: ThreadId,
    home: ThreadId,
    home_two: ThreadId,
    /// The owner's assistant thread and a helper of it outside any project.
    owners: ThreadId,
    owners_helper: ThreadId,
    /// What the assistant holds from work, by every kind of reference.
    held: Vec<Held>,
    /// An open thread, page, task and routine of the project: seen by every
    /// thread here.
    open_thread: ThreadId,
    open_page: PageId,
    open_item: ItemId,
    open_routine: RoutineId,
}

/// A folder of its own for a test's record, removed when it ends.
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup(name: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("pill-attach-held-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let sql = |q: &str, params: &[&str]| {
        rusqlite::Connection::open(&path).unwrap().execute(q, rusqlite::params_from_iter(params.iter())).unwrap();
    };
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:9009".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            ..ChannelAdd::default()
        }),
    );
    let owners = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    let guests = w.place("Guests", 4);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == MAYA_PHONE).expect("her request").id;
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(guests)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let maya = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact))
        .expect("her conversation")
        .id;
    w.ok(w.member(), Command::ThreadRename(ThreadRename { thread: owners.clone(), title: "Owner's private diary".into() }));
    w.ok(w.member(), Command::ThreadRename(ThreadRename { thread: maya.clone(), title: "Maya's private chat".into() }));

    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print quotes");
    let peer = w.thread(Some(&launch), "Book the venue");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Setting up");
    let home_two = w.thread(None, "Tidying up");
    let mut create = new_thread(None, "Owner's errand");
    create.parent = Some(ThreadParent { thread: owners.clone(), parent_as: ParentAs::Helper });
    let owners_helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));

    let page = |w: &mut World, project: Option<&ProjectId>, thread: Option<&ThreadId>, title: &str, n: u8| -> PageId {
        made(&w.ok(
            w.member(),
            Command::PageCreate(PageCreate {
                retention_sources: Default::default(),
                id: None,
                project: project.cloned(),
                thread: thread.cloned(),
                title: title.into(),
                kind: "markdown".into(),
                content: None,
                blob: format!("sha256:{}", (n % 10).to_string().repeat(64)),
                inline: false,
            }),
        ))
    };
    let ask = |w: &mut World, thread: &ThreadId, title: &str| -> AskId {
        let raise = json!({
            "thread": thread,
            "title": title,
            "context": "Whether to book the table before the weekend fills up.",
            "parts": [{ "kind": "choice", "question": "Which?", "options": [
                { "id": "a", "label": "A", "consequence": "Goes with A." },
                { "id": "b", "label": "B", "consequence": "Goes with B." }
            ] }]
        });
        made(&w.ok(w.member(), Command::AskRaise(serde_json::from_value(raise).expect("an ask"))))
    };
    let item = |w: &mut World, project: Option<&ProjectId>, thread: Option<&ThreadId>, title: &str| -> ItemId {
        let file = json!({ "project": project, "thread": thread, "title": title });
        match w.ok(w.member(), Command::ItemFile(serde_json::from_value(file).expect("an item"))).output {
            Output::Filed { item, .. } => item,
            other => panic!("{title}: not filed: {other:?}"),
        }
    };

    let owners_page = page(&mut w, None, Some(&owners), "Owner's medical notes", 1);
    let maya_page = page(&mut w, None, Some(&maya), "Maya's guest list", 2);
    let owners_ask = ask(&mut w, &owners, "Owner's private dinner");
    let maya_ask = ask(&mut w, &maya, "Maya's surprise party");
    let owners_item = item(&mut w, None, Some(&owners), "Owner's gift shopping");
    let maya_item = item(&mut w, None, Some(&maya), "Maya's flight change");
    let owners_routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: "Owner's evening review".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn {
                text: "Sum up the day.".into(),
                thread: None,
                role: None,
                to: RoutineTarget::Thread { thread: owners.clone() },
                model: None,
                harness: None,
                effort: None,
                speed: None,
            },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    // An assistant routine of the owner's, and one of Maya's, each turning
    // in a new thread (`to` left out).
    let assistant_routine = |w: &mut World, owner: Option<ContactId>, name: &str| -> RoutineId {
        made(&w.ok(
            w.member(),
            Command::AssistantRoutineUpsert(RoutineUpsert {
                routine: None,
                name: name.into(),
                owner,
                line: "imessage".into(),
                when: RoutineWhen::Manual,
                text: "Check in".into(),
                on: true,
                model: None,
                harness: None,
                effort: None,
                target: None,
                to: None,
                speed: None,
            }),
        ))
    };
    let owners_assistant_routine = assistant_routine(&mut w, None, "Owner's pill reminder");
    let maya_assistant_routine = assistant_routine(&mut w, Some(contact.clone()), "Maya's weekly check-in");
    for (routine, name) in [(&owners_assistant_routine, "the owner's"), (&maya_assistant_routine, "Maya's")] {
        let row = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
        assert!(row.assistant.is_some() && row.does.named_thread().is_none(), "{name} assistant routine turns in a new thread");
    }
    // A workspace routine of no assistant, proposed in the owner's thread and
    // accepted: held only by `proposed_in`.
    let proposal = w.ok(
        World::agent(&owners),
        command("routine.propose", json!({ "scope": { "kind": "workspace" }, "name": "Owner's garden watering", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Remind him" } })),
    );
    let Output::Raised { ask: proposed } = &proposal.output else { panic!("proposing gave {:?}", proposal.output) };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: proposed.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let proposed_routine = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Owner's garden watering").expect("accepted");
    assert_eq!(proposed_routine.proposed_in.as_ref(), Some(&owners), "proposed in the owner's thread");
    assert!(proposed_routine.assistant.is_none() && proposed_routine.last_thread.is_none() && proposed_routine.does.named_thread().is_none());
    let proposed_routine = proposed_routine.id;
    // A workspace routine of no assistant that runs on in the same thread,
    // last run in Maya's conversation: held only by `last_thread`.
    let same_thread: RoutineId = made(&w.ok(
        w.member(),
        command("routine.create", json!({
            "scope": { "kind": "workspace" }, "name": "Maya's follow-up digest", "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Sum up", "to": { "kind": "same_thread" } },
        })),
    ));
    sql("UPDATE r_routine SET body = json_set(body, '$.last_thread', ?1) WHERE id = ?2", &[maya.as_str(), same_thread.as_str()]);
    let row = w.store.find::<Routine>(same_thread.as_str()).unwrap().unwrap();
    assert_eq!(row.last_thread.as_ref(), Some(&maya), "last run in Maya's conversation");
    assert!(row.assistant.is_none() && row.proposed_in.is_none() && row.does.named_thread().is_none());

    // A task of the open project owed by Maya's conversation, and an ask a
    // worker raised on it before it was hers.
    let launch_task = item(&mut w, Some(&launch), None, "Maya's venue deposit");
    let launch_ask: AskId = made(&w.ok(
        World::agent(&worker),
        command("ask.raise", json!({
            "item": launch_task,
            "title": "Maya's deposit amount",
            "context": "The venue wants a deposit before Friday and the amount decides which room we get.",
            "parts": [{ "kind": "choice", "question": "Which?", "options": [
                { "id": "a", "label": "A", "consequence": "Goes with A." },
                { "id": "b", "label": "B", "consequence": "Goes with B." }
            ] }]
        })),
    ));
    sql("UPDATE r_item SET body = json_set(body, '$.thread', ?1) WHERE id = ?2", &[maya.as_str(), launch_task.as_str()]);
    let row = w.store.find::<Item>(launch_task.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&launch), Some(&maya)), "a task of the project Maya's conversation owes");

    let open_thread = w.thread(Some(&launch), "Order the banners");
    let open_page = page(&mut w, Some(&launch), None, "Venue shortlist", 3);
    let open_item = item(&mut w, Some(&launch), None, "Confirm the caterer");
    let open_routine: RoutineId = made(&w.ok(
        w.member(),
        command("routine.create", json!({
            "scope": { "kind": "project", "project": launch }, "name": "Launch standup", "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Sum up" },
        })),
    ));

    let held = vec![
        Held { kind: RefKind::Thread, id: owners.to_string(), title: "Owner's private diary", what: "the owner's assistant thread" },
        Held { kind: RefKind::Thread, id: owners_helper.to_string(), title: "Owner's errand", what: "a helper of the owner's assistant" },
        Held { kind: RefKind::Thread, id: maya.to_string(), title: "Maya's private chat", what: "a contact's conversation" },
        Held { kind: RefKind::Page, id: owners_page.to_string(), title: "Owner's medical notes", what: "the owner's assistant's page" },
        Held { kind: RefKind::Page, id: maya_page.to_string(), title: "Maya's guest list", what: "a contact conversation's page" },
        Held { kind: RefKind::Ask, id: owners_ask.to_string(), title: "Owner's private dinner", what: "the owner's assistant's ask" },
        Held { kind: RefKind::Ask, id: maya_ask.to_string(), title: "Maya's surprise party", what: "a contact conversation's ask" },
        Held { kind: RefKind::Item, id: owners_item.to_string(), title: "Owner's gift shopping", what: "a task the owner's assistant owes" },
        Held { kind: RefKind::Item, id: maya_item.to_string(), title: "Maya's flight change", what: "a task a contact's conversation owes" },
        Held { kind: RefKind::Routine, id: owners_routine.to_string(), title: "Owner's evening review", what: "a routine that turns in the owner's assistant" },
        Held { kind: RefKind::Routine, id: owners_assistant_routine.to_string(), title: "Owner's pill reminder", what: "the owner's assistant routine" },
        Held { kind: RefKind::Routine, id: maya_assistant_routine.to_string(), title: "Maya's weekly check-in", what: "a contact's assistant routine" },
        Held { kind: RefKind::Routine, id: proposed_routine.to_string(), title: "Owner's garden watering", what: "a routine proposed in the owner's assistant" },
        Held { kind: RefKind::Routine, id: same_thread.to_string(), title: "Maya's follow-up digest", what: "a routine last run in a contact's conversation" },
        Held { kind: RefKind::Item, id: launch_task.to_string(), title: "Maya's venue deposit", what: "a project's task a contact's conversation owes" },
        Held { kind: RefKind::Ask, id: launch_ask.to_string(), title: "Maya's deposit amount", what: "a worker's ask on a task a contact's conversation owes" },
    ];
    Setup { _dir: TempDir(dir), w, worker, peer, hive, home, home_two, owners, owners_helper, held, open_thread, open_page, open_item, open_routine }
}

/// A thread of work (an open project's worker or Hive, a thread outside any
/// project) sending to another thread of work: every held reference reads
/// as a ghost of its kind, and nothing is queued.
#[test]
fn a_thread_of_work_resolves_no_held_reference() {
    let Setup { mut w, worker, peer, hive, home, home_two, held, .. } = setup("work-sends");
    for (from, by, to) in [
        ("open worker -> peer", &worker, &peer),
        ("open Hive -> worker", &hive, &worker),
        ("thread outside projects -> another", &home, &home_two),
        ("thread outside projects -> open worker", &home, &worker),
    ] {
        for h in &held {
            read_alike(&mut w, &World::agent(by), to, h.kind, &h.id, &format!("{from}: {}", h.what));
        }
    }
}

/// The receiver is held to it too: the member (or the owner's assistant)
/// writing to a thread of work cannot hand it a reference the assistant
/// holds from it. The member's own message to an open Home thread carries
/// the assistant's threads themselves (each granted it to read,
/// [`the_member_lets_an_open_home_thread_read_what_he_attaches`]), never
/// what they own.
#[test]
fn a_thread_of_work_is_handed_no_held_reference() {
    let Setup { mut w, worker, home, owners, held, .. } = setup("work-handed");
    let member = w.member();
    for (from, by, to) in [
        ("member -> open worker", member.clone(), &worker),
        ("member -> thread outside projects", member, &home),
        ("owner's assistant -> open worker", World::agent(&owners), &worker),
        ("owner's assistant -> thread outside projects", World::agent(&owners), &home),
    ] {
        // The owner's assistant naming itself is held from the receiver
        // as any other of his own is.
        for h in &held {
            if from == "member -> thread outside projects" && h.kind == RefKind::Thread {
                continue;
            }
            read_alike(&mut w, &by, to, h.kind, &h.id, &format!("{from}: {}", h.what));
        }
    }
}

/// What the owner's own see, they still resolve: the member and the
/// owner's assistant writing to its helper, and the helper writing back,
/// carry every reference with its title.
#[test]
fn the_owners_own_still_resolve_every_reference() {
    let Setup { mut w, owners, owners_helper, held, .. } = setup("owners-own");
    let member = w.member();
    for (from, by, to) in [
        ("member -> owner's assistant", member.clone(), &owners),
        ("member -> owner's helper", member, &owners_helper),
        ("owner's assistant -> its helper", World::agent(&owners), &owners_helper),
        ("owner's helper -> owner's assistant", World::agent(&owners_helper), &owners),
    ] {
        for h in &held {
            if h.kind == RefKind::Thread && h.id == to.as_str() {
                continue;
            }
            resolves(&mut w, &by, to, h.kind, &h.id, h.title, &format!("{from}: {}", h.what));
        }
    }
}

/// A sending thread is held to it on its own: a thread outside projects
/// and the project's writing Hive write to none of the threads the
/// assistant holds from them, the owner's assistant thread and its helper
/// included (Review 2 `#5707` R7(b), and `a2a_only`: they reach the
/// owner's assistant by `assistant.a2a.send` alone). To them each is no
/// thread at all, just as a missing one, before any reference it would
/// carry is looked at.
#[test]
fn a_sending_thread_carries_nothing_held_from_it() {
    let Setup { mut w, hive, home, owners, owners_helper, held, .. } = setup("sender-held");
    let ghost_thread = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    for (from, by) in [("thread outside projects", &home), ("open Hive", &hive)] {
        for (whom, to) in [("owner's helper", &owners_helper), ("owner's assistant", &owners)] {
            let before = queued(&w, to);
            for h in held.iter().take(1).map(|h| (h.kind, h.id.clone())).chain([(RefKind::Thread, String::new())]) {
                let mut plain = carrying(to, h.0, &h.1);
                let mut unknown = carrying(&ghost_thread, h.0, &h.1);
                if h.1.is_empty() {
                    for command in [&mut plain, &mut unknown] {
                        if let Command::ThreadSendAttached(a) = command {
                            a.refs.clear();
                        }
                    }
                }
                let refused = w.refused(World::agent(by), plain);
                let none = w.refused(World::agent(by), unknown);
                assert_eq!(none, Rejected::not_found(RowRef::new(RowKind::Thread, ghost_thread.as_str())), "{from}: the premise");
                assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, to.as_str())), "{from} -> {whom}");
            }
            assert_eq!(queued(&w, to), before, "{from}: nothing reached the {whom}");
        }
    }
}

/// No over-blocking: threads of work still carry the open project's
/// threads, pages, tasks and routines to one another.
#[test]
fn threads_of_work_still_carry_open_references() {
    let Setup { mut w, worker, peer, hive, home, open_thread, open_page, open_item, open_routine, .. } = setup("open-refs");
    for (from, by, to) in [("open worker -> peer", &worker, &peer), ("open Hive -> worker", &hive, &worker), ("thread outside projects -> open worker", &home, &worker)] {
        resolves(&mut w, &World::agent(by), to, RefKind::Thread, open_thread.as_str(), "Order the banners", &format!("{from}: an open thread"));
        resolves(&mut w, &World::agent(by), to, RefKind::Page, open_page.as_str(), "Venue shortlist", &format!("{from}: an open page"));
        resolves(&mut w, &World::agent(by), to, RefKind::Item, open_item.as_str(), "Confirm the caterer", &format!("{from}: an open task"));
        resolves(&mut w, &World::agent(by), to, RefKind::Routine, open_routine.as_str(), "Launch standup", &format!("{from}: an open routine"));
    }
}

fn granted(w: &World, thread: &ThreadId) -> Vec<ThreadId> {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there").granted_threads
}

/// Whether `reader` reads `theirs` as Memory, the registry and the index
/// read a thread: by name (`recall_gate`, `recall_passes_named`), among the ids
/// it may name (`sees_thread_ids`), and listed by the index wherever the
/// member's index lists it.
fn reads(w: &World, reader: &ThreadId, theirs: &ThreadId) -> bool {
    let by = World::agent(reader);
    let gate = w.store.recall_gate(&by, theirs).is_ok();
    // Read by name (`recall.read`): the grant counts. Memory's searches and
    // questions (`recall_passes`) keep the assistant's conversation held,
    // granted or not.
    let passes = w.store.recall_passes_named(&by, theirs, &RecallFilter::default()).unwrap();
    assert!(!w.store.recall_passes(&by, theirs, &RecallFilter::default()).unwrap(), "{reader} on {theirs}: Memory's search passes a held conversation");
    let named = w.store.sees_thread_ids(&by, std::slice::from_ref(theirs)).unwrap().contains(theirs);
    assert_eq!(gate, named, "{reader} on {theirs}: the gate and the ids it may name disagree");
    if gate {
        assert!(passes, "{reader} on {theirs}: through the gate, held out by the filter");
    }
    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, limit: 200, ..Default::default() };
    let all = w.store.threads_index(&w.member(), &args, w.now).unwrap();
    if all.threads.iter().any(|e| &e.thread == theirs) {
        let index = w.store.threads_index(&by, &args, w.now).unwrap();
        let entry = index.threads.iter().find(|e| &e.thread == theirs);
        assert_eq!(entry.is_some(), gate && passes, "{reader} on {theirs}: the index and the gate disagree");
        // Listed by a grant alone: read, never asked.
        if let Some(entry) = entry {
            assert!(!entry.can_ask_peer, "{reader} on {theirs}: a granted conversation is offered to ask_peer");
        }
    }
    gate && passes
}

fn ids_of(held: &[Held], kind: RefKind) -> Vec<(ThreadId, &'static str)> {
    held.iter().filter(|h| h.kind == kind).map(|h| (ThreadId::parse(&h.id).unwrap(), h.title)).collect()
}

/// The member attaching the assistant's threads to an open Home thread:
/// each resolves with its title and is granted it to read, that one alone,
/// once each in the order given; another Home thread is granted nothing.
#[test]
fn the_member_lets_an_open_home_thread_read_what_he_attaches() {
    let Setup { mut w, home, home_two, held, .. } = setup("member-grants");
    let threads = ids_of(&held, RefKind::Thread);
    let (owners, maya) = (&threads[0].0, &threads[2].0);
    for (id, _) in &threads {
        assert!(!reads(&w, &home, id), "before any grant, {home} reads {id}");
    }
    let member = w.member();
    // Registered, so the index lists her conversation where it may.
    w.ok(member.clone(), command("thread.register", json!({ "thread": maya, "title": "Maya's private chat", "short_desc": "Planning the party with Maya." })));
    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, limit: 200, ..Default::default() };
    assert!(w.store.threads_index(&member, &args, w.now).unwrap().threads.iter().any(|e| e.thread == *maya), "the premise: the member's index lists her conversation");
    resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home: a contact's conversation");
    assert_eq!(granted(&w, &home), vec![maya.clone()]);
    assert!(reads(&w, &home, maya), "granted, {home} reads Maya's conversation");
    assert!(!reads(&w, &home, owners), "granted Maya's alone, {home} reads the owner's assistant thread");
    assert!(!reads(&w, &home_two, maya), "another Home thread reads what was granted {home}");
    // Again, and with the owner's: each once, in the order first given.
    resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home: the same again");
    resolves(&mut w, &member, &home, RefKind::Thread, owners.as_str(), "Owner's private diary", "member -> Home: the owner's assistant thread");
    assert_eq!(granted(&w, &home), vec![maya.clone(), owners.clone()]);
    assert!(reads(&w, &home, owners));
    // An inline chip grants as a listed reference does.
    let helper = &threads[1].0;
    let mut inline = carrying(&home, RefKind::Thread, "");
    if let Command::ThreadSendAttached(a) = &mut inline {
        a.refs.clear();
        a.text = format!("Look at [[pill:ref:thread:{helper}]] please");
    }
    w.ok(member.clone(), inline);
    assert!(granted(&w, &home).contains(helper), "an inline chip granted nothing: {:?}", granted(&w, &home));
    assert!(!reads(&w, &home_two, owners) && !reads(&w, &home_two, helper));
    // What they own is never carried, granted or not.
    for h in held.iter().filter(|h| h.kind != RefKind::Thread) {
        read_alike(&mut w, &member, &home, h.kind, &h.id, &format!("member -> granted Home: {}", h.what));
    }
    assert_eq!(granted(&w, &home).len(), 3, "a refused reference granted something");
}

/// Only the member's own message grants, and only to an open Home thread:
/// a thread's message (the owner's assistant, another Home thread) and the
/// member's to a project's thread grant nothing and resolve as before.
#[test]
fn nothing_but_the_members_message_to_an_open_home_thread_grants() {
    let Setup { mut w, worker, hive, home, home_two, owners, held, .. } = setup("only-member");
    let threads = ids_of(&held, RefKind::Thread);
    let maya = &threads[2].0;
    let member = w.member();
    for (from, by, to) in [
        ("member -> open worker", member.clone(), &worker),
        ("member -> open Hive", member.clone(), &hive),
        ("owner's assistant -> Home", World::agent(&owners), &home),
        ("Home -> another Home", World::agent(&home_two), &home),
    ] {
        read_alike(&mut w, &by, to, RefKind::Thread, maya.as_str(), &format!("{from}: a contact's conversation"));
        assert!(granted(&w, to).is_empty(), "{from}: granted {:?}", granted(&w, to));
    }
    assert!(!reads(&w, &home, maya) && !reads(&w, &worker, maya));
}

/// Every way a thread writes to, steers, interrupts, asks, wakes,
/// archives, renames, moves or pages a thread, from `by` to `to`.
fn writes(to: &ThreadId, other: &ThreadId) -> Vec<(&'static str, Command)> {
    let text = |t: &ThreadId| ThreadText { thread: t.clone(), text: "Hello there".into(), mentions: Vec::new(), execution_target: None, draft: None };
    vec![
        ("thread.send", Command::ThreadSend(text(to))),
        ("thread.steer", Command::ThreadSteer(text(to))),
        ("thread.send_attached", carrying(to, RefKind::Thread, other.as_str())),
        ("thread.interrupt", Command::ThreadInterrupt(OnThread { thread: to.clone() })),
        ("thread.rename", Command::ThreadRename(ThreadRename { thread: to.clone(), title: "Renamed".into() })),
        ("thread.ask_peer", command("thread.ask_peer", json!({ "thread": to, "text": "What did she say?" }))),
        ("wake.set", command("wake.set", json!({ "target": { "kind": "thread", "thread": to }, "due_at": 9_999_999_999_999i64 }))),
        (
            "page.create",
            Command::PageCreate(PageCreate {
                retention_sources: Default::default(),
                id: None,
                project: None,
                thread: Some(to.clone()),
                title: "Notes on her".into(),
                kind: "markdown".into(),
                content: None,
                blob: format!("sha256:{}", "7".repeat(64)),
                inline: false,
            }),
        ),
        ("thread.move", command("thread.move", json!({ "thread": to, "project": null }))),
        ("thread.archive", Command::ThreadArchive(OnThread { thread: to.clone() })),
    ]
}

/// What each write of [`writes`] from a Home thread to Maya's conversation
/// comes to, in a world of its own: done, or refused as what.
fn write_outcomes(grant: bool) -> Vec<(&'static str, Result<(), String>)> {
    let Setup { mut w, home, home_two, held, .. } = setup(if grant { "writes-granted" } else { "writes-plain" });
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    if grant {
        let member = w.member();
        resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home");
        assert!(reads(&w, &home, &maya));
    } else {
        // The same number of commands, a plain message in place of the one
        // that grants.
        let mut plain = carrying(&home, RefKind::Thread, "");
        if let Command::ThreadSendAttached(a) = &mut plain {
            a.refs.clear();
        }
        w.ok(w.member(), plain);
        assert!(!reads(&w, &home, &maya));
    }
    let by = World::agent(&home);
    writes(&maya, &home_two)
        .into_iter()
        .map(|(what, write)| {
            let outcome = w.send(by.clone(), write).map(|_| ()).map_err(|why| {
                // What it says, its ids written out: two worlds never share one.
                let said = format!("{why:?}");
                [maya.as_str(), home.as_str(), home_two.as_str()].iter().fold(said, |said, id| said.replace(id, "<id>"))
            });
            (what, outcome)
        })
        .collect()
}

/// A grant reads, and only reads: whatever a Home thread may or may not do
/// to the conversation (write to it, steer, interrupt, ask, wake, rename,
/// page, move or archive it), it does or is refused alike granted or not;
/// every guard of a write keeps `assistant::holds_from` whole. And the
/// granted thread carries it onward to no thread.
#[test]
fn a_grant_is_a_read_and_never_a_write() {
    let plain = write_outcomes(false);
    let granted_ = write_outcomes(true);
    assert_eq!(plain, granted_, "a grant changed what a Home thread may do to the conversation");

    let Setup { mut w, home, home_two, owners, held, .. } = setup("carry-on");
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    let member = w.member();
    resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home");
    // Carried onward to another Home thread, the sender's own hold refuses
    // it as nothing.
    read_alike(&mut w, &World::agent(&home), &home_two, RefKind::Thread, maya.as_str(), "granted Home -> another Home");
    // Nor to the owner's assistant (which sees it): a grant to read is no
    // way to write to him, held from the Home thread before any reference
    // is looked at (`a2a_only`: it reaches him by `assistant.a2a.send`).
    let before = queued(&w, &owners);
    for id in [maya.as_str(), ghost(RefKind::Thread)] {
        let refused = w.refused(World::agent(&home), carrying(&owners, RefKind::Thread, id));
        assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, owners.as_str())), "granted Home -> owner's assistant, carrying {id}");
    }
    assert_eq!(queued(&w, &owners), before, "granted Home -> owner's assistant: a message was queued");
}

/// A refusal of a write to `to` reads as one to an id that names no
/// thread, word for word once each names the id it was given, and nothing
/// is queued on `to`.
fn write_refused_as_nothing(w: &mut World, by: &Actor, to: &ThreadId, make: fn(&ThreadId) -> Command, what: &str) {
    let ghost_id: ThreadId = ghost(RefKind::Thread).parse().unwrap();
    let before = queued(w, to);
    let kept = w.refused(by.clone(), make(to));
    let missing = w.refused(by.clone(), make(&ghost_id));
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (&kept, &missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as nothing");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Thread, to.as_str()), "{what}: {kept:?}");
    assert_eq!((missing_row.kind, missing_row.id.as_str()), (RowKind::Thread, ghost_id.as_str()), "{what}: {missing:?}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(to.as_str(), "<id>"),
        format!("{missing} | {missing:?}").replace(ghost_id.as_str(), "<id>"),
        "{what}: a contact's conversation and a missing thread read apart"
    );
    assert_eq!(queued(w, to), before, "{what}: something was queued on the conversation");
}

fn plain_send(to: &ThreadId) -> Command {
    Command::ThreadSend(ThreadText { thread: to.clone(), text: "Tell her the venue moved".into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn plain_steer(to: &ThreadId) -> Command {
    Command::ThreadSteer(ThreadText { thread: to.clone(), text: "Tell her the venue moved".into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn plain_attached(to: &ThreadId) -> Command {
    let mut c = carrying(to, RefKind::Thread, "");
    if let Command::ThreadSendAttached(a) = &mut c {
        a.refs.clear();
    }
    c
}

/// No thread of work writes into a contact's conversation the assistant
/// holds from it, whatever ids it holds: the Home thread the member granted
/// it to read, another Home thread that learned its id, and an open
/// project's writing Hive each have `thread.send`, `thread.steer` (with her
/// turn running) and `thread.send_attached` refused as a missing thread,
/// nothing queued and nothing steered. So is the owner's assistant thread:
/// a Home thread and a Hive reach him with `assistant.a2a.send` alone
/// (`a2a_only`, as `rules` has it).
#[test]
fn no_thread_of_work_writes_into_a_contacts_conversation() {
    let Setup { mut w, hive, home, home_two, owners, held, .. } = setup("contact-writes");
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    let member = w.member();
    resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home");
    assert!(reads(&w, &home, &maya), "the premise: the Home thread reads her conversation");
    let writers = [("the granted Home thread", &home), ("another Home thread", &home_two), ("an open project's Hive", &hive)];
    for (who, by) in writers {
        for (how, make) in [("thread.send", plain_send as fn(&ThreadId) -> Command), ("thread.send_attached", plain_attached)] {
            write_refused_as_nothing(&mut w, &World::agent(by), &maya, make, &format!("{who}: {how}"));
        }
    }
    // Her turn running: a steer is refused alike, never given to it.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: maya.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let state = w.store.find::<Thread>(maya.as_str()).unwrap().unwrap().state;
    assert_eq!(state, ThreadState::Running, "the premise: her turn runs");
    for (who, by) in writers {
        write_refused_as_nothing(&mut w, &World::agent(by), &maya, plain_steer, &format!("{who}: thread.steer"));
        write_refused_as_nothing(&mut w, &World::agent(by), &maya, |t| {
            let mut c = plain_attached(t);
            if let Command::ThreadSendAttached(a) = &mut c {
                a.steer = true;
            }
            c
        }, &format!("{who}: thread.send_attached, steer"));
    }
    assert_eq!(w.store.find::<Thread>(maya.as_str()).unwrap().unwrap().state, ThreadState::Running, "her turn runs on, untouched");
    // The owner's assistant takes a Home thread's and a Hive's word over
    // agent-to-agent alone (`a2a_only`): written straight into his thread,
    // it reads as no thread at all.
    for (who, by) in [("Home", &home), ("Hive", &hive)] {
        for (how, make) in [("thread.send", plain_send as fn(&ThreadId) -> Command), ("thread.send_attached", plain_attached)] {
            write_refused_as_nothing(&mut w, &World::agent(by), &owners, make, &format!("{who} -> owner's assistant: {how}"));
        }
        let a2a = Command::AssistantA2aSend(A2aSend { id: None, to: None, on_behalf: None, kind: A2aKind::Request, text: "Tell her the venue moved".into(), urgent: false, spend: None });
        let sent = w.send(World::agent(by), a2a).unwrap_or_else(|why| panic!("{who} -> owner's assistant over agent-to-agent: {why}"));
        let landed = [EventKind::ThreadSteered, EventKind::ThreadMessageQueued].into_iter().flat_map(|kind| events_of(&sent.events, kind)).filter(|e| e.row.id == owners.as_str()).count();
        assert_eq!(landed, 1, "{who}: lands once on the owner's assistant: {:?}", sent.events);
    }
}

/// A refusal inside the send itself leaves no grant behind either. The
/// member's message to a settled thread would bring it back; one refused
/// there (a role tagged outside any project) leaves it settled, and grants
/// nothing.
#[test]
fn a_refusal_in_the_send_leaves_no_grant() {
    let Setup { mut w, home, held, .. } = setup("archived-receiver");
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    let member = w.member();
    w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: home.clone() }));
    let role: RoleId = "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    let mut message = carrying(&home, RefKind::Thread, maya.as_str());
    if let Command::ThreadSendAttached(a) = &mut message {
        a.mentions = vec![TurnMention::Role { role, name: "Review".into() }];
    }
    let refused = w.send(member.clone(), message);
    assert!(refused.is_err(), "a role tagged outside any project was taken: {refused:?}");
    assert!(granted(&w, &home).is_empty(), "a refused message granted {:?}", granted(&w, &home));
    assert!(!reads(&w, &home, &maya));
    assert_eq!(w.store.find::<Thread>(home.as_str()).unwrap().unwrap().state, ThreadState::Archived, "a refused message brought it back");
}

/// The member's message to a contact's conversation or to a routine's run
/// is to no open Home thread: what the assistant holds from them is refused
/// as nothing, and granted to neither.
#[test]
fn a_contacts_conversation_and_a_routines_run_are_granted_nothing() {
    let Setup { mut w, held, .. } = setup("other-receivers");
    let threads = ids_of(&held, RefKind::Thread);
    let (owners, maya) = (threads[0].0.clone(), threads[2].0.clone());
    let member = w.member();
    // Maya's conversation is given nothing of the owner's.
    read_alike(&mut w, &member, &maya, RefKind::Thread, owners.as_str(), "member -> a contact's conversation: the owner's assistant thread");
    assert!(granted(&w, &maya).is_empty());
    // A workspace routine's run, outside any project.
    let routine: RoutineId = made(&w.ok(
        member.clone(),
        command("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Nightly tidy", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Tidy up" } })),
    ));
    w.ok(member.clone(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
    let run = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine: r, .. } if *r == routine))
        .expect("the routine's run");
    assert!(run.project.is_none(), "the premise: a run outside any project");
    for id in [&owners, &maya] {
        read_alike(&mut w, &member, &run.id, RefKind::Thread, id.as_str(), &format!("member -> a routine's run: {id}"));
    }
    assert!(granted(&w, &run.id).is_empty());
}

/// A message refused (a reference that is not there beside one granted)
/// leaves no grant behind.
#[test]
fn a_refused_message_leaves_no_grant() {
    let Setup { mut w, home, held, .. } = setup("atomic");
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    let member = w.member();
    for (kind, bad) in [(RefKind::Page, ghost(RefKind::Page).to_owned()), (RefKind::Page, held.iter().find(|h| h.kind == RefKind::Page).unwrap().id.clone())] {
        let mut send = carrying(&home, RefKind::Thread, maya.as_str());
        if let Command::ThreadSendAttached(a) = &mut send {
            a.refs.push(Reference { kind, id: bad.clone() });
        }
        let refused = w.refused(member.clone(), send);
        assert!(matches!(refused, Rejected::NotFound { .. }), "{bad}: {refused:?}");
        assert!(granted(&w, &home).is_empty(), "{bad}: a refused message granted {:?}", granted(&w, &home));
        assert!(!reads(&w, &home, &maya));
    }
    // A file kept on no node: refused, nothing granted.
    let mut send = carrying(&home, RefKind::Thread, maya.as_str());
    if let Command::ThreadSendAttached(a) = &mut send {
        a.files.push(pill_proto::attach::FileRef { node: Some("nod_01JD0000000000000000000000".parse().unwrap()), path: "/tmp/x.txt".into(), name: String::new() });
    }
    assert!(w.send(member.clone(), send).is_err());
    assert!(granted(&w, &home).is_empty(), "a refused message granted {:?}", granted(&w, &home));
}

/// Moving the thread into a project takes every grant, and they are not
/// found again when it comes back to Home.
#[test]
fn moving_into_a_project_takes_the_grants() {
    let Setup { mut w, home, held, .. } = setup("move-revokes");
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    let member = w.member();
    resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home");
    assert!(reads(&w, &home, &maya));
    let elsewhere = w.project("Elsewhere");
    w.ok(member.clone(), command("thread.move", json!({ "thread": home, "project": elsewhere })));
    assert!(granted(&w, &home).is_empty(), "moved into a project, it kept {:?}", granted(&w, &home));
    assert!(!reads(&w, &home, &maya), "moved into a project, it reads the conversation");
    // In a project, the member's message grants nothing.
    read_alike(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "member -> moved thread");
    w.ok(member.clone(), command("thread.move", json!({ "thread": home, "project": null })));
    assert!(granted(&w, &home).is_empty());
    assert!(!reads(&w, &home, &maya), "back in Home, it reads the conversation again unasked");
}

/// No sealed wall is crossed: a conversation moved into a sealed project
/// is not granted to an open Home thread, and a Home thread under sealed
/// work (a helper of a sealed project's thread) is granted nothing.
#[test]
fn a_grant_crosses_no_sealed_wall() {
    let Setup { mut w, home, held, .. } = setup("sealed");
    let threads = ids_of(&held, RefKind::Thread);
    let (owners, maya) = (threads[0].0.clone(), threads[2].0.clone());
    let member = w.member();
    let vault: CompartmentId = made(&w.ok(member.clone(), command("compartment.create", json!({ "name": "Vault", "sealed": true }))));
    let client = w.project("Client");
    w.ok(member.clone(), command("project.set_compartment", json!({ "project": client, "compartment": vault })));
    let sealed_worker = w.thread(Some(&client), "Audit");
    let mut create = new_thread(None, "Sealed errand");
    create.parent = Some(ThreadParent { thread: sealed_worker.clone(), parent_as: ParentAs::Helper });
    let sealed_home: ThreadId = made(&w.ok(member.clone(), Command::ThreadCreate(create)));
    assert!(w.store.find::<Thread>(sealed_home.as_str()).unwrap().unwrap().project.is_none(), "the premise: a helper outside any project");
    for id in [&owners, &maya] {
        let refused = w.refused(member.clone(), carrying(&sealed_home, RefKind::Thread, id.as_str()));
        assert!(matches!(refused, Rejected::NotFound { .. }), "member -> sealed Home helper: {id}: {refused:?}");
    }
    assert!(granted(&w, &sealed_home).is_empty());
    // Maya's conversation in the sealed project: never granted to open Home.
    w.ok(member.clone(), command("thread.move", json!({ "thread": maya, "project": client })));
    read_alike(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "member -> Home: a conversation behind a sealed wall");
    assert!(granted(&w, &home).is_empty());
    assert!(!reads(&w, &home, &maya));
}

/// What `thread.ask_peer` makes of `to` asked by `by`, for the index's
/// `can_ask_peer` to agree with: taken, or refused for who asks whom. An
/// asked thread held by a blocking ask of its own answers once it closes:
/// offered still.
fn peer_takes(w: &mut World, by: &ThreadId, to: &ThreadId) -> (bool, String) {
    match w.send(World::agent(by), command("thread.ask_peer", json!({ "thread": to, "text": "Where are you at?" }))) {
        Ok(_) => (true, "taken".into()),
        Err(refused) => {
            let said = refused.to_string();
            (matches!(refused, Rejected::Conflict { .. }) && said.contains("waits for its own ask"), said)
        }
    }
}

/// `threads.index`'s `can_ask_peer` is what `thread.ask_peer` does, cell
/// by cell: every asker (an open worker and its peer, a thread that only
/// reads, the project's Hive and a peer Hive, another project's worker and
/// Hive, threads outside projects (one granted Maya's conversation to
/// read), the owner's assistant and its helper) over every thread its index
/// lists (itself, an archived thread, the project's check-in, Hives of
/// either project, a contact's conversation read by a grant alone or
/// listed with none, …).
#[test]
fn the_index_offers_ask_peer_exactly_where_the_reducer_takes_it() {
    let Setup { mut w, worker, peer, hive, home, home_two, owners, owners_helper, held, .. } = setup("ask-peer-parity");
    let maya = ids_of(&held, RefKind::Thread)[2].0.clone();
    let member = w.member();
    let launch = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().project.expect("the worker's project");
    let hive_two = w.discussion(&launch, "Second Hive discussion");
    let reader_role = w.role("Reviewer", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.reads_only = true;
    });
    let reader = w.thread_in(&launch, &reader_role, "Review the quotes");
    let archived = w.thread(Some(&launch), "Old flyer run");
    let engineering = w.project("Engineering");
    let eng_hive = w.hive(&engineering);
    let eng_worker = w.thread(Some(&engineering), "Fix the build");
    // The project's check-in, started by a worker's ask.
    w.ok(
        World::agent(&worker),
        command(
            "ask.raise",
            json!({
                "thread": worker,
                "title": "Matte or gloss?",
                "context": "A thread asks so its work can go on: this ask is a test fixture.",
                "parts": [{ "kind": "text", "id": "p1", "question": "Which finish?" }]
            }),
        ),
    );
    let check_in = w.store.find::<Project>(launch.as_str()).unwrap().unwrap().check_in.expect("a check-in");
    assert!(w.store.find::<Thread>(check_in.as_str()).unwrap().unwrap().origin.is_hidden_hub(), "the premise: {check_in} is hidden");
    let every = [&worker, &peer, &hive, &hive_two, &reader, &archived, &check_in, &eng_hive, &eng_worker, &home, &home_two, &owners, &owners_helper, &maya];
    for thread in every {
        let _ = w.send(member.clone(), command("thread.register", json!({ "thread": thread, "title": "At work", "short_desc": "Doing its part." })));
    }
    w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: archived.clone() }));
    // Granted to read, never to ask.
    resolves(&mut w, &member, &home, RefKind::Thread, maya.as_str(), "Maya's private chat", "member -> Home: a contact's conversation");

    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, include_self: true, limit: 200, ..Default::default() };
    let mut cells = 0;
    let mut offered = 0;
    let mut seen: std::collections::HashSet<(ThreadId, ThreadId)> = std::collections::HashSet::new();
    for by in [&worker, &peer, &reader, &hive, &hive_two, &eng_worker, &eng_hive, &home, &home_two, &owners, &owners_helper] {
        let index = w.store.threads_index(&World::agent(by), &args, w.now).unwrap_or_else(|e| panic!("{by}'s index: {e:?}"));
        for entry in index.threads {
            let (takes, said) = peer_takes(&mut w, by, &entry.thread);
            assert_eq!(entry.can_ask_peer, takes, "{by} asking {}: the index offers {} but the reducer said {said}", entry.thread, entry.can_ask_peer);
            cells += 1;
            offered += usize::from(takes);
            seen.insert((by.clone(), entry.thread.clone()));
        }
    }
    // Every kind of cell was there to judge.
    for (by, to, what) in [
        (&worker, &worker, "itself"),
        (&worker, &archived, "an archived thread"),
        (&worker, &peer, "a peer"),
        (&worker, &hive, "its own Hive"),
        (&reader, &eng_hive, "another project's Hive, by a thread that only reads"),
        (&hive, &hive_two, "a peer Hive"),
        (&hive, &check_in, "its own check-in"),
        (&eng_hive, &check_in, "another project's check-in"),
        (&eng_worker, &hive, "another project's Hive"),
        (&home, &maya, "a contact's conversation read by a grant alone"),
        (&owners, &maya, "a contact's conversation listed without a grant"),
        (&home, &hive, "a project's Hive, by a thread outside projects"),
    ] {
        assert!(seen.contains(&(by.clone(), to.clone())), "the premise: {by}'s index lists {what} ({to})");
    }
    assert!(offered > 0 && offered < cells, "{offered} of {cells} offered: both kinds judged");
}
