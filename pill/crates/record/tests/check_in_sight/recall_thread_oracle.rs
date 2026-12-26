//! Memory read by name (`recall_read` with `thread`, and the work history
//! it gives first) tells a thread the caller may not see from an id that
//! names nothing by not one byte. A thread across a sealed compartment, the
//! owner's assistant thread and a contact's conversation are each refused
//! `NotFound(Thread)`, as a missing id is, to an open project's worker, a
//! Home thread, an open project's Hive and a thread of another sealed
//! compartment alike (`registry::recall_gate`, `registry::work_history`).
//! What a caller may read, it still reads.
//!
//! Run with `cargo test -p pill-record --test check_in_sight recall_thread_oracle::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";
const GHOST: &str = "thr_01JD0000000000000000000000";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn register(thread: &ThreadId, title: &str, desc: &str) -> Command {
    Command::ThreadRegister(ThreadRegister {
        thread: Some(thread.clone()),
        title: title.into(),
        short_desc: desc.into(),
        focus_paths: Some(Vec::new()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    })
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment = made::<CompartmentId>(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true }),
    ));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

/// Memory switched off for a project, as the member answers its ask.
fn memory_off(w: &mut World, project: &ProjectId) {
    let asked = w.ok(w.member(), Command::ProjectSetMemory(ProjectSetMemory { project: project.clone(), on: false, from_start: false }));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    assert!(!w.store.find::<Project>(project.as_str()).unwrap().unwrap().settings.memory.on, "memory is off");
}

/// What Memory answers a thread it may see in a project whose memory is
/// off: the gate says so, and there is no history to read.
fn memory_off_answer(thread: &ThreadId) -> Rejected {
    Rejected::invalid(format!("memory is off for the project of {thread}: its sessions are not found"))
}

fn nothing(refused: &Rejected) -> RowRef {
    match refused {
        Rejected::NotFound { row } => row.clone(),
        other => panic!("refused as {other:?}, not as nothing"),
    }
}

/// A refusal of a thread kept from the caller and one of an id that names
/// no thread read the same, word for word and as JSON, once each names
/// the id it was given.
fn read_alike(kept: &Rejected, kept_id: &str, missing: &Rejected, what: &str) {
    let (kept_row, missing_row) = (nothing(kept), nothing(missing));
    assert_eq!(kept_row.kind, RowKind::Thread, "{what}");
    assert_eq!(missing_row.kind, RowKind::Thread, "{what}");
    assert_eq!(kept_row.id, kept_id, "{what}: the refusal names another row than the one given");
    assert_eq!(missing_row.id, GHOST, "{what}");
    let json = |r: &Rejected| serde_json::to_string(r).unwrap();
    assert_eq!(
        format!("{kept} | {kept:?} | {}", json(kept)).replace(kept_id, "<id>"),
        format!("{missing} | {missing:?} | {}", json(missing)).replace(GHOST, "<id>"),
        "{what}: a hidden thread and a missing one read apart"
    );
}

/// Both of Memory's reads by name refuse `by` the thread `kept` exactly as
/// they refuse an id that names no thread.
fn kept_as_missing(w: &World, who: &str, by: &ThreadId, kept: &ThreadId, what: &str) {
    let (reader, ghost) = (World::agent(by), ThreadId::parse(GHOST).unwrap());
    let gate = w.store.recall_gate(&reader, kept).err().unwrap_or_else(|| panic!("{who} passed the gate to {what}"));
    let gate_gone = w.store.recall_gate(&reader, &ghost).expect_err("no such thread");
    read_alike(&gate, kept.as_str(), &gate_gone, &format!("{who}: recall_gate of {what}"));
    let history = w.store.work_history(&reader, kept).err().unwrap_or_else(|| panic!("{who} read the work history of {what}"));
    let history_gone = w.store.work_history(&reader, &ghost).expect_err("no such thread");
    read_alike(&history, kept.as_str(), &history_gone, &format!("{who}: work_history of {what}"));
}

struct Setup {
    w: World,
    /// An open project's worker, a peer of it, and its Hive.
    worker: ThreadId,
    peer: ThreadId,
    hive: ThreadId,
    /// A thread outside any project.
    home: ThreadId,
    /// A thread of one sealed compartment, and one of another.
    audit: ThreadId,
    audit_peer: ThreadId,
    vault: ThreadId,
    /// A thread of a third sealed compartment whose memory is off, and one
    /// of an open project whose memory is off.
    cellar: ThreadId,
    shelved: ThreadId,
    /// The owner's assistant thread, and a contact's conversation.
    owners: ThreadId,
    maya: ThreadId,
}

