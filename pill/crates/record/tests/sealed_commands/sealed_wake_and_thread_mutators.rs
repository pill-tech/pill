//! A wake (`wake.set`, `wake.cancel`) and every command that changes a
//! thread (`thread.archive`, `thread.rename`, `thread.pin`, `thread.snooze`,
//! `thread.wait_helpers`,
//! `thread.link`, `thread.move`, `thread.queued_edit`, `thread.queued_move`,
//! `thread.queued_cancel`, `thread.interrupt`, `thread.set_target`,
//! `thread.set_vm_network`, and `thread.handoff`, `thread.compact`,
//! `thread.restore`) from a caller that may not see the thread (across a
//! sealed compartment's wall, or held from it by the assistant) reads, word
//! for word, as one naming a thread, item, wake or outcome that is not there,
//! whatever state it is in; nothing of it changes. Among threads that see one
//! another, a project's worker changes only a thread it answers for (itself,
//! one that started it at any depth, its project's Hive); a Hive any thread
//! of its own project, and elsewhere only what it answers for; the owner's
//! assistant and a thread outside projects any thread they see
//! (`run::may_manage_thread`); the member and the hub change any as before.
//! A routine sets a wake only on what work of its scope reaches (a project's
//! routine only on its own project's threads and items), and never on a
//! conversation the assistant holds but its own contact's; neither a thread
//! nor a routine names a wake's id.
//!
//! `#5942 P2-1 / P2-3 / N3`, `itm_01M9GTRZVVCH7NZAAJSENQY9W4`; `#6795`
//! Minor 7, `itm_01M9J139H5GJR12JXFB138XAQH`.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_wake_and_thread_mutators::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";
const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";
const GHOST_WAKE: &str = "wak_01JD0000000000000000000000";
const GHOST_OUTCOME: &str = "out_01JD0000000000000000000000";
const GONE_CALLER: &str = "thr_01JD0000000000000000000001";
const OWNER_PHONE: &str = "+15550100";
const SENDBLUE: &str = "dev.pill.sendblue";
const A_MINUTE: Millis = 60_000;
const SOMEDAY: Millis = 4_102_444_800_000;

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn id<T: std::str::FromStr>(s: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    s.parse().expect("a well-formed id")
}

fn ghost() -> ThreadId {
    id(GHOST_THREAD)
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

/// The whole row as stored, to tell that nothing of it changed.
fn snapshot(w: &World, thread: &ThreadId) -> Value {
    serde_json::to_value(row(w, thread)).unwrap()
}

fn wakes(w: &World) -> Vec<Wake> {
    w.store.all::<Wake>().unwrap()
}

fn wake_on(thread: &ThreadId, due_at: Millis) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due_at), event: None })
}

fn wake_for(item: &ItemId, due_at: Millis) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: Some(due_at), event: None })
}

fn cancel(wake: &WakeId) -> Command {
    Command::WakeCancel(OnWake { wake: wake.clone() })
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn says(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

type Make = fn(&ThreadId) -> Command;
/// A command naming a thread, that may close over what else it names.
type MakeWith = Box<dyn Fn(&ThreadId) -> Command>;

/// Every command that changes a thread or sets its wake, each naming only
/// the thread (and a message or outcome checked after it).
fn sweep() -> Vec<(&'static str, Make)> {
    vec![
        ("thread.archive", |t| command("thread.archive", json!({ "thread": t }))),
        ("thread.rename", |t| command("thread.rename", json!({ "thread": t, "title": "Peek inside" }))),
        ("thread.pin", |t| command("thread.pin", json!({ "thread": t, "on": true }))),
        ("thread.set_auto_settle", |t| command("thread.set_auto_settle", json!({ "thread": t, "auto_settle": false }))),
        ("thread.snooze", |t| command("thread.snooze", json!({ "thread": t, "until": SOMEDAY }))),
        ("thread.wait_helpers", |t| command("thread.wait_helpers", json!({ "thread": t, "indefinite": true }))),
        ("thread.wait_helpers clear", |t| command("thread.wait_helpers", json!({ "thread": t, "clear": true }))),
        ("thread.link", |t| command("thread.link", json!({ "thread": t, "outcome": GHOST_OUTCOME, "on": true }))),
        ("thread.link off", |t| command("thread.link", json!({ "thread": t, "outcome": GHOST_OUTCOME, "on": false }))),
        ("thread.move", |t| command("thread.move", json!({ "thread": t, "project": null }))),
        ("thread.queued_edit", |t| command("thread.queued_edit", json!({ "thread": t, "message": "msg_peek", "text": "Peek inside" }))),
        ("thread.queued_move", |t| command("thread.queued_move", json!({ "thread": t, "message": "msg_peek", "to": 0 }))),
        ("thread.queued_cancel", |t| command("thread.queued_cancel", json!({ "thread": t, "message": "msg_peek" }))),
        ("thread.interrupt", |t| command("thread.interrupt", json!({ "thread": t }))),
        ("thread.set_target", |t| command("thread.set_target", json!({ "thread": t, "target": null }))),
        ("thread.set_vm_network", |t| command("thread.set_vm_network", json!({ "thread": t, "network": null }))),
        ("thread.handoff", |t| command("thread.handoff", json!({ "thread": t, "model": "gpt-6.1-terra" }))),
        ("thread.compact", |t| command("thread.compact", json!({ "thread": t }))),
        ("thread.restore", |t| command("thread.restore", json!({ "thread": t, "point": "pt_1" }))),
        ("wake.set", |t| wake_on(t, SOMEDAY)),
    ]
}

/// Two refusals read the same, word for word, once each names the id it
/// was given.
fn alike(kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(missing_id, "<id>"),
        "{what}: what the caller may not see and what is not there read apart"
    );
}

/// Refused as a row of `kind` that is not there, word for word as `missing`.
fn hidden_as(kind: RowKind, kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (kept, missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as nothing");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (kind, kept_id), "{what}: {kept:?}");
    assert_eq!((missing_row.kind, missing_row.id.as_str()), (kind, missing_id), "{what}: {missing:?}");
    alike(kept, kept_id, missing, missing_id, what);
}

struct Walls {
    client_a: ProjectId,
    client_b: ProjectId,
    client_c: ProjectId,
    launch: ProjectId,
}

/// Two sealed compartments (A: Client A and Client B; C: Client C) and an
/// open project. Client A's threads may run on a place of their own.
fn walls(w: &mut World) -> Walls {
    let a: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "A", "sealed": true }))));
    let c: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "C", "sealed": true }))));
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    let client_c = w.project("Client C");
    for (project, compartment) in [(&client_a, &a), (&client_b, &a), (&client_c, &c)] {
        w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    }
    let launch = w.project("Spring launch");
    let place = w.place("Client A's machine", 4);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place: place.clone() },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![a.clone()] }, ..Reach::nowhere() }),
            force: true,
        }),
    );
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: client_a.clone(),
            threads: Some(vec![PlaceSwitch { place, on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    Walls { client_a, client_b, client_c, launch }
}

/// The owner's conversation with the assistant and two contacts'
/// conversations (Maya's and Noor's), on an iMessage line.
struct Lines {
    owner: ThreadId,
    maya: ThreadId,
    noor: ThreadId,
}

fn lines(w: &mut World) -> Lines {
    let plugin = PluginInstall {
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
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(owner.clone()),
            ..ChannelAdd::default()
        }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "what's on today?", 1)));
    let owner = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_tier == Tier::Owner))
        .expect("the owner's conversation")
        .id;
    let place = w.place("Guests", 4);
    let contact = |w: &mut World, name: &str, phone: &str, at: Millis| -> ThreadId {
        let from = ChannelAddress { kind: "phone".into(), address: phone.into() };
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from.clone(), format!("hi it's {name}"), at)));
        let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == from.address).unwrap().id;
        w.ok(
            w.member(),
            Command::AssistantContactApprove(ContactApprove {
                request,
                access: AccessChoice::preset(Tier::Trusted),
                runs_at: Some(RunsAt::Place(place.clone())),
                name: Some(name.into()),
                contact: None,
                confirm_preapproval: false,
                messages: Vec::new(),
                change_access: false,
            }),
        );
        let theirs = |w: &World| {
            w.store
                .all::<Thread>()
                .unwrap()
                .into_iter()
                .find(|t| t.contact_conversation() && t.assistant.as_ref().is_some_and(|tag| tag.contact_name == name))
        };
        if theirs(w).is_none() {
            w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "are you there?", at + 1)));
        }
        theirs(w).unwrap_or_else(|| panic!("{name}'s conversation")).id
    };
    let maya = contact(w, "Maya", "+15550111", 10);
    let noor = contact(w, "Noor", "+15550122", 20);
    Lines { owner, maya, noor }
}

