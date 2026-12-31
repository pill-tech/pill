//! Assistant main threads and a place's `at_once`: the owner's assistant
//! thread and a contact's own conversation never wait for a full place, nor
//! take any of its room; their helpers, routine runs, former assistant
//! threads and every other thread still do. A parent is told of its helpers
//! that wait in the queue (`queued_helpers`), and is never woken for it.
//!
//! Run with `cargo test -p pill-record --test assistant assistant_place_cap::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::is_assistant_main_thread;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

fn plugin(id: &str, name: &str, addresses: &[&str]) -> PluginInstall {
    PluginInstall {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", id.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{id}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::Groups,
            addresses: addresses.iter().map(|k| (*k).to_owned()).collect(),
            voices: false,
            ..PluginOffers::default()
        },
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// A workspace with the owner's iMessage assistant line and one place that
/// runs one thread at once.
struct Setup {
    w: World,
    place: PlaceId,
}

fn setup() -> Setup {
    let mut w = assistant_world();
    let place = w.place("The Mac", 1);
    Setup { w, place }
}

/// A workspace with the owner's iMessage assistant line, and no place yet.
fn assistant_world() -> World {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(plugin(SENDBLUE, "iMessage", &["phone", "email", "group_id"]))).unwrap();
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
    w
}

/// A paired machine, and the place the hub made for it, running `at_once`.
fn paired(w: &mut World, name: &str, key: &str, at_once: u32) -> (NodeId, PlaceId) {
    let node: NodeId = made(&w.ok(
        w.member(),
        Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) }),
    ));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&node)).expect("its place").id;
    update_place(w, &place, Some(at_once), None);
    (node, place)
}

fn update_place(w: &mut World, place: &PlaceId, at_once: Option<u32>, state: Option<PlaceState>) {
    w.ok(
        w.member(),
        Command::PlaceUpdate(PlaceUpdate {
            region: None,
            place: place.clone(),
            name: None,
            kind: None,
            at_once,
            when_full: None,
            state,
            keeps_idle: None,
            updates: None,
            clear_keeps_idle: false,
        }),
    );
}

fn mine_of(w: &mut World) -> ThreadId {
    w.ok(Actor::Hub, received("imessage", at("phone", OWNER_PHONE), "hi"));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap()
}

