//! An ask raised in a conversation the owner's assistant holds from a
//! thread (his assistant thread, a helper of it outside projects, or an
//! ask it filed under a project through an item) is no ask to that thread
//! when named by its id, exactly as a ghost is (`setting::Viewer::ask_seen`):
//!
//! - `thread.create { ask }` (#9052 L1): a Home thread or a project's
//!   worker starting a work thread for such an ask is refused as no ask,
//!   word for word as for a ghost, and no thread is made (so none is bound
//!   to it and settled by its answer);
//! - `project.set_check_in_ledger { pending_asks }` (#9052 L2): a Hive
//!   tracking such an ask, its own project's included, is refused as no
//!   ask, word for word as for a ghost (alone, or behind an ask it does
//!   see), and the ledger is left as it was.
//!
//! Still allowed: a thread's own ask, an open project's worker's ask, the
//! member naming any ask; a Hive tracking its own project's ask. A seen ask
//! of another project is still refused as not this project's.
//!
//! `itm_01M9NG964TG1PTQ37004PKRTB8` (`#9052` L1/L2).
//!
//! Run with `cargo test -p pill-record --test ask_flows held_ask_oracles::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const SENDBLUE: &str = "dev.pill.sendblue";

fn ghost() -> AskId {
    GHOST_ASK.parse().expect("a well-formed id")
}

/// The member's iMessage line with his assistant on it: his assistant
/// thread, outside every project.
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    }))
    .unwrap();
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(SENDBLUE.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    w.ok(w.member(), Command::ChannelAdd(line));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread")
}