/// A thread the member starts with a parent: a helper of it.
fn helper_of(w: &mut World, parent: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// Every command of the sweep, from `by` to `kept` and to an id that names
/// no thread, reads alike as no thread; nothing of `kept` changes and no wake
/// is set. A contact's conversation is refused most of them before any row
/// is read (`assistant::contact_thread_guard`, in its own contact's name),
/// and a caller whose own row is gone some of them as itself not being
/// there (`setting::guard`): from either, the two refusals read alike,
/// whatever they are. No refusal names the contact whose conversation
/// `kept` is.
fn kept_from(w: &mut World, who: &str, by: &Actor, target: &str, kept: &ThreadId, only: &[&str]) {
    let lenient = match by {
        Actor::Thread { thread } => match w.store.find::<Thread>(thread.as_str()).unwrap() {
            Some(caller) => caller.contact_conversation(),
            None => true,
        },
        _ => false,
    };
    let theirs = row(w, kept).assistant.filter(|tag| tag.contact_tier != Tier::Owner).map(|tag| tag.contact_name);
    for (what, make) in sweep() {
        if !only.is_empty() && !only.contains(&what) {
            continue;
        }
        let what = format!("{who} -> {target}, {what}");
        let (before, wakes_before) = (snapshot(w, kept), wakes(w).len());
        let refused = w.refused(by.clone(), make(kept));
        let gone = w.refused(by.clone(), make(&ghost()));
        let as_target = matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thread && row.id == kept.as_str());
        if lenient && !as_target {
            alike(&refused, kept.as_str(), &gone, GHOST_THREAD, &what);
        } else {
            hidden_as(RowKind::Thread, &refused, kept.as_str(), &gone, GHOST_THREAD, &what);
        }
        if let Some(name) = &theirs {
            assert!(!format!("{refused} {refused:?}").contains(name.as_str()), "{what}: the refusal names {name}: {refused}");
        }
        assert_eq!(snapshot(w, kept), before, "{what}: the thread changed");
        assert_eq!(wakes(w).len(), wakes_before, "{what}: a wake was set");
    }
}

/// Threads outside the compartment (an open project's Hive and worker, a
/// thread outside projects, the owner's assistant, another sealed
/// compartment's thread, a contact's conversation) are told a sealed thread,
/// live, archived or running, is not there, by every command that changes
/// it, exactly as an id that names no thread is.
#[test]
fn a_sealed_thread_reads_as_missing_to_every_command_that_changes_it() {
    let mut w = World::new();
    let Walls { client_a, client_c, launch, .. } = walls(&mut w);
    let Lines { owner, maya, .. } = lines(&mut w);
    let open_hive = w.hive(&launch);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let other_sealed = w.thread(Some(&client_c), "Client C notes");

    let live = w.thread(Some(&client_a), "Client A plans");
    let archived = w.thread(Some(&client_a), "Client A, last year");
    w.ok(w.member(), command("thread.archive", json!({ "thread": archived })));
    let running = w.thread(Some(&client_a), "Client A, running");
    w.hub(wants(&running)).unwrap();
    assert_eq!(row(&w, &running).state, ThreadState::Running, "the place runs it");

    let outsiders = [
        ("open Hive", &open_hive),
        ("open worker", &open_worker),
        ("thread outside projects", &home),
        ("owner's assistant", &owner),
        ("other sealed compartment", &other_sealed),
        ("Maya's conversation", &maya),
    ];
    for (target, sealed) in [("live", &live), ("archived", &archived), ("running", &running)] {
        for (who, by) in outsiders {
            kept_from(&mut w, who, &World::agent(by), target, sealed, &[]);
        }
    }
}

/// The owner's conversation and a contact's are held from threads of work,
/// and a contact's conversation from another contact's: every command that
/// changes one reads as no thread, and none names the contact.
#[test]
fn the_assistants_conversations_read_as_missing_to_threads_held_from_them() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let Lines { owner, maya, noor } = lines(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let sealed = w.thread(Some(&client_a), "Client A plans");

    for (who, by) in [("open worker", &open_worker), ("thread outside projects", &home), ("sealed", &sealed)] {
        kept_from(&mut w, who, &World::agent(by), "owner's assistant", &owner, &[]);
        kept_from(&mut w, who, &World::agent(by), "Maya's conversation", &maya, &[]);
    }
    // A contact reaches neither another contact's conversation, the owner's,
    // nor the owner's work.
    for (target, kept) in [("Noor's conversation", &noor), ("owner's assistant", &owner), ("open worker", &open_worker), ("sealed", &sealed)] {
        kept_from(&mut w, "Maya's conversation", &World::agent(&maya), target, kept, &[]);
    }
}

/// The wall holds both ways: sealed work does not reach open work, another
/// compartment's work, or (from a straddler under it) its sealed parent.
#[test]
fn compartment_isolation_holds_in_every_direction() {
    let mut w = World::new();
    let Walls { client_a, client_c, launch, .. } = walls(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let other_sealed = w.thread(Some(&client_c), "Client C notes");
    let straddler = helper_of(&mut w, &sealed, Some(&launch), "Spring launch, from Client A");

    kept_from(&mut w, "sealed", &World::agent(&sealed), "open worker", &open_worker, &[]);
    kept_from(&mut w, "sealed A", &World::agent(&sealed), "sealed C", &other_sealed, &[]);
    kept_from(&mut w, "sealed C", &World::agent(&other_sealed), "sealed A", &sealed, &[]);
    kept_from(&mut w, "straddler", &World::agent(&straddler), "sealed parent", &sealed, &[]);
    kept_from(&mut w, "open worker", &World::agent(&open_worker), "straddler", &straddler, &[]);
}

/// A caller whose own row is gone is refused by `setting::guard`, as itself
/// not being there, before any reducer reads the thread it names: alike for
/// a sealed thread, an open one and a missing id. (The reducers' own
/// gone-caller checks, `run::actor_sees_thread`, stand behind it and are not
/// reached through `Store::apply`.) `thread.handoff`, `thread.compact` and
/// `thread.restore` refuse such a caller by its own id in `own_or_member`
/// only once the thread is found, out of this change.
#[test]
fn a_gone_caller_is_refused_by_the_setting_guard_before_any_reducer() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let open = w.thread(Some(&launch), "Print quotes");
    let gone: ThreadId = id(GONE_CALLER);
    let only: Vec<&str> =
        sweep().into_iter().map(|(what, _)| what).filter(|what| !matches!(*what, "thread.handoff" | "thread.compact" | "thread.restore")).collect();
    kept_from(&mut w, "gone caller", &World::agent(&gone), "sealed", &sealed, &only);
    kept_from(&mut w, "gone caller", &World::agent(&gone), "open", &open, &only);
}