fn line(on: bool) -> Command {
    Command::ChannelUpdate(ChannelUpdate { channel: "imessage".into(), settings: None, secrets: None, place: None, clear_place: false, assistant: Some(on), own_address: None, member_address: None, setting_up: None, plugin: None })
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

fn helper_create(project: Option<&ProjectId>, parent: &ThreadId, title: &str) -> Command {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    Command::ThreadCreate(create)
}

fn received(line: &str, from: ChannelAddress, text: &str) -> Command {
    Command::HubChannelReceived(ChannelReceived::text(line, from, text, 1))
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn ends(thread: &ThreadId) -> Command {
    Command::HubTurnEnded(OnThread { thread: thread.clone() })
}

fn helper_of(parent: &ThreadId, title: &str) -> Command {
    Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: title.into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn owners_assistant(s: &mut Setup) -> ThreadId {
    s.w.ok(Actor::Hub, received("imessage", at("phone", OWNER_PHONE), "hi"));
    s.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap()
}

/// A contact on iMessage at `phone`, approved with `tier`, running at the
/// one place; and their conversation.
fn contact(s: &mut Setup, name: &str, phone: &str, tier: Tier) -> (ContactId, ThreadId) {
    let at = RunsAt::Place(s.place.clone());
    contact_at(s, name, phone, tier, at)
}

/// [`contact`], running at `runs_at`.
fn contact_at(s: &mut Setup, name: &str, phone: &str, tier: Tier, runs_at: RunsAt) -> (ContactId, ThreadId) {
    s.w.ok(Actor::Hub, received("imessage", at("phone", phone), &format!("hi it's {name}")));
    let request = s.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == phone).unwrap().id;
    let contact: ContactId = made(&s.w.ok(
        s.w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(tier),
            runs_at: Some(runs_at),
            name: Some(name.into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let thread = s
        .w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact))
        .expect("their conversation")
        .id;
    (contact, thread)
}

/// A regular Home thread that runs now, taking the place's one room.
fn busy(s: &mut Setup, title: &str) -> ThreadId {
    let t = s.w.thread(None, title);
    assert_eq!(s.w.hub(wants(&t)).unwrap().output, Output::Started, "{title} takes the room");
    t
}

fn queued_for_the_place(output: &Output, place: &PlaceId) -> bool {
    matches!(output, Output::Queued { waits_for: Capacity::Place { place: p }, .. } if p == place)
}

/// The helper a queued `helper_wanted` wrote.
fn queued_helper(output: &Output) -> ThreadId {
    match output {
        Output::Queued { who: Runner::Thread { thread }, .. } => thread.clone(),
        other => panic!("not queued: {other:?}"),
    }
}

fn set_place_state(s: &mut Setup, state: PlaceState) {
    s.w.ok(
        s.w.member(),
        Command::PlaceUpdate(PlaceUpdate {
            region: None,
            place: s.place.clone(),
            name: None,
            kind: None,
            at_once: None,
            when_full: None,
            state: Some(state),
            keeps_idle: None,
            updates: None,
            clear_keeps_idle: false,
        }),
    );
}

// ------------------------------------------------------------ the owner's

/// The place runs one at once and one runs: the owner's assistant thread
/// still starts there, and takes none of its room: a regular thread starts
/// once the busy one ends, and the one after it waits.
#[test]
fn the_owners_assistant_starts_past_a_full_place_and_takes_none_of_its_room() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);
    let going = busy(&mut s, "Already going");

    assert_eq!(s.w.hub(wants(&mine)).unwrap().output, Output::Started, "never queued behind the place");
    let his = row(&s.w, &mine);
    assert_eq!((his.state, his.place.as_ref()), (ThreadState::Running, Some(&s.place)));

    // Its room is the place's one: his assistant does not count.
    s.w.hub(ends(&going)).unwrap();
    let next = s.w.thread(None, "Next");
    assert_eq!(s.w.hub(wants(&next)).unwrap().output, Output::Started, "his running assistant takes no room");
    let after = s.w.thread(None, "After");
    let waits = s.w.hub(wants(&after)).unwrap().output;
    assert!(queued_for_the_place(&waits, &s.place), "the cap still holds for the rest: {waits:?}");
    assert_eq!(row(&s.w, &after).state, ThreadState::Queued);
    assert_eq!(row(&s.w, &mine).state, ThreadState::Running);
}

/// A helper of the owner's assistant (tagged his, as `contain_helper`
/// does) is not exempt: it waits for the full place, and its parent is told
/// where it stands and why, without being woken for it.
#[test]
fn a_helper_of_the_owners_assistant_waits_for_the_place_and_its_parent_can_say_why() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);
    let _going = busy(&mut s, "Already going");
    assert_eq!(s.w.hub(wants(&mine)).unwrap().output, Output::Started);
    assert!(s.w.store.queued_helpers(&mine).unwrap().is_empty(), "none queued: nothing to say");

    s.w.pass(1_000);
    let output = s.w.hub(helper_of(&mine, "Look up the bill")).unwrap().output;
    assert!(queued_for_the_place(&output, &s.place), "{output:?}");
    let helper = queued_helper(&output);
    let its = row(&s.w, &helper);
    assert_eq!(its.state, ThreadState::Queued);
    assert_eq!(its.parent.as_ref().map(|p| (&p.thread, p.parent_as)), Some((&mine, ParentAs::Helper)));
    assert!(!is_assistant_main_thread(&its, Some(&mine)), "a helper of his is never a main thread");

    let told = s.w.store.queued_helpers(&mine).unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    let one = &told[0];
    assert_eq!((&one.thread, one.title.as_str()), (&helper, "Look up the bill"));
    assert_eq!(one.waits_for, Capacity::Place { place: s.place.clone() });
    assert_eq!((one.position, one.total), (1, 1));
    assert!(one.why.as_deref().is_some_and(|why| why.contains("runs 1 at once")), "{:?}", one.why);

    // A second, later: second in line for the same room, oldest first.
    s.w.pass(1_000);
    let second = queued_helper(&s.w.hub(helper_of(&mine, "Check the calendar")).unwrap().output);
    let told = s.w.store.queued_helpers(&mine).unwrap();
    let order: Vec<(&ThreadId, usize, usize)> = told.iter().map(|h| (&h.thread, h.position, h.total)).collect();
    assert_eq!(order, vec![(&helper, 1, 2), (&second, 2, 2)]);
    assert!(told[0].entered_at < told[1].entered_at);
}