/// A helper of `root` outside every project, started by the member.
fn helper_of(w: &mut World, root: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    create.origin = Some(ThreadOrigin::Thread { thread: root.clone() });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// An open ask `by` raises, on `item` when one is named.
fn raise(w: &mut World, by: &ThreadId, item: Option<&ItemId>, title: &str) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    made(&w.ok(
        World::agent(by),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: item.cloned(),
            thread: Some(by.clone()),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

/// The row a refusal names, when it is one about nothing.
fn nothing(refused: &Rejected) -> RowRef {
    match refused {
        Rejected::NotFound { row } => row.clone(),
        other => panic!("refused as {other:?}, not as nothing"),
    }
}

/// A refusal of an ask held from the caller and one of a ghost read the
/// same, word for word, once each names the id it was given.
fn read_alike(kept: &Rejected, kept_id: &str, missing: &Rejected, what: &str) {
    let (kept_row, missing_row) = (nothing(kept), nothing(missing));
    assert_eq!(kept_row.kind, RowKind::Ask, "{what}: refused as another kind of row");
    assert_eq!(missing_row.kind, RowKind::Ask, "{what}");
    assert_eq!(kept_row.id, kept_id, "{what}: the refusal names another row than the one given");
    assert_eq!(missing_row.id, GHOST_ASK, "{what}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST_ASK, "<id>"),
        "{what}: a held ask and a ghost read apart"
    );
}

fn starting(ask: &AskId) -> Command {
    let mut create = new_thread(None, "Follow the ask");
    create.ask = Some(ask.clone());
    Command::ThreadCreate(create)
}

fn tracking(asks: &[&AskId]) -> Command {
    Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
        pending_asks: Some(asks.iter().map(|ask| CheckInPendingAskInput { ask: (*ask).clone(), note: "waits on it".into(), recorded_at: () }).collect()),
        ..Default::default()
    })
}

fn tracking_for(project: &ProjectId, asks: &[&AskId]) -> Command {
    let Command::ProjectSetCheckInLedger(mut set) = tracking(asks) else { unreachable!() };
    set.project = Some(project.clone());
    Command::ProjectSetCheckInLedger(set)
}

fn thread_count(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

struct Story {
    w: World,
    launch: ProjectId,
    hive: ThreadId,
    worker: ThreadId,
    home: ThreadId,
    owners: ThreadId,
    /// Asks held from every thread of work: the owner's assistant's own
    /// (outside projects), its helper's (outside projects), and one it
    /// filed under the project through the project's item.
    held: Vec<(&'static str, AskId)>,
}

fn story() -> Story {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let (item, _) = w.file(World::agent(&hive), item_under(&outcome, "Print the kit"));
    let owners = owners_assistant(&mut w);
    let helper = helper_of(&mut w, &owners, "Dinner research");
    let owners_ask = raise(&mut w, &owners, None, "Book the private dinner?");
    let helpers_ask = raise(&mut w, &helper, None, "Which restaurant?");
    let filed = raise(&mut w, &owners, Some(&item), "Print the menus too?");
    assert_eq!(w.ask(&owners_ask).project, None);
    assert_eq!(w.ask(&helpers_ask).project, None);
    assert_eq!(w.ask(&filed).project.as_ref(), Some(&launch), "filed under the project");
    let held = vec![("the owner's assistant's ask", owners_ask), ("its helper's ask", helpers_ask), ("its ask filed under the project", filed)];
    Story { w, launch, hive, worker, home, owners, held }
}

/// #9052 L1: a Home thread and a project's worker naming a held ask in
/// `thread.create` are refused as for a ghost, and nothing is made.
#[test]
fn thread_create_reads_a_held_ask_as_a_ghost() {
    let Story { mut w, worker, home, held, .. } = story();
    for (who, by) in [("a Home thread", &home), ("the project's worker", &worker)] {
        let before = thread_count(&w);
        let gone = w.refused(World::agent(by), starting(&ghost()));
        for (what, ask) in &held {
            let kept = w.refused(World::agent(by), starting(ask));
            read_alike(&kept, ask.as_str(), &gone, &format!("{who}: {what}"));
        }
        assert_eq!(thread_count(&w), before, "{who}: no thread is made for a held ask");
        assert!(
            w.store.all::<Thread>().unwrap().iter().all(|t| t.ask.as_ref().is_none_or(|a| held.iter().all(|(_, h)| h != a))),
            "{who}: no thread is bound to a held ask"
        );
    }
}

/// Positive controls for L1: a thread's own ask, an open worker's ask from
/// another thread, and any ask by the member still start a thread for it.
#[test]
fn thread_create_still_follows_an_ask_it_sees() {
    let Story { mut w, hive, worker, home, owners, held, .. } = story();
    let own = raise(&mut w, &home, None, "Which desk?");
    let made_for = |w: &mut World, by: Actor, ask: &AskId| -> ThreadId {
        let thread: ThreadId = made(&w.ok(by, starting(ask)));
        assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().ask.as_ref(), Some(ask));
        thread
    };
    made_for(&mut w, World::agent(&home), &own);
    let workers = raise(&mut w, &worker, None, "Which printer?");
    made_for(&mut w, World::agent(&home), &workers);
    let hives = raise(&mut w, &hive, None, "May we print?");
    made_for(&mut w, World::agent(&worker), &hives);
    // The owner's assistant names its own; the member names every ask.
    let (_, owners_ask) = &held[0];
    made_for(&mut w, World::agent(&owners), owners_ask);
    for (_, ask) in &held {
        let me = w.member();
        made_for(&mut w, me, ask);
    }
}

/// #9052 L2: a Hive tracking a held ask, its own project's included, is
/// refused as for a ghost, alone or behind an ask it sees, and the ledger
/// is left as it was.
#[test]
fn check_in_ledger_reads_a_held_ask_as_a_ghost() {
    let Story { mut w, launch, hive, held, .. } = story();
    let ours = raise(&mut w, &hive, None, "May we print?");
    let ledger = |w: &World| w.store.find::<Project>(launch.as_str()).unwrap().unwrap().check_in_ledger.pending_asks.clone();
    w.ok(World::agent(&hive), tracking(&[&ours]));
    let before = ledger(&w);
    assert_eq!(before.len(), 1);
    let gone = w.refused(World::agent(&hive), tracking(&[&ghost()]));
    let gone_behind = w.refused(World::agent(&hive), tracking(&[&ours, &ghost()]));
    for (what, ask) in &held {
        let kept = w.refused(World::agent(&hive), tracking(&[ask]));
        read_alike(&kept, ask.as_str(), &gone, &format!("Hive: {what}"));
        let kept_behind = w.refused(World::agent(&hive), tracking(&[&ours, ask]));
        read_alike(&kept_behind, ask.as_str(), &gone_behind, &format!("Hive: a seen ask, then {what}"));
        assert_eq!(ledger(&w), before, "Hive: {what}: the ledger is left as it was");
    }
}

/// Positive controls for L2: a Hive tracks its own project's asks; a seen
/// ask of another project is still not this project's; the member tracks
/// any of the project's asks, and a ghost is no ask for him either.
#[test]
fn check_in_ledger_still_tracks_what_hive_sees() {
    let Story { mut w, launch, hive, worker, held, .. } = story();
    let ours = raise(&mut w, &hive, None, "May we print?");
    let workers = raise(&mut w, &worker, None, "Which printer?");
    w.ok(World::agent(&hive), tracking(&[&ours, &workers]));

    let autumn = w.project("Autumn fair");
    let autumn_worker = w.thread(Some(&autumn), "Stalls");
    let elsewhere = raise(&mut w, &autumn_worker, None, "Which orchard?");
    assert_eq!(w.ask(&elsewhere).project.as_ref(), Some(&autumn));
    let refused = w.refused(World::agent(&hive), tracking(&[&elsewhere]));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");

    let (_, filed) = &held[2];
    let me = w.member();
    w.ok(me.clone(), tracking_for(&launch, &[filed]));
    let pending = w.store.find::<Project>(launch.as_str()).unwrap().unwrap().check_in_ledger.pending_asks;
    assert_eq!(pending.iter().map(|p| &p.ask).collect::<Vec<_>>(), [filed]);
    let gone = w.refused(me, tracking_for(&launch, &[&ghost()]));
    assert_eq!(nothing(&gone), RowRef::new(RowKind::Ask, GHOST_ASK));
}