/// A task's wake on an item the caller may not see, owed or closed, reads as
/// one on an item that is not there; no wake is set.
#[test]
fn a_wake_on_a_sealed_item_reads_as_missing() {
    let mut w = World::new();
    let Walls { client_a, client_c, launch, .. } = walls(&mut w);
    let Lines { owner, maya, .. } = lines(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let other_sealed = w.thread(Some(&client_c), "Client C notes");
    let outcome = w.outcome(&client_a, "Client A's audit");
    let (owed, _) = w.file(w.member(), item_under(&outcome, "Reconcile the ledger"));
    let (closed, _) = w.file(w.member(), item_under(&outcome, "Collect the receipts"));
    w.close(&closed, "collected");
    let ghost_item: ItemId = id(GHOST_ITEM);

    for (target, item) in [("owed", &owed), ("closed", &closed)] {
        for (who, by) in [("open worker", &open_worker), ("thread outside projects", &home), ("owner's assistant", &owner), ("other sealed compartment", &other_sealed)] {
            let what = format!("{who} -> {target} sealed item, wake.set");
            let before = wakes(&w).len();
            let refused = w.refused(World::agent(by), wake_for(item, SOMEDAY));
            let gone = w.refused(World::agent(by), wake_for(&ghost_item, SOMEDAY));
            hidden_as(RowKind::Item, &refused, item.as_str(), &gone, GHOST_ITEM, &what);
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
        // A contact's conversation sets no task's wake, and is told so
        // before anything is looked up: alike for any item.
        let refused = w.refused(World::agent(&maya), wake_for(item, SOMEDAY));
        let gone = w.refused(World::agent(&maya), wake_for(&ghost_item, SOMEDAY));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
        alike(&refused, item.as_str(), &gone, GHOST_ITEM, &format!("Maya -> {target} sealed item, wake.set"));
    }

    // From inside, an owed item's wake is set; a closed one is refused as
    // closed, never as missing.
    let inside = w.thread(Some(&client_a), "Client A plans");
    let set = w.ok(World::agent(&inside), wake_for(&owed, SOMEDAY));
    assert!(matches!(set.output, Output::Created { .. }), "{:?}", set.output);
    let refused = w.refused(World::agent(&inside), wake_for(&closed, SOMEDAY));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
}

/// A wake on what the caller may not see (a sealed thread or item, the
/// owner's or a contact's conversation), pending, fired or cancelled, or on
/// what is gone, reads as a wake that is not there; it is left as it was.
/// A contact's conversation is told the same of a task's wake.
#[test]
fn cancelling_a_wake_the_caller_may_not_see_reads_as_missing() {
    let mut w = World::new();
    let Walls { client_a, client_c, launch, .. } = walls(&mut w);
    let Lines { owner, maya, noor } = lines(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let other_sealed = w.thread(Some(&client_c), "Client C notes");
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let outcome = w.outcome(&client_a, "Client A's audit");
    let (sealed_item, _) = w.file(w.member(), item_under(&outcome, "Reconcile the ledger"));
    let open_outcome = w.outcome(&launch, "The launch");
    let (open_item, _) = w.file(w.member(), item_under(&open_outcome, "Print the flyers"));

    let set = |w: &mut World, make: Command| -> WakeId { made(&w.ok(w.member(), make)) };
    let fires_soon = w.now + A_MINUTE;
    let thread_fired = set(&mut w, wake_on(&sealed, fires_soon));
    let item_fired = set(&mut w, wake_for(&sealed_item, fires_soon));
    w.pass(2 * A_MINUTE);
    w.tick();
    assert_eq!(w.store.find::<Wake>(thread_fired.as_str()).unwrap().unwrap().state, WakeState::Fired);
    assert_eq!(w.store.find::<Wake>(item_fired.as_str()).unwrap().unwrap().state, WakeState::Fired);
    let thread_pending = set(&mut w, wake_on(&sealed, SOMEDAY));
    // A moment later: the very same wake again would be the pending one.
    let thread_cancelled = set(&mut w, wake_on(&sealed, SOMEDAY + 1));
    w.ok(w.member(), cancel(&thread_cancelled));
    let item_pending = set(&mut w, wake_for(&sealed_item, SOMEDAY));
    let item_cancelled = set(&mut w, wake_for(&sealed_item, SOMEDAY + 1));
    w.ok(w.member(), cancel(&item_cancelled));
    let owners = set(&mut w, wake_on(&owner, SOMEDAY));
    let mayas = set(&mut w, wake_on(&maya, SOMEDAY));
    let open_task = set(&mut w, wake_for(&open_item, SOMEDAY));
    // A wake on a thread since removed.
    let doomed = w.thread(Some(&launch), "Soon removed");
    let orphan = set(&mut w, wake_on(&doomed, SOMEDAY));
    w.ok(w.member(), command("thread.remove", json!({ "thread": doomed })));

    let ghost_wake: WakeId = id(GHOST_WAKE);
    let check = |w: &mut World, who: &str, by: &ThreadId, wake: &WakeId, what: &str| {
        let what = format!("{who} -> {what}, wake.cancel");
        let before = w.store.find::<Wake>(wake.as_str()).unwrap();
        let refused = w.refused(World::agent(by), cancel(wake));
        let gone = w.refused(World::agent(by), cancel(&ghost_wake));
        hidden_as(RowKind::Wake, &refused, wake.as_str(), &gone, GHOST_WAKE, &what);
        assert_eq!(w.store.find::<Wake>(wake.as_str()).unwrap(), before, "{what}: the wake changed");
    };
    let sealed_wakes = [
        ("pending wake on a sealed thread", &thread_pending),
        ("fired wake on a sealed thread", &thread_fired),
        ("cancelled wake on a sealed thread", &thread_cancelled),
        ("pending wake on a sealed item", &item_pending),
        ("fired wake on a sealed item", &item_fired),
        ("cancelled wake on a sealed item", &item_cancelled),
    ];
    for (who, by) in [("open worker", &open_worker), ("thread outside projects", &home), ("owner's assistant", &owner), ("other sealed compartment", &other_sealed), ("Maya", &maya)] {
        for (what, wake) in sealed_wakes {
            check(&mut w, who, by, wake, what);
        }
        check(&mut w, who, by, &orphan, "wake on a removed thread");
    }
    for (who, by) in [("open worker", &open_worker), ("sealed", &sealed), ("Noor", &noor)] {
        check(&mut w, who, by, &owners, "owner's assistant's wake");
        check(&mut w, who, by, &mayas, "Maya's conversation's wake");
    }
    // A contact's conversation is told a task's wake, even an open one, is
    // not there.
    check(&mut w, "Maya", &maya, &open_task, "open task's wake");

    // A contact's conversation cancels a wake on itself.
    let done = w.ok(World::agent(&maya), cancel(&mayas));
    assert_eq!(done.output, Output::Done, "Maya, her own conversation's wake");
    assert_eq!(w.store.find::<Wake>(mayas.as_str()).unwrap().unwrap().state, WakeState::Cancelled);

    // From inside, the sealed thread cancels its own wake.
    let done = w.ok(World::agent(&sealed), cancel(&thread_pending));
    assert_eq!(done.output, Output::Done);
    // And the sealed item's wake, as a thread that sees the item.
    let done = w.ok(World::agent(&sealed), cancel(&item_pending));
    assert_eq!(done.output, Output::Done);
}

/// An outcome of a sealed compartment the calling thread is outside reads,
/// linked or unlinked, as one that is not there.
#[test]
fn linking_to_a_sealed_outcome_reads_as_missing() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let sealed_outcome = w.outcome(&client_a, "Client A's audit");
    let ghost_outcome: OutcomeId = id(GHOST_OUTCOME);
    for on in [true, false] {
        let what = format!("open worker -> sealed outcome, thread.link on: {on}");
        let before = snapshot(&w, &open_worker);
        let link = |outcome: &OutcomeId| command("thread.link", json!({ "thread": open_worker, "outcome": outcome, "on": on }));
        let refused = w.refused(World::agent(&open_worker), link(&sealed_outcome));
        let gone = w.refused(World::agent(&open_worker), link(&ghost_outcome));
        hidden_as(RowKind::Outcome, &refused, sealed_outcome.as_str(), &gone, GHOST_OUTCOME, &what);
        assert_eq!(snapshot(&w, &open_worker), before, "{what}: the thread changed");
    }
    // Inside, a thread links itself to its project's outcome.
    w.ok(World::agent(&sealed), command("thread.link", json!({ "thread": sealed, "outcome": sealed_outcome, "on": true })));
    assert_eq!(row(&w, &sealed).outcomes, vec![sealed_outcome.clone()]);
    w.ok(World::agent(&sealed), command("thread.link", json!({ "thread": sealed, "outcome": sealed_outcome, "on": false })));
    assert!(row(&w, &sealed).outcomes.is_empty());
}

/// Threads that see one another (an open project's, or one compartment's)
/// change only a thread they answer for: a sibling worker is refused as not
/// allowed, never told the thread is not there, and nothing changes.
#[test]
fn a_thread_changes_only_a_thread_it_answers_for() {
    let mut w = World::new();
    let Walls { client_a, client_b, launch, .. } = walls(&mut w);
    let outcome = w.outcome(&launch, "The launch");
    let target = w.thread(Some(&launch), "Print quotes");
    let sibling = w.thread(Some(&launch), "Book the venue");
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let neighbour = w.thread(Some(&client_b), "Client B notes");

    let answers_for: Vec<(&str, MakeWith)> = vec![
        ("thread.archive", Box::new(|t| command("thread.archive", json!({ "thread": t })))),
        ("thread.rename", Box::new(|t| command("thread.rename", json!({ "thread": t, "title": "Mine now" })))),
        ("thread.pin", Box::new(|t| command("thread.pin", json!({ "thread": t, "on": true })))),
        ("thread.set_auto_settle", Box::new(|t| command("thread.set_auto_settle", json!({ "thread": t, "auto_settle": false })))),
        ("thread.snooze", Box::new(|t| command("thread.snooze", json!({ "thread": t, "until": SOMEDAY })))),
        ("thread.wait_helpers", Box::new(|t| command("thread.wait_helpers", json!({ "thread": t, "indefinite": true, "mode": "all" })))),
        ("thread.link", Box::new(move |t| command("thread.link", json!({ "thread": t, "outcome": outcome, "on": true })))),
        ("thread.move", Box::new(|t| command("thread.move", json!({ "thread": t, "project": null })))),
        ("thread.queued_move", Box::new(|t| command("thread.queued_move", json!({ "thread": t, "message": "msg_peek", "to": 0 })))),
        ("thread.interrupt", Box::new(|t| command("thread.interrupt", json!({ "thread": t })))),
        ("thread.set_target", Box::new(|t| command("thread.set_target", json!({ "thread": t, "target": null })))),
        ("thread.set_vm_network", Box::new(|t| command("thread.set_vm_network", json!({ "thread": t, "network": null })))),
        ("wake.set", Box::new(|t| wake_on(t, SOMEDAY))),
    ];
    for (who, by, kept) in [("sibling", &sibling, &target), ("same compartment", &neighbour, &sealed)] {
        for (what, make) in &answers_for {
            let what = format!("{who}, {what}");
            let (before, wakes_before) = (snapshot(&w, kept), wakes(&w).len());
            let refused = w.refused(World::agent(by), make(kept));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
            assert_eq!(snapshot(&w, kept), before, "{what}: the thread changed");
            assert_eq!(wakes(&w).len(), wakes_before, "{what}: a wake was set");
        }
        // An archived one is refused as not allowed too, never as archived.
        let project = row(&w, kept).project.expect("in a project");
        let archived = w.thread(Some(&project), "Archived");
        w.ok(w.member(), command("thread.archive", json!({ "thread": archived })));
        for (what, make) in [("thread.move", command("thread.move", json!({ "thread": archived, "project": null }))), ("thread.interrupt", command("thread.interrupt", json!({ "thread": archived })))] {
            let refused = w.refused(World::agent(by), make);
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}, archived, {what}: {refused:?}");
        }
    }

    // A wake on a thread it does not answer for is not its to cancel: not
    // allowed, never not there, and the wake stays pending.
    for (who, by, kept) in [("sibling", &sibling, &target), ("same compartment", &neighbour, &sealed)] {
        let wake: WakeId = made(&w.ok(w.member(), wake_on(kept, SOMEDAY)));
        let refused = w.refused(World::agent(by), cancel(&wake));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}, wake.cancel: {refused:?}");
        assert_eq!(w.store.find::<Wake>(wake.as_str()).unwrap().unwrap().state, WakeState::Pending, "{who}");
    }

    // A queued message: a thread cancels or edits one it sent; it cancels
    // another's only for a thread it answers for, and edits none of them.
    w.ok(World::agent(&sibling), says(&target, "From the sibling"));
    w.ok(w.member(), says(&target, "From the member"));
    let queued = |w: &World, text: &str| row(w, &target).queued.iter().find(|m| m.text == text).expect("queued").id.clone();
    let (mine, members) = (queued(&w, "From the sibling"), queued(&w, "From the member"));
    let refused = w.refused(World::agent(&sibling), command("thread.queued_cancel", json!({ "thread": target, "message": members })));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&sibling), command("thread.queued_edit", json!({ "thread": target, "message": members, "text": "Changed" })));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    w.ok(World::agent(&sibling), command("thread.queued_edit", json!({ "thread": target, "message": mine, "text": "From the sibling, edited" })));
    assert!(row(&w, &target).queued.iter().any(|m| m.id == mine && m.text == "From the sibling, edited"));
    w.ok(World::agent(&sibling), command("thread.queued_cancel", json!({ "thread": target, "message": mine })));
    assert!(row(&w, &target).queued.iter().all(|m| m.id != mine));
    // Its project's Hive cancels the member's.
    let hive = w.hive(&launch);
    w.ok(World::agent(&hive), command("thread.queued_cancel", json!({ "thread": target, "message": members })));
    assert!(row(&w, &target).queued.iter().all(|m| m.id != members));
}