/// A helper that queues never wakes its parent at rest: no message is put
/// in its queue and no turn is started or wanted for it.
#[test]
fn a_helper_that_queues_never_wakes_its_idle_parent() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);
    assert_eq!(s.w.hub(wants(&mine)).unwrap().output, Output::Started);
    s.w.hub(ends(&mine)).unwrap();
    let _going = busy(&mut s, "Already going");
    let before = row(&s.w, &mine);
    assert_ne!(before.state, ThreadState::Running, "the premise: his assistant is at rest");

    let applied = s.w.hub(helper_of(&mine, "Look up the bill")).unwrap();
    let helper = queued_helper(&applied.output);
    let after = row(&s.w, &mine);
    assert_eq!(after.state, before.state, "the parent stays at rest");
    assert_eq!(after.queued.len(), before.queued.len(), "nothing is queued for the parent");
    for kind in [EventKind::TurnStarted, EventKind::ThreadMessageQueued, EventKind::QueueEntered] {
        assert!(
            events_of(&applied.events, kind).iter().all(|e| e.row.id != mine.as_str()),
            "no {kind:?} for the parent: {:?}",
            applied.events
        );
    }
    assert_eq!(s.w.store.queued_helpers(&mine).unwrap().iter().map(|h| &h.thread).collect::<Vec<_>>(), vec![&helper]);
}

// -------------------------------------------------------------- contacts

/// A contact's own conversation is a main thread: it starts at the full
/// place they are pinned to. Their helper is not: it waits.
#[test]
fn a_contacts_conversation_starts_past_a_full_place_and_their_helper_waits() {
    let mut s = setup();
    let (_maya, hers) = contact(&mut s, "Maya", "+15550111", Tier::Trusted);
    let _going = busy(&mut s, "Already going");

    assert_eq!(s.w.hub(wants(&hers)).unwrap().output, Output::Started, "never queued behind the place");
    assert_eq!(row(&s.w, &hers).state, ThreadState::Running);

    let output = s.w.hub(helper_of(&hers, "Find the venue")).unwrap().output;
    assert!(queued_for_the_place(&output, &s.place), "{output:?}");
    let helper = queued_helper(&output);
    let its = row(&s.w, &helper);
    assert!(its.contact_conversation(), "the premise: tagged theirs, as their conversation is");
    assert_eq!(its.state, ThreadState::Queued);
    assert_eq!(s.w.store.queued_helpers(&hers).unwrap().len(), 1);
}

/// A read-only contact's conversation is exempt as well, in the Isolated
/// VM of the full place's machine: they run nowhere else on it.
#[test]
fn a_read_only_contacts_conversation_starts_past_a_full_place() {
    let mut s = setup();
    let vm = s.w.isolated_vm();
    let RunsAt::Vm(node) = &vm else { unreachable!() };
    s.place = s.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("its place").id;
    let place = s.place.clone();
    update_place(&mut s.w, &place, Some(1), None);
    let (_ali, his) = contact_at(&mut s, "Ali", "+15550112", Tier::ReadOnly, vm);
    assert_eq!(row(&s.w, &his).place.as_ref(), Some(&place), "the premise: at the full place");
    let _going = busy(&mut s, "Already going");
    assert_eq!(s.w.hub(wants(&his)).unwrap().output, Output::Started);
}

// -------------------------------------------------------- never exempt