fn setup() -> Setup {
    let mut w = World::new();
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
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

    let launch = w.project("Spring launch");
    let client_a = sealed_project(&mut w, "Client A");
    let client_b = sealed_project(&mut w, "Client B");
    let client_c = sealed_project(&mut w, "Client C");
    let archive = w.project("Archive");
    let worker = w.thread(Some(&launch), "Print quotes");
    let peer = w.thread(Some(&launch), "Venue list");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Setting up");
    let audit = w.thread(Some(&client_a), "Audit");
    let audit_peer = w.thread(Some(&client_a), "Audit notes");
    let vault = w.thread(Some(&client_b), "Vault");
    let cellar = w.thread(Some(&client_c), "Cellar");
    let shelved = w.thread(Some(&archive), "Shelved");
    for (thread, title) in [
        (&worker, "Print quotes"),
        (&peer, "Venue list"),
        (&audit, "Ledger audit"),
        (&audit_peer, "Audit notes"),
        (&vault, "Vault keys"),
        (&cellar, "Cellar stock"),
        (&shelved, "Shelved plans"),
    ] {
        w.ok(w.member(), register(thread, title, &format!("Working on {title}.")));
    }
    // Registered while it remembered; then its memory goes off.
    memory_off(&mut w, &client_c);
    memory_off(&mut w, &archive);
    Setup { w, worker, peer, hive, home, audit, audit_peer, vault, cellar, shelved, owners, maya }
}

/// itm_01M9J2HCXQJ4NM2SVNDF3VJ5CC (#6758 O1): `recall_gate` and
/// `work_history` answered a missing id `NotFound`, a sealed thread
/// `NotAllowed` and let an assistant-held one through to be refused in other
/// words, so any thread could tell which `thr_*` ids were there. Now each
/// thread hidden from a caller reads to it as no thread at all.
#[test]
fn a_thread_hidden_from_the_caller_reads_to_memory_as_no_thread_at_all() {
    let s = setup();
    let callers = [("an open worker", &s.worker), ("a Home thread", &s.home), ("an open Hive", &s.hive), ("another compartment's thread", &s.vault)];
    for (who, by) in callers {
        // The premise: each target is out of the caller's sight.
        let held = s.w.store.assistant_held_from(by).unwrap();
        assert!(held.contains(&s.owners) && held.contains(&s.maya), "the premise: {who} is held from the assistant's");
        for (what, kept) in [
            ("a sealed thread", &s.audit),
            ("a sealed thread whose memory is off", &s.cellar),
            ("the owner's assistant thread", &s.owners),
            ("a contact's conversation", &s.maya),
        ] {
            kept_as_missing(&s.w, who, by, kept, what);
        }
    }
    // A sealed thread is held from another compartment's, and that one
    // from the first: both ways.
    kept_as_missing(&s.w, "a sealed thread", &s.audit, &s.vault, "another compartment's thread");
    // A contact's conversation sees neither the owner's thread nor work.
    for (what, kept) in [("the owner's assistant thread", &s.owners), ("a sealed thread", &s.audit), ("an open worker", &s.worker)] {
        kept_as_missing(&s.w, "a contact's conversation", &s.maya, kept, what);
    }
}

/// What a caller may see, Memory still reads by name: itself, its
/// project's threads, its own compartment's; the owner's assistant reads
/// its conversations and open work, and the member reads every one.
#[test]
fn what_the_caller_may_see_memory_still_reads_by_name() {
    let s = setup();
    let reads = |by: Actor, thread: &ThreadId, who: &str| {
        s.w.store.recall_gate(&by, thread).unwrap_or_else(|why| panic!("{who} may read {thread}: {why}"));
        s.w.store.work_history(&by, thread).unwrap_or_else(|why| panic!("{who} may read the history of {thread}: {why}"))
    };
    for (who, by, thread) in [
        ("a worker, itself", &s.worker, &s.worker),
        ("a worker, its peer", &s.worker, &s.peer),
        ("an open Hive, its worker", &s.hive, &s.worker),
        ("a Home thread, an open worker", &s.home, &s.worker),
        ("a sealed thread, its peer", &s.audit, &s.audit_peer),
    ] {
        let history = reads(World::agent(by), thread, who).unwrap_or_else(|| panic!("{who}: remembered"));
        assert!(!history.history.is_empty(), "{who}");
    }
    for thread in [&s.maya, &s.worker] {
        reads(World::agent(&s.owners), thread, "the owner's assistant");
    }
    for thread in [&s.worker, &s.audit, &s.vault, &s.owners, &s.maya] {
        reads(s.w.member(), thread, "the member");
    }
    assert!(reads(s.w.member(), &s.audit, "the member").is_some());
}

/// Review 1 #7127 P2-1: a project whose memory is off answers "memory is
/// off" for a thread of it only once the caller may see that thread
/// (`recalled_thread` runs before `remembered_from`). A hidden one reads as
/// no thread at all, as above; one the caller sees still says its memory
/// is off, and has no history to give.
#[test]
fn memory_off_is_said_only_of_a_thread_the_caller_sees() {
    let s = setup();
    for (who, by) in [("an open worker", World::agent(&s.worker)), ("a Home thread", World::agent(&s.home)), ("an open Hive", World::agent(&s.hive)), ("the member", s.w.member())] {
        assert_eq!(s.w.store.recall_gate(&by, &s.shelved).unwrap_err(), memory_off_answer(&s.shelved), "{who}");
        assert!(s.w.store.work_history(&by, &s.shelved).unwrap_or_else(|why| panic!("{who}: {why}")).is_none(), "{who}");
    }
    // The member sees the sealed one too, and is told its memory is off.
    assert_eq!(s.w.store.recall_gate(&s.w.member(), &s.cellar).unwrap_err(), memory_off_answer(&s.cellar));
    assert!(s.w.store.work_history(&s.w.member(), &s.cellar).unwrap().is_none());
}