/// The member, the hub (save settling it), the thread itself, the threads
/// that started it at any depth and its project's Hive change it as before.
#[test]
fn those_that_answer_for_a_thread_still_change_it() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let outcome = w.outcome(&launch, "The launch");
    let grandparent = w.thread(Some(&launch), "Plan the launch");
    let parent = helper_of(&mut w, &grandparent, Some(&launch), "Print run");
    let target = helper_of(&mut w, &parent, Some(&launch), "Print quotes");
    let hive = w.hive(&launch);
    // Sealed work: its own Hive and a helper's starter answer for it.
    let sealed_parent = w.thread(Some(&client_a), "Client A plans");
    let sealed_target = helper_of(&mut w, &sealed_parent, Some(&client_a), "Client A, the numbers");
    let sealed_hive = w.hive(&client_a);

    let callers = [
        ("member", w.member(), &target),
        ("hub", Actor::Hub, &target),
        ("itself", World::agent(&target), &target),
        ("parent", World::agent(&parent), &target),
        ("grandparent", World::agent(&grandparent), &target),
        ("own Hive", World::agent(&hive), &target),
        ("sealed parent", World::agent(&sealed_parent), &sealed_target),
        ("sealed Hive", World::agent(&sealed_hive), &sealed_target),
    ];
    for (who, by, to) in &callers {
        let pinned = w.ok(by.clone(), command("thread.pin", json!({ "thread": to, "on": true })));
        assert_eq!(pinned.output, Output::Done, "{who}, thread.pin");
        assert!(row(&w, to).pinned, "{who}");
        w.ok(by.clone(), command("thread.pin", json!({ "thread": to, "on": false })));
        w.ok(by.clone(), command("thread.snooze", json!({ "thread": to, "until": SOMEDAY })));
        assert_eq!(row(&w, to).snoozed_until, Some(SOMEDAY), "{who}");
        w.ok(by.clone(), command("thread.snooze", json!({ "thread": to, "until": null })));
        w.ok(by.clone(), command("thread.wait_helpers", json!({ "thread": to, "indefinite": true, "mode": "all" })));
        assert!(row(&w, to).helper_wait_indefinite, "{who}, thread.wait_helpers");
        w.ok(by.clone(), command("thread.wait_helpers", json!({ "thread": to, "clear": true })));
        assert!(!row(&w, to).helper_wait_indefinite, "{who}, thread.wait_helpers clear");
        let woken = w.ok(by.clone(), wake_on(to, SOMEDAY));
        assert!(matches!(woken.output, Output::Created { .. }), "{who}, wake.set: {:?}", woken.output);
        let wake: WakeId = made(&woken);
        assert_eq!(w.ok(by.clone(), cancel(&wake)).output, Output::Done, "{who}, wake.cancel");
        let interrupted = w.ok(by.clone(), command("thread.interrupt", json!({ "thread": to })));
        assert!(matches!(interrupted.output, Output::Skipped { .. }), "{who}, thread.interrupt: {:?}", interrupted.output);
        // A title the member gave is his: only a conflict, never a refusal
        // of who asks.
        match w.send(by.clone(), command("thread.rename", json!({ "thread": to, "title": format!("Renamed by {who}") }))) {
            Ok(_) | Err(Rejected::Conflict { .. }) => {}
            Err(other) => panic!("{who}, thread.rename: {other:?}"),
        }
        // A queued message reordered and taken off by one that answers for it.
        w.ok(w.member(), says(to, &format!("For {who}")));
        let message = row(&w, to).queued.iter().find(|m| m.text == format!("For {who}")).expect("queued").id.clone();
        w.ok(by.clone(), command("thread.queued_move", json!({ "thread": to, "message": message, "to": 0 })));
        w.ok(by.clone(), command("thread.queued_cancel", json!({ "thread": to, "message": message })));
        assert!(row(&w, to).queued.iter().all(|m| m.id != message), "{who}");
    }
    for (who, by) in [("member", w.member()), ("itself", World::agent(&target)), ("grandparent", World::agent(&grandparent)), ("own Hive", World::agent(&hive))] {
        w.ok(by.clone(), command("thread.link", json!({ "thread": target, "outcome": outcome, "on": true })));
        assert_eq!(row(&w, &target).outcomes, vec![outcome.clone()], "{who}");
        w.ok(by, command("thread.link", json!({ "thread": target, "outcome": outcome, "on": false })));
        assert!(row(&w, &target).outcomes.is_empty(), "{who}");
    }

    // The hub never settles a thread; the thread and the threads that
    // started it do.
    let refused = w.refused(Actor::Hub, command("thread.archive", json!({ "thread": target })));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let settled = w.ok(World::agent(&grandparent), command("thread.archive", json!({ "thread": target })));
    assert_eq!(settled.output, Output::Done);
    assert_eq!(row(&w, &target).state, ThreadState::Archived);
    let settled = w.ok(World::agent(&sealed_target), command("thread.archive", json!({ "thread": sealed_target })));
    assert_eq!(settled.output, Output::Done);
}