/// A run of the owner's routine waits for the full place like any thread.
#[test]
fn a_routine_run_waits_for_the_place() {
    let mut s = setup();
    let _mine = owners_assistant(&mut s);
    let routine: RoutineId = made(&s.w.ok(
        s.w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: "Bill reminder".into(),
            owner: None,
            line: "imessage".into(),
            when: RoutineWhen::Manual,
            text: "Remind me to pay the bill".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    s.w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let run: ThreadId = made(&s.w.ok(Actor::Routine { routine }, Command::ThreadCreate(new_thread(None, "Bill reminder"))));
    assert!(matches!(row(&s.w, &run).origin, ThreadOrigin::Routine { .. }), "the premise: a routine's run");
    let _going = busy(&mut s, "Already going");
    let output = s.w.hub(wants(&run)).unwrap().output;
    assert!(queued_for_the_place(&output, &s.place), "{output:?}");
}

/// The rule itself, over each kind of thread: only the owner's assistant
/// thread now, and a contact's own conversation a channel opened outside
/// any project, are main threads.
#[test]
fn only_the_owners_assistant_now_and_a_contacts_own_conversation_are_main_threads() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);
    let (_maya, hers) = contact(&mut s, "Maya", "+15550111", Tier::Trusted);
    let home = s.w.thread(None, "Home work");
    let project = s.w.project("Ops");
    let worker = s.w.thread(Some(&project), "deploy");
    let owners = Some(&mine);

    let his = row(&s.w, &mine);
    assert!(is_assistant_main_thread(&his, owners), "his assistant thread now");
    assert!(!is_assistant_main_thread(&his, None), "one he no longer has as his assistant");
    let other: ThreadId = home.clone();
    assert!(!is_assistant_main_thread(&his, Some(&other)), "a former assistant thread of his");

    let theirs = row(&s.w, &hers);
    assert!(is_assistant_main_thread(&theirs, owners), "a contact's own conversation");
    assert!(is_assistant_main_thread(&theirs, None));

    assert!(!is_assistant_main_thread(&row(&s.w, &home), owners), "a Home thread of work");
    assert!(!is_assistant_main_thread(&row(&s.w, &worker), owners), "a project's thread");

    // His assistant thread as someone's helper is never one.
    let mut helper = his.clone();
    helper.parent = Some(ThreadParent { thread: home.clone(), parent_as: ParentAs::Helper });
    assert!(!is_assistant_main_thread(&helper, owners));
    // Handed off to it is still his assistant.
    let mut handed = his.clone();
    handed.parent = Some(ThreadParent { thread: home.clone(), parent_as: ParentAs::Handoff });
    assert!(is_assistant_main_thread(&handed, owners));

    // A contact's thread that is a helper, a handoff, in a project, a
    // routine's run, a hidden hub thread, not a channel's, or blocked is
    // never one.
    let not = |change: &dyn Fn(&mut Thread)| {
        let mut t = theirs.clone();
        change(&mut t);
        !is_assistant_main_thread(&t, owners)
    };
    assert!(not(&|t| t.parent = Some(ThreadParent { thread: hers.clone(), parent_as: ParentAs::Helper })));
    assert!(not(&|t| t.parent = Some(ThreadParent { thread: hers.clone(), parent_as: ParentAs::Handoff })));
    assert!(not(&|t| t.project = Some(project.clone())));
    assert!(not(&|t| t.origin = ThreadOrigin::Routine { routine: RoutineId::parse("rtn_01JD0000000000000000000001").unwrap(), listed: false }));
    assert!(not(&|t| t.origin = ThreadOrigin::Hub { why: "check-in".into(), hidden: true, scope: None }));
    assert!(not(&|t| t.origin = ThreadOrigin::Thread { thread: hers.clone() }));
    assert!(not(&|t| {
        if let Some(tag) = t.assistant.as_mut() {
            tag.contact_tier = Tier::Blocked;
        }
    }));
    assert!(not(&|t| {
        if let Some(tag) = t.assistant.as_mut() {
            tag.contact_tier = Tier::Owner;
        }
    }));
    // His own thread made in a routine's run or as a hidden hub thread is
    // never one, even named his assistant.
    let mut routine = his.clone();
    routine.origin = ThreadOrigin::Routine { routine: RoutineId::parse("rtn_01JD0000000000000000000001").unwrap(), listed: true };
    assert!(!is_assistant_main_thread(&routine, owners));
}

// ---------------------------------------------------------- real gates

/// Exempt from the place's room is not exempt from its being off, nor from
/// the hub being paused.
#[test]
fn the_owners_assistant_still_waits_while_its_place_is_off_or_the_hub_paused() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);

    set_place_state(&mut s, PlaceState::Off);
    let output = s.w.hub(wants(&mine)).unwrap().output;
    assert_ne!(output, Output::Started, "an off place runs nothing: {output:?}");
    assert_ne!(row(&s.w, &mine).state, ThreadState::Running);
    set_place_state(&mut s, PlaceState::On);

    let (_maya, hers) = contact(&mut s, "Maya", "+15550111", Tier::Trusted);
    s.w.ok(s.w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let output = s.w.hub(wants(&hers)).unwrap().output;
    assert_ne!(output, Output::Started, "a paused hub runs nothing: {output:?}");
    assert_ne!(row(&s.w, &hers).state, ThreadState::Running);
}

// ------------------------------------------------- Step 4 (Review 1, #15164)