/// An outside caller changes no thread and cancels no wake: refused as not
/// allowed before any id it names is looked up, alike for a sealed thread and
/// a missing one. (A routine is refused all but `wake.set` by its own rules,
/// `routine::may_act`; its wakes are in
/// `a_routine_wakes_only_what_its_scope_reaches_and_no_held_conversation`.)
#[test]
fn only_the_member_the_hub_or_a_thread_changes_a_thread() {
    let mut w = World::new();
    let Walls { client_a, .. } = walls(&mut w);
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let wake: WakeId = made(&w.ok(w.member(), wake_on(&sealed, SOMEDAY)));
    let outside = Actor::Outside { name: "Zapier".into() };
    for (what, make) in sweep() {
        if matches!(what, "thread.handoff" | "thread.compact" | "thread.restore") {
            continue;
        }
        let before = snapshot(&w, &sealed);
        let refused = w.refused(outside.clone(), make(&sealed));
        let gone = w.refused(outside.clone(), make(&ghost()));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "outside, {what}: {refused:?}");
        alike(&refused, sealed.as_str(), &gone, GHOST_THREAD, &format!("outside, {what}"));
        assert_eq!(snapshot(&w, &sealed), before, "outside, {what}: the thread changed");
    }
    let refused = w.refused(outside.clone(), cancel(&wake));
    let gone = w.refused(outside, cancel(&id(GHOST_WAKE)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "outside, wake.cancel: {refused:?}");
    alike(&refused, wake.as_str(), &gone, GHOST_WAKE, "outside, wake.cancel");
    assert_eq!(w.store.find::<Wake>(wake.as_str()).unwrap().unwrap().state, WakeState::Pending);
}

/// A routine that runs now, of `scope`.
fn running_routine(w: &mut World, scope: Value, name: &str) -> RoutineId {
    let create = json!({
        "scope": scope,
        "name": name,
        "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    });
    let routine: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// An assistant routine of `owner` (a contact; `None` for the owner's own)
/// on the iMessage line, that runs now.
fn assistant_routine(w: &mut World, owner: Option<ContactId>, name: &str) -> RoutineId {
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner,
            line: "imessage".into(),
            when: RoutineWhen::Manual,
            text: "Send the plan".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// A routine sets a wake on what work of its scope reaches: an open
/// project's routine is told a sealed thread or item is not there, word for
/// word as a missing one, and sets a wake in its own project. No routine
/// reaches a conversation the assistant holds (the owner's, a contact's)
/// but a contact's routine, that contact's own; any other is told it is not
/// there (`#5942` R1 P2-1).
#[test]
fn a_routine_wakes_only_what_its_scope_reaches_and_no_held_conversation() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let Lines { owner, maya, noor } = lines(&mut w);
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let sealed_outcome = w.outcome(&client_a, "Client A's audit");
    let (sealed_item, _) = w.file(w.member(), item_under(&sealed_outcome, "Reconcile the ledger"));
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let open_outcome = w.outcome(&launch, "The launch");
    let (open_item, _) = w.file(w.member(), item_under(&open_outcome, "Print the flyers"));
    let ghost_item: ItemId = id(GHOST_ITEM);

    let open_routine = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": launch }), "Launch nightly") };
    let workspace_routine = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "workspace" }), "Workspace nightly") };
    let mayas_contact = row(&w, &maya).assistant.expect("tagged").contact_id;
    let mayas_routine = Actor::Routine { routine: assistant_routine(&mut w, Some(mayas_contact), "Maya's plan") };
    let owners_routine = Actor::Routine { routine: assistant_routine(&mut w, None, "My plan") };

    // Sealed work, from an open project's routine and a workspace routine.
    for (who, by) in [("open project's routine", &open_routine), ("workspace routine", &workspace_routine)] {
        let before = wakes(&w).len();
        let refused = w.refused(by.clone(), wake_on(&sealed, SOMEDAY));
        let gone = w.refused(by.clone(), wake_on(&ghost(), SOMEDAY));
        hidden_as(RowKind::Thread, &refused, sealed.as_str(), &gone, GHOST_THREAD, &format!("{who} -> sealed thread, wake.set"));
        let refused = w.refused(by.clone(), wake_for(&sealed_item, SOMEDAY));
        let gone = w.refused(by.clone(), wake_for(&ghost_item, SOMEDAY));
        hidden_as(RowKind::Item, &refused, sealed_item.as_str(), &gone, GHOST_ITEM, &format!("{who} -> sealed item, wake.set"));
        assert_eq!(wakes(&w).len(), before, "{who}: a wake was set");
    }

    // The assistant's conversations, from every routine but the contact's
    // own on her own conversation.
    for (who, by) in [("open project's routine", &open_routine), ("workspace routine", &workspace_routine), ("owner's routine", &owners_routine)] {
        for (target, kept) in [("owner's conversation", &owner), ("Maya's conversation", &maya)] {
            let what = format!("{who} -> {target}, wake.set");
            let before = wakes(&w).len();
            let refused = w.refused(by.clone(), wake_on(kept, SOMEDAY));
            let gone = w.refused(by.clone(), wake_on(&ghost(), SOMEDAY));
            hidden_as(RowKind::Thread, &refused, kept.as_str(), &gone, GHOST_THREAD, &what);
            assert!(!format!("{refused:?}").contains("Maya"), "{what}: names Maya: {refused:?}");
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
    }
    // Maya's routine reaches neither Noor's conversation nor the owner's,
    // refused alike with a missing one and in her own name only.
    for (target, kept) in [("Noor's conversation", &noor), ("owner's conversation", &owner)] {
        let what = format!("Maya's routine -> {target}, wake.set");
        let refused = w.refused(mayas_routine.clone(), wake_on(kept, SOMEDAY));
        let gone = w.refused(mayas_routine.clone(), wake_on(&ghost(), SOMEDAY));
        alike(&refused, kept.as_str(), &gone, GHOST_THREAD, &what);
        assert!(!format!("{refused:?}").contains("Noor"), "{what}: names Noor: {refused:?}");
    }

    // What its scope reaches, it wakes.
    for (what, make) in [("open thread", wake_on(&open_worker, SOMEDAY)), ("open item", wake_for(&open_item, SOMEDAY))] {
        let set = w.ok(open_routine.clone(), make);
        assert!(matches!(set.output, Output::Created { .. }), "open project's routine -> {what}: {:?}", set.output);
    }
    let set = w.ok(mayas_routine, wake_on(&maya, SOMEDAY));
    assert!(matches!(set.output, Output::Created { .. }), "Maya's routine -> Maya's conversation: {:?}", set.output);
}

/// A thread or a routine names no wake's id: the id it would be told is
/// taken would tell a wake kept from it from one that is not there. It is
/// refused whatever the id, before anything is looked up, and no wake is
/// set (`CHOSEN_ID_REFUSED`, as for every new row: #7197). A project's
/// routine is refused the id before what it may not see (as not there) and
/// what is outside its project (as elsewhere) are read: the same refusal
/// for a sealed, another project's and its own project's target, and for a
/// taken and a free wake id, so neither a wake nor a target is told apart
/// by the id. Without an id, its targets are refused in that order
/// (`a_project_routine_wakes_only_inside_its_own_project`). The member
/// still names one (`#5942` R1 P2-5, `#6795` Minor 7).
#[test]
fn a_thread_or_routine_names_no_wake_id() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let kept: WakeId = made(&w.ok(w.member(), wake_on(&sealed, SOMEDAY)));
    let worker = w.thread(Some(&launch), "Print quotes");
    let routine = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": launch }), "Launch nightly") };
    let named = |id: &str, thread: &ThreadId| {
        Command::WakeSet(WakeSet { id: Some(id.parse().unwrap()), target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(SOMEDAY), event: None })
    };
    for (who, by) in [("worker", World::agent(&worker)), ("routine", routine.clone())] {
        let before = wakes(&w).len();
        let taken = w.refused(by.clone(), named(kept.as_str(), &worker));
        let free = w.refused(by.clone(), named(GHOST_WAKE, &worker));
        assert!(matches!(&taken, Rejected::Invalid { reason } if reason == pill_record::CHOSEN_ID_REFUSED), "{who}: {taken:?}");
        alike(&taken, kept.as_str(), &free, GHOST_WAKE, &format!("{who}, wake.set with an id"));
        assert_eq!(wakes(&w).len(), before, "{who}: a wake was set");
    }

    // A project's routine, on what it may not see, what is elsewhere and
    // its own project's: the id is refused first, word for word the same
    // whatever wake id it names and whatever the target.
    let office = w.project("The office move");
    let theirs = w.thread(Some(&office), "Boxes");
    let first = w.refused(routine.clone(), named(GHOST_WAKE, &worker));
    assert!(matches!(&first, Rejected::Invalid { reason } if reason == pill_record::CHOSEN_ID_REFUSED), "routine -> own thread: {first:?}");
    for (wake, wake_id) in [("taken", kept.as_str()), ("free", GHOST_WAKE)] {
        for (target, thread) in [("sealed thread", &sealed), ("missing thread", &ghost()), ("another project's thread", &theirs), ("its own project's thread", &worker)] {
            let what = format!("routine -> {target}, wake.set with a {wake} id");
            let before = wakes(&w).len();
            let refused = w.refused(routine.clone(), named(wake_id, thread));
            assert_eq!(format!("{refused} | {refused:?}"), format!("{first} | {first:?}"), "{what}: the wake id or the target tells");
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
    }

    let set = w.ok(w.member(), named(GHOST_WAKE, &worker));
    assert_eq!(made::<WakeId>(&set).as_str(), GHOST_WAKE);
}

/// The owner's assistant and a thread outside projects manage any thread
/// they see (`run::may_manage_thread`): a project's worker, another thread
/// outside projects, a Hive. A Hive manages any thread of its own project,
/// and elsewhere only what it answers for: another project's thread or one
/// outside projects is refused as not allowed, never as not there. A sealed
/// thread stays not there to them (see
/// `a_sealed_thread_reads_as_missing_to_every_command_that_changes_it`), and
/// a contact's conversation to a Home thread or a Hive. The owner's
/// assistant sees his contacts' conversations (`assistant::held_filter`
/// gives the owner's own every one), so it manages them too, as on `main`.
#[test]
fn the_owners_assistant_home_and_a_hive_in_its_project_manage_what_they_see() {
    let mut w = World::new();
    let Walls { launch, .. } = walls(&mut w);
    let Lines { owner, maya, .. } = lines(&mut w);
    let own_hive = w.hive(&launch);
    let autumn = w.project("Autumn sale");
    let other_hive = w.hive(&autumn);
    let home = w.thread(None, "Setting up");
    let outcome = w.outcome(&launch, "The launch");

    for (who, by) in [("own project's Hive", &own_hive), ("owner's assistant", &owner), ("thread outside projects", &home)] {
        let by = World::agent(by);
        let target = w.thread(Some(&launch), &format!("Print quotes, for {who}"));
        // A discussion: no project's role keeps it in (a worker's role is
        // the project's, which no move takes out).
        let to_move = w.discussion(&launch, &format!("Moved out by {who}"));
        let to_settle = w.thread(Some(&launch), &format!("Settled by {who}"));
        let what = |c: &str| format!("{who}, {c}");
        w.ok(by.clone(), command("thread.pin", json!({ "thread": target, "on": true })));
        assert!(row(&w, &target).pinned, "{}", what("thread.pin"));
        w.ok(by.clone(), command("thread.snooze", json!({ "thread": target, "until": SOMEDAY })));
        assert_eq!(row(&w, &target).snoozed_until, Some(SOMEDAY), "{}", what("thread.snooze"));
        // A title the member gave is his: only a conflict, never a refusal
        // of who asks.
        match w.send(by.clone(), command("thread.rename", json!({ "thread": target, "title": format!("Renamed by {who}") }))) {
            Ok(_) | Err(Rejected::Conflict { .. }) => {}
            Err(other) => panic!("{}: {other:?}", what("thread.rename")),
        }
        w.ok(by.clone(), command("thread.link", json!({ "thread": target, "outcome": outcome, "on": true })));
        assert_eq!(row(&w, &target).outcomes, vec![outcome.clone()], "{}", what("thread.link"));
        w.ok(by.clone(), command("thread.link", json!({ "thread": target, "outcome": outcome, "on": false })));
        let wake: WakeId = made(&w.ok(by.clone(), wake_on(&target, SOMEDAY)));
        assert_eq!(w.ok(by.clone(), cancel(&wake)).output, Output::Done, "{}", what("wake.cancel"));
        let skipped = w.ok(by.clone(), command("thread.interrupt", json!({ "thread": target })));
        assert!(matches!(skipped.output, Output::Skipped { .. }), "{}: {:?}", what("thread.interrupt"), skipped.output);
        w.ok(w.member(), says(&target, &format!("For {who}")));
        w.ok(w.member(), says(&target, &format!("Also for {who}")));
        let message = row(&w, &target).queued.iter().find(|m| m.text == format!("For {who}")).expect("queued").id.clone();
        w.ok(by.clone(), command("thread.queued_move", json!({ "thread": target, "message": message, "to": 1 })));
        w.ok(by.clone(), command("thread.queued_cancel", json!({ "thread": target, "message": message })));
        assert!(row(&w, &target).queued.iter().all(|m| m.id != message), "{}", what("thread.queued_cancel"));
        if who == "own project's Hive" {
            // A project's thread, its Hive too, moves none out to Home,
            // where a thread outside projects manages any thread it sees
            // (#6930 Note 2): not allowed, and it stays.
            let refused = w.refused(by.clone(), command("thread.move", json!({ "thread": to_move, "project": null })));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{}: {refused:?}", what("thread.move"));
            assert_eq!(row(&w, &to_move).project, Some(launch.clone()), "{}", what("thread.move"));
        } else {
            w.ok(by.clone(), command("thread.move", json!({ "thread": to_move, "project": null })));
            assert_eq!(row(&w, &to_move).project, None, "{}", what("thread.move"));
        }
        w.ok(by.clone(), command("thread.archive", json!({ "thread": to_settle })));
        assert_eq!(row(&w, &to_settle).state, ThreadState::Archived, "{}", what("thread.archive"));
    }
    // Outside projects: the owner's assistant and a Home thread manage a
    // Hive, and each other's kind.
    let other_home = w.thread(None, "Tidying up");
    for (who, by, to) in [("owner's assistant", &owner, &other_hive), ("thread outside projects", &home, &other_hive), ("owner's assistant", &owner, &home), ("thread outside projects", &home, &other_home)] {
        let pinned = w.ok(World::agent(by), command("thread.pin", json!({ "thread": to, "on": true })));
        assert_eq!(pinned.output, Output::Done, "{who}");
        w.ok(World::agent(by), command("thread.pin", json!({ "thread": to, "on": false })));
    }

    // A Hive outside its own project, and a project's worker, manage only
    // what they answer for: another project's thread, its Hive or a thread
    // outside projects is not theirs, refused as not allowed and unchanged.
    let worker = w.thread(Some(&launch), "Book the venue");
    let other_worker = w.thread(Some(&autumn), "Price the stock");
    let launch_worker = w.thread(Some(&launch), "Print the posters");
    let refusals = [
        ("another project's Hive", &other_hive, "a thread of the project", &launch_worker),
        ("another project's Hive", &other_hive, "the project's Hive", &own_hive),
        ("Hive", &own_hive, "a thread outside projects", &home),
        ("Hive", &own_hive, "another project's worker", &other_worker),
        ("worker", &worker, "a thread outside projects", &home),
        ("worker", &worker, "another project's worker", &other_worker),
        ("worker", &worker, "another project's Hive", &other_hive),
    ];
    let commands: Vec<(&str, MakeWith)> = vec![
        ("thread.pin", Box::new(|t| command("thread.pin", json!({ "thread": t, "on": true })))),
        ("thread.set_auto_settle", Box::new(|t| command("thread.set_auto_settle", json!({ "thread": t, "auto_settle": false })))),
        ("thread.snooze", Box::new(|t| command("thread.snooze", json!({ "thread": t, "until": SOMEDAY })))),
        ("thread.interrupt", Box::new(|t| command("thread.interrupt", json!({ "thread": t })))),
        ("thread.archive", Box::new(|t| command("thread.archive", json!({ "thread": t })))),
        ("wake.set", Box::new(|t| wake_on(t, SOMEDAY))),
    ];
    for (who, by, to, target) in refusals {
        for (what, make) in &commands {
            let what = format!("{who} -> {to}, {what}");
            let (before, wakes_before) = (snapshot(&w, target), wakes(&w).len());
            let refused = w.refused(World::agent(by), make(target));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused:?}");
            assert_eq!(snapshot(&w, target), before, "{what}: the thread changed");
            assert_eq!(wakes(&w).len(), wakes_before, "{what}: a wake was set");
        }
    }
    // A Hive still manages a helper it started in another project.
    let helper = helper_of(&mut w, &other_hive, Some(&launch), "Autumn's ask of the launch");
    w.ok(World::agent(&other_hive), command("thread.pin", json!({ "thread": helper, "on": true })));
    assert!(row(&w, &helper).pinned, "another project's Hive -> its own helper");

    // A contact's conversation: not there to a Hive or a Home thread; the
    // owner's assistant, which sees it, manages it.
    for (who, by) in [("Hive", &own_hive), ("thread outside projects", &home)] {
        let refused = w.refused(World::agent(by), command("thread.pin", json!({ "thread": maya, "on": true })));
        let gone = w.refused(World::agent(by), command("thread.pin", json!({ "thread": ghost(), "on": true })));
        hidden_as(RowKind::Thread, &refused, maya.as_str(), &gone, GHOST_THREAD, &format!("{who} -> Maya's conversation, thread.pin"));
    }
    w.ok(World::agent(&owner), command("thread.pin", json!({ "thread": maya, "on": true })));
    assert!(row(&w, &maya).pinned, "owner's assistant -> Maya's conversation");
}