/// A helper behind a wall its parent is outside (a sealed project's
/// straddler under an open parent, or under the owner's assistant, which
/// reaches no sealed compartment) is never named to the parent: not its
/// title, its id nor why it waits. Open helpers of the owner and of a
/// contact are still listed to their own parent.
#[test]
fn a_queued_helper_behind_a_wall_its_parent_is_outside_is_never_named() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);
    let (_maya, hers) = contact(&mut s, "Maya", "+15550111", Tier::Trusted);
    let home = s.w.thread(None, "Home plans");
    let vault = sealed_project(&mut s.w, "Vault");
    let _going = busy(&mut s, "Already going");

    // Under an open Home thread: the straddler queues, and is left out.
    let straddler: ThreadId = made(&s.w.ok(s.w.member(), helper_create(Some(&vault), &home, "Vault ledger")));
    let output = s.w.hub(wants(&straddler)).unwrap().output;
    assert!(matches!(output, Output::Queued { .. }), "the premise: it waits ({output:?})");
    assert_eq!(row(&s.w, &straddler).state, ThreadState::Queued);
    assert!(s.w.store.queued_helpers(&home).unwrap().is_empty(), "a sealed helper is never named to its open parent");
    // An open helper of the same parent still is.
    let open: ThreadId = made(&s.w.ok(s.w.member(), helper_create(None, &home, "Open errand")));
    let output = s.w.hub(wants(&open)).unwrap().output;
    assert!(queued_for_the_place(&output, &s.place), "the premise: it waits for the place ({output:?})");
    let told: Vec<ThreadId> = s.w.store.queued_helpers(&home).unwrap().into_iter().map(|h| h.thread).collect();
    assert_eq!(told, vec![open]);

    // Under the owner's assistant, should the member put one there.
    assert_eq!(s.w.hub(wants(&mine)).unwrap().output, Output::Started);
    let his_open = queued_helper(&s.w.hub(helper_of(&mine, "Look up the bill")).unwrap().output);
    if let Ok(applied) = s.w.send(s.w.member(), helper_create(Some(&vault), &mine, "Vault errand")) {
        let sealed: ThreadId = made(&applied);
        let _ = s.w.hub(wants(&sealed));
        let told: Vec<ThreadId> = s.w.store.queued_helpers(&mine).unwrap().into_iter().map(|h| h.thread).collect();
        assert!(!told.contains(&sealed), "{told:?}");
    }
    let told: Vec<ThreadId> = s.w.store.queued_helpers(&mine).unwrap().into_iter().map(|h| h.thread).collect();
    assert!(told.contains(&his_open), "his own open helper is still listed: {told:?}");

    // A contact's own helper is still listed to their conversation.
    assert_eq!(s.w.hub(wants(&hers)).unwrap().output, Output::Started);
    let theirs = queued_helper(&s.w.hub(helper_of(&hers, "Find the venue")).unwrap().output);
    let told: Vec<ThreadId> = s.w.store.queued_helpers(&hers).unwrap().into_iter().map(|h| h.thread).collect();
    assert_eq!(told, vec![theirs]);
}

/// A helper that runs, or ran and is at rest, is no queued helper: its
/// parent is told nothing of it.
#[test]
fn a_running_or_resting_helper_is_never_told_as_queued() {
    let mut s = setup();
    let mine = owners_assistant(&mut s);
    assert_eq!(s.w.hub(wants(&mine)).unwrap().output, Output::Started);
    let applied = s.w.hub(helper_of(&mine, "Look up the bill")).unwrap();
    let helper: ThreadId = made(&applied);
    assert_eq!(row(&s.w, &helper).state, ThreadState::Running, "the premise: room for it");
    assert!(s.w.store.queued_helpers(&mine).unwrap().is_empty());
    s.w.hub(ends(&helper)).unwrap();
    assert!(!matches!(row(&s.w, &helper).state, ThreadState::Running | ThreadState::Queued));
    assert!(s.w.store.queued_helpers(&mine).unwrap().is_empty());
}

/// An owner's assistant thread since replaced, brought back, is a thread
/// like any other: it waits for the full place.
#[test]
fn a_retired_owners_assistant_thread_waits_for_the_place() {
    let mut s = setup();
    let first = owners_assistant(&mut s);
    s.w.ok(s.w.member(), Command::ThreadArchive(OnThread { thread: first.clone() }));
    s.w.ok(s.w.member(), line(false));
    s.w.ok(s.w.member(), line(true));
    let second = s.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    assert_ne!(second, first, "the premise: a new assistant thread");
    s.w.ok(s.w.member(), Command::ThreadUnarchive(OnThread { thread: first.clone() }));
    let _going = busy(&mut s, "Already going");

    let output = s.w.hub(wants(&first)).unwrap().output;
    assert!(queued_for_the_place(&output, &s.place), "the former one waits: {output:?}");
    assert_eq!(row(&s.w, &first).state, ThreadState::Queued);
    assert_eq!(s.w.hub(wants(&second)).unwrap().output, Output::Started, "the one now never waits");
}

/// A contact's linked agent's own conversation is a main thread too.
#[test]
fn a_linked_agents_conversation_starts_past_a_full_place() {
    let mut s = setup();
    let (maya, _hers) = contact(&mut s, "Maya", "+15550111", Tier::Trusted);
    s.w.ok(
        s.w.member(),
        Command::AssistantContactUpdate(ContactAssistantUpdate {
            contact: maya.clone(),
            name: None,
            runs_at: None,
            agent: Some(Some(LinkedAgent { addresses: vec![Address { channel: "imessage".into(), address: "+15550199".into(), kind: Some("phone".into()) }], note: None })),
            add_addresses: Vec::new(),
            remove_addresses: Vec::new(),
            sms: None,
            member_names: Vec::new(),
        }),
    );
    s.w.ok(Actor::Hub, received("imessage", at("phone", "+15550199"), "Hello from Maya's agent"));
    let agents = s
        .w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya && tag.agent))
        .expect("her agent's conversation");
    assert!(is_assistant_main_thread(&agents, None), "{agents:?}");
    let _going = busy(&mut s, "Already going");
    assert_eq!(s.w.hub(wants(&agents.id)).unwrap().output, Output::Started, "never queued behind the place");
}

/// Exempt from a place's room is not exempt from its machine: paused or
/// revoked, it runs nothing, the owner's assistant included.
#[test]
fn the_owners_assistant_still_waits_while_its_machine_is_paused_or_revoked() {
    let mut w = assistant_world();
    let (laptop, _place) = paired(&mut w, "Laptop", "5a", 1);
    let mine = mine_of(&mut w);

    w.ok(w.member(), Command::NodePause(OnNode { node: laptop.clone() }));
    let output = w.hub(wants(&mine)).unwrap().output;
    assert_ne!(output, Output::Started, "a paused machine runs nothing: {output:?}");
    assert_ne!(row(&w, &mine).state, ThreadState::Running);

    w.ok(w.member(), Command::NodeRevoke(OnNode { node: laptop }));
    let output = w.hub(wants(&mine)).unwrap().output;
    assert_ne!(output, Output::Started, "a revoked machine runs nothing: {output:?}");
    assert_ne!(row(&w, &mine).state, ThreadState::Running);
}

/// With its machine away, the owner's assistant falls back to another
/// machine's place whatever its room; and a place whose room is held only
/// by assistant main threads still has room for a thread of work.
#[test]
fn the_fallback_counts_as_the_place_does_and_never_caps_the_owners_assistant() {
    let mut w = assistant_world();
    let (_laptop, pa) = paired(&mut w, "Laptop", "5a", 1);
    let (desktop, pb) = paired(&mut w, "Desktop", "5b", 1);
    let mine = mine_of(&mut w);

    // His assistant runs at the desktop (the laptop's place off for it).
    update_place(&mut w, &pa, None, Some(PlaceState::Off));
    assert_eq!(w.hub(wants(&mine)).unwrap().output, Output::Started);
    assert_eq!(row(&w, &mine).place.as_ref(), Some(&pb));
    update_place(&mut w, &pa, None, Some(PlaceState::On));

    // A thread of work at the laptop: the desktop, running only his
    // assistant, still has room for it.
    let work = w.thread(None, "Home work");
    let mut at_laptop = row(&w, &work);
    at_laptop.place = Some(pa.clone());
    assert_eq!(w.store.fallback_places(&at_laptop).unwrap(), vec![(pb.clone(), desktop.clone())]);

    // A thread of work fills the desktop: no room for work there now.
    let mut filler = new_thread(None, "Filler");
    filler.place = Some(pb.clone());
    let filler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(filler)));
    assert_eq!(w.hub(wants(&filler)).unwrap().output, Output::Started);
    assert_eq!(row(&w, &filler).place.as_ref(), Some(&pb));
    assert!(w.store.fallback_places(&at_laptop).unwrap().is_empty(), "full for work");

    // His assistant, were it at the laptop, still falls back there.
    let mut his = row(&w, &mine);
    his.place = Some(pa.clone());
    assert!(is_assistant_main_thread(&his, Some(&mine)));
    assert_eq!(w.store.fallback_places(&his).unwrap(), vec![(pb.clone(), desktop)]);
}