/// A thread of an open project handed down from a sealed root straddles the
/// wall: it sees no open work, so its own project's outcome and item read as
/// not there to it (as `sight::Viewer::sees_item` holds), and its sealed parent is
/// told it is not there (`#5942` R1 Minor 1, intended).
#[test]
fn a_straddler_reaches_no_open_work_and_its_sealed_parent_not_it() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let straddler = helper_of(&mut w, &sealed, Some(&launch), "Spring launch, from Client A");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the flyers"));
    let ghost_outcome: OutcomeId = id(GHOST_OUTCOME);
    let ghost_item: ItemId = id(GHOST_ITEM);

    for on in [true, false] {
        let what = format!("straddler -> its project's outcome, thread.link on: {on}");
        let link = |outcome: &OutcomeId| command("thread.link", json!({ "thread": straddler, "outcome": outcome, "on": on }));
        let refused = w.refused(World::agent(&straddler), link(&outcome));
        let gone = w.refused(World::agent(&straddler), link(&ghost_outcome));
        hidden_as(RowKind::Outcome, &refused, outcome.as_str(), &gone, GHOST_OUTCOME, &what);
    }
    let refused = w.refused(World::agent(&straddler), wake_for(&item, SOMEDAY));
    let gone = w.refused(World::agent(&straddler), wake_for(&ghost_item, SOMEDAY));
    hidden_as(RowKind::Item, &refused, item.as_str(), &gone, GHOST_ITEM, "straddler -> its project's item, wake.set");

    kept_from(&mut w, "sealed parent", &World::agent(&sealed), "its straddler", &straddler, &[]);
}

/// A wake on an item since removed reads, to a thread, as a wake that is not
/// there, whatever state it is in; it is left as it was (§4.1).
#[test]
fn a_wake_on_a_removed_item_reads_as_missing() {
    let dir = std::env::temp_dir().join(format!("pill-wake-removed-item-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the flyers"));
    let worker = w.thread(Some(&launch), "Print quotes");
    let hive = w.hive(&launch);
    let pending: WakeId = made(&w.ok(w.member(), wake_for(&item, SOMEDAY)));
    let cancelled: WakeId = made(&w.ok(w.member(), wake_for(&item, SOMEDAY)));
    w.ok(w.member(), cancel(&cancelled));
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_item WHERE id = ?", rusqlite::params![item.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Item>(item.as_str()).unwrap().is_none(), "the item is gone");

    let ghost_wake: WakeId = id(GHOST_WAKE);
    for (who, by) in [("worker", &worker), ("Hive", &hive)] {
        for (what, wake) in [("pending", &pending), ("cancelled", &cancelled)] {
            let what = format!("{who} -> {what} wake on a removed item, wake.cancel");
            let before = w.store.find::<Wake>(wake.as_str()).unwrap();
            let refused = w.refused(World::agent(by), cancel(wake));
            let gone = w.refused(World::agent(by), cancel(&ghost_wake));
            hidden_as(RowKind::Wake, &refused, wake.as_str(), &gone, GHOST_WAKE, &what);
            assert_eq!(w.store.find::<Wake>(wake.as_str()).unwrap(), before, "{what}: the wake changed");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A routine of `scope` in test, whose test run goes now: what it would do
/// is skipped, and nothing changes.
fn testing_routine(w: &mut World, scope: Value, name: &str) -> RoutineId {
    let create = json!({
        "scope": scope,
        "name": name,
        "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    });
    let routine: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: routine.clone() }));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    assert!(
        w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().running.is_some_and(|open| open.test),
        "{name}: a test run goes"
    );
    routine
}

/// An item a thread owes, under no outcome: outside projects when the
/// thread is.
fn owed_by(thread: &ThreadId, title: &str) -> ItemFile {
    ItemFile { outcome: None, thread: Some(thread.clone()), ..item_under(&id(GHOST_OUTCOME), title) }
}

/// Refused as acting outside the routine's own project.
fn elsewhere(refused: &Rejected, what: &str) {
    assert!(
        matches!(refused, Rejected::NotAllowed { reason } if reason == "a routine acts inside its own project"),
        "{what}: {refused:?}"
    );
}

/// A project's routine sets a wake only on its own project's threads and
/// items: another open project's, or one outside projects (Home), is
/// refused as elsewhere, in a run and in a test run alike. What it may not
/// see (a sealed thread or item, the owner's or a contact's conversation)
/// is not there before it is elsewhere, word for word as a missing id, in a
/// run and in a test run: no test run tells one from the other. A workspace
/// routine still wakes any open project's and Home's work it sees
/// (`#6795` Minor 7).
#[test]
fn a_project_routine_wakes_only_inside_its_own_project() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let Lines { owner, maya, .. } = lines(&mut w);
    let office = w.project("The office move");
    let sealed = w.thread(Some(&client_a), "Client A plans");
    let sealed_outcome = w.outcome(&client_a, "Client A's audit");
    let (sealed_item, _) = w.file(w.member(), item_under(&sealed_outcome, "Reconcile the ledger"));
    let mine = w.thread(Some(&launch), "Print quotes");
    let launch_outcome = w.outcome(&launch, "The launch");
    let (my_item, _) = w.file(w.member(), item_under(&launch_outcome, "Print the flyers"));
    let theirs = w.thread(Some(&office), "Boxes");
    let office_outcome = w.outcome(&office, "Moved in");
    let (their_item, _) = w.file(w.member(), item_under(&office_outcome, "Book the van"));
    let home = w.thread(None, "Setting up");
    let (home_item, _) = w.file(World::agent(&home), owed_by(&home, "Pick a desk"));
    assert_eq!(w.item(&home_item).project, None, "the Home item is outside projects");
    assert_eq!(row(&w, &home).project, None, "the Home thread is outside projects");
    let ghost_item: ItemId = id(GHOST_ITEM);

    let running = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": launch }), "Launch nightly") };
    let testing = Actor::Routine { routine: testing_routine(&mut w, json!({ "kind": "project", "project": launch }), "Launch nightly, in test") };

    for (run, by) in [("run", &running), ("test run", &testing)] {
        // Another open project's, and Home's: elsewhere, never set.
        for (target, make) in [
            ("another project's thread", wake_on(&theirs, SOMEDAY)),
            ("another project's item", wake_for(&their_item, SOMEDAY)),
            ("a Home thread", wake_on(&home, SOMEDAY)),
            ("a Home item", wake_for(&home_item, SOMEDAY)),
        ] {
            let what = format!("project routine's {run} -> {target}, wake.set");
            let before = wakes(&w).len();
            elsewhere(&w.refused(by.clone(), make), &what);
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
        // What it may not see: not there, before elsewhere.
        for (target, kept) in [("sealed thread", &sealed), ("owner's conversation", &owner), ("Maya's conversation", &maya)] {
            let what = format!("project routine's {run} -> {target}, wake.set");
            let before = wakes(&w).len();
            let refused = w.refused(by.clone(), wake_on(kept, SOMEDAY));
            let gone = w.refused(by.clone(), wake_on(&ghost(), SOMEDAY));
            hidden_as(RowKind::Thread, &refused, kept.as_str(), &gone, GHOST_THREAD, &what);
            assert!(!format!("{refused} {refused:?}").contains("Maya"), "{what}: names Maya: {refused:?}");
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
        let what = format!("project routine's {run} -> sealed item, wake.set");
        let before = wakes(&w).len();
        let refused = w.refused(by.clone(), wake_for(&sealed_item, SOMEDAY));
        let gone = w.refused(by.clone(), wake_for(&ghost_item, SOMEDAY));
        hidden_as(RowKind::Item, &refused, sealed_item.as_str(), &gone, GHOST_ITEM, &what);
        assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
    }

    // Its own project's: set in a run, skipped in a test run.
    for (target, make) in [("its thread", wake_on(&mine, SOMEDAY)), ("its item", wake_for(&my_item, SOMEDAY))] {
        let before = wakes(&w).len();
        let skipped = w.ok(testing.clone(), make.clone());
        assert!(matches!(skipped.output, Output::Skipped { .. }), "test run -> {target}: {:?}", skipped.output);
        assert_eq!(wakes(&w).len(), before, "test run -> {target}: a wake was set");
        let set = w.ok(running.clone(), make);
        assert!(matches!(set.output, Output::Created { .. }), "run -> {target}: {:?}", set.output);
        assert_eq!(wakes(&w).len(), before + 1, "run -> {target}: no wake was set");
    }

    // A workspace routine wakes any open project's and Home's work it sees,
    // and is still told sealed and held work is not there.
    let workspace = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "workspace" }), "Workspace nightly") };
    for (target, make) in [
        ("launch thread", wake_on(&mine, SOMEDAY)),
        ("launch item", wake_for(&my_item, SOMEDAY)),
        ("office thread", wake_on(&theirs, SOMEDAY)),
        ("office item", wake_for(&their_item, SOMEDAY)),
        ("Home thread", wake_on(&home, SOMEDAY)),
        ("Home item", wake_for(&home_item, SOMEDAY)),
    ] {
        let set = w.ok(workspace.clone(), make);
        assert!(matches!(set.output, Output::Created { .. }), "workspace routine -> {target}: {:?}", set.output);
    }
    for (target, kept) in [("sealed thread", &sealed), ("owner's conversation", &owner), ("Maya's conversation", &maya)] {
        let what = format!("workspace routine -> {target}, wake.set");
        let before = wakes(&w).len();
        let refused = w.refused(workspace.clone(), wake_on(kept, SOMEDAY));
        let gone = w.refused(workspace.clone(), wake_on(&ghost(), SOMEDAY));
        hidden_as(RowKind::Thread, &refused, kept.as_str(), &gone, GHOST_THREAD, &what);
        assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
    }
    let before = wakes(&w).len();
    let refused = w.refused(workspace.clone(), wake_for(&sealed_item, SOMEDAY));
    let gone = w.refused(workspace, wake_for(&ghost_item, SOMEDAY));
    hidden_as(RowKind::Item, &refused, sealed_item.as_str(), &gone, GHOST_ITEM, "workspace routine -> sealed item, wake.set");
    assert_eq!(wakes(&w).len(), before, "workspace routine -> sealed item: a wake was set");
}

/// A sealed project's routine sets a wake only in its own project: a
/// sibling project's thread or item, behind the same wall, is elsewhere;
/// an open project's and Home's work is not there to it, word for word as
/// a missing id; its own project's work it wakes (a test run skips it)
/// (`#6795` Minor 7).
#[test]
fn a_sealed_projects_routine_wakes_only_its_own_project() {
    let mut w = World::new();
    let Walls { client_a, client_b, launch, .. } = walls(&mut w);
    let mine = w.thread(Some(&client_a), "Client A plans");
    let a_outcome = w.outcome(&client_a, "Client A's audit");
    let (my_item, _) = w.file(w.member(), item_under(&a_outcome, "Reconcile the ledger"));
    let sibling = w.thread(Some(&client_b), "Client B plans");
    let b_outcome = w.outcome(&client_b, "Client B's audit");
    let (sibling_item, _) = w.file(w.member(), item_under(&b_outcome, "Check the invoices"));
    let open = w.thread(Some(&launch), "Print quotes");
    let open_outcome = w.outcome(&launch, "The launch");
    let (open_item, _) = w.file(w.member(), item_under(&open_outcome, "Print the flyers"));
    let home = w.thread(None, "Setting up");
    let (home_item, _) = w.file(World::agent(&home), owed_by(&home, "Pick a desk"));
    let ghost_item: ItemId = id(GHOST_ITEM);

    let running = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": client_a }), "Client A nightly") };
    let testing = Actor::Routine { routine: testing_routine(&mut w, json!({ "kind": "project", "project": client_a }), "Client A nightly, in test") };

    for (run, by) in [("run", &running), ("test run", &testing)] {
        // The sibling behind the same wall: elsewhere.
        for (target, make) in [("sibling's thread", wake_on(&sibling, SOMEDAY)), ("sibling's item", wake_for(&sibling_item, SOMEDAY))] {
            let what = format!("sealed routine's {run} -> {target}, wake.set");
            let before = wakes(&w).len();
            elsewhere(&w.refused(by.clone(), make), &what);
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
        // Outside the wall: not there.
        for (target, kept) in [("open project's thread", &open), ("Home thread", &home)] {
            let what = format!("sealed routine's {run} -> {target}, wake.set");
            let before = wakes(&w).len();
            let refused = w.refused(by.clone(), wake_on(kept, SOMEDAY));
            let gone = w.refused(by.clone(), wake_on(&ghost(), SOMEDAY));
            hidden_as(RowKind::Thread, &refused, kept.as_str(), &gone, GHOST_THREAD, &what);
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
        for (target, kept) in [("open project's item", &open_item), ("Home item", &home_item)] {
            let what = format!("sealed routine's {run} -> {target}, wake.set");
            let before = wakes(&w).len();
            let refused = w.refused(by.clone(), wake_for(kept, SOMEDAY));
            let gone = w.refused(by.clone(), wake_for(&ghost_item, SOMEDAY));
            hidden_as(RowKind::Item, &refused, kept.as_str(), &gone, GHOST_ITEM, &what);
            assert_eq!(wakes(&w).len(), before, "{what}: a wake was set");
        }
    }

    // Its own project's: skipped in a test run, set in a run.
    for (target, make) in [("its thread", wake_on(&mine, SOMEDAY)), ("its item", wake_for(&my_item, SOMEDAY))] {
        let before = wakes(&w).len();
        let skipped = w.ok(testing.clone(), make.clone());
        assert!(matches!(skipped.output, Output::Skipped { .. }), "sealed test run -> {target}: {:?}", skipped.output);
        assert_eq!(wakes(&w).len(), before, "sealed test run -> {target}: a wake was set");
        let set = w.ok(running.clone(), make);
        assert!(matches!(set.output, Output::Created { .. }), "sealed run -> {target}: {:?}", set.output);
        assert_eq!(wakes(&w).len(), before + 1, "sealed run -> {target}: no wake was set");
    }
}
