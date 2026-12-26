//! One item sight (`reduce::sight`) for every place an item is named or
//! acted on: the `item.*` guard, `item.file`'s merge on the things it names,
//! and the hub's reactions to a thing's report (closing, reopening and
//! resolving items, firing wakes). Each keeps the same items from the same
//! caller: across a sealed compartment's wall either way, and owed by a
//! conversation the assistant holds from the caller (L3,
//! `assistant::holds_from`), as the owner's assistant's own items are held
//! from threads of work and from routines that are not his assistant's.
//!
//! Things are kept per wall (`security/thing-walls`): each side reports on
//! its own wall's row of a key, and a report acts on that wall alone, and
//! there on what the reporter sees.
//!
//! `itm_01M9HK80AJ4XFJNRR6XZRTQSD4` (`#6089 N2` / `#6553`).
//!
//! Run with `cargo test -p pill-record --test check_in_sight item_sight_unified::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

const SENDBLUE: &str = "dev.pill.sendblue";
const LINE: &str = "imessage";
const OWNER_PHONE: &str = "+1 555 0100";
const MAYA_PHONE: &str = "+15550111";

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The member's own iMessage line with his assistant on it, and the
/// assistant's thread it opens.
fn owners_assistant(w: &mut World) -> ThreadId {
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
            name: LINE.into(),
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
    w.hub(Command::HubChannelReceived(ChannelReceived::text(LINE, at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A contact (Maya, trusted) on the owner's line, and her conversation
/// with the assistant.
fn mayas_conversation(w: &mut World) -> ThreadId {
    let place = w.place("Guests", 4);
    w.hub(Command::HubChannelReceived(ChannelReceived::text(LINE, at("phone", MAYA_PHONE), "hi it's Maya", 1))).unwrap();
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == MAYA_PHONE).expect("her request").id;
    let maya: ContactId = made(&w.ok(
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
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya))
        .expect("her conversation")
        .id
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
    project
}

/// A helper outside projects under `root`: its items have no project.
fn helper_of(w: &mut World, root: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// The open wall's row for `key`, as the member keeps it.
fn thing(w: &mut World, key: &str) -> ThingId {
    made(&w.ok(w.member(), command("thing.upsert", json!({ "key": key }))))
}

/// The row for `key` on `project`'s wall, as the member keeps it.
fn thing_in(w: &mut World, key: &str, project: &ProjectId) -> ThingId {
    made(&w.ok(w.member(), command("thing.upsert", json!({ "key": key, "project": project }))))
}

/// The thing an item names (the one row it is linked to).
fn linked_to(w: &World, item: &ItemId) -> ThingId {
    let links: Vec<ThingId> = w.store.all::<ItemThing>().unwrap().into_iter().filter(|l| &l.item == item).map(|l| l.thing).collect();
    assert_eq!(links.len(), 1, "{item} names one thing: {links:?}");
    links[0].clone()
}

/// An item owed by `thread`, under no outcome, about the thing `key`.
fn owed_by(thread: &ThreadId, title: &str, key: &str, closes_on: ClosesOn) -> ItemFile {
    let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    file.things = vec![about(key)];
    file.closes_on = closes_on;
    file
}

/// An item owed by `thread`, under no outcome, about no thing.
fn owed_bare(thread: &ThreadId, title: &str) -> ItemFile {
    let mut file = owed_by(thread, title, "unused", ClosesOn::Manual);
    file.things = Vec::new();
    file
}

/// An item under a new outcome of `project`, about the thing `key`.
fn in_project(w: &mut World, project: &ProjectId, title: &str, key: &str) -> ItemFile {
    let outcome = w.outcome(project, "The work");
    let mut file = item_under(&outcome, title);
    file.things = vec![about(key)];
    file
}

fn filed(applied: &Applied) -> (ItemId, FiledAs, Option<ItemId>, Vec<ItemId>) {
    match &applied.output {
        Output::Filed { item, how, existing, undecided } => (item.clone(), *how, existing.clone(), undecided.clone()),
        other => panic!("filing gave {other:?}"),
    }
}

fn snapshot(w: &World, item: &ItemId) -> serde_json::Value {
    let mut row = serde_json::to_value(w.item(item)).unwrap();
    row["rev"] = json!(null);
    row
}

/// The filing met nothing of `kept`: a new item standing alone, naming
/// nothing of it in what it answered or wrote, and `kept` as it was.
fn alone(w: &World, applied: &Applied, kept: &ItemId, before: &serde_json::Value, what: &str) {
    let (item, how, existing, undecided) = filed(applied);
    assert_ne!(&item, kept, "{what}: merged into a held item");
    assert_eq!(how, FiledAs::New, "{what}");
    assert_eq!(existing, None, "{what}");
    assert!(undecided.is_empty(), "{what}: {undecided:?}");
    assert!(w.item(&item).overlaps.is_empty(), "{what}");
    let said = serde_json::to_string(&(&applied.events, &applied.output)).unwrap();
    assert!(!said.contains(kept.as_str()), "{what}: the answer or its events name the held item: {said}");
    assert_eq!(&snapshot(w, kept), before, "{what}: the held item was written");
}

/// Whether a thread's `item.stuck` on `item` gets past the guard: refused
/// as no item, or let through to the command (whose own checks then refuse
/// the empty reason, so nothing is written either way).
fn guard_lets_through(w: &mut World, by: &ThreadId, item: &ItemId) -> bool {
    let before = snapshot(w, item);
    let sent = w.send(World::agent(by), command("item.stuck", json!({ "item": item, "reason": "" })));
    assert!(sent.is_err(), "an empty reason is refused: {sent:?}");
    assert_eq!(snapshot(w, item), before, "probing the guard wrote the item");
    !matches!(sent, Err(Rejected::NotFound { row }) if row.kind == RowKind::Item)
}

/// Drops the item a filing made, so later filings meet only what was there.
fn drop_it(w: &mut World, applied: &Applied) {
    let (item, ..) = filed(applied);
    w.ok(w.member(), command("item.drop", json!({ "item": item, "note": "Not needed." })));
}

fn event(name: &str) -> ClosesOn {
    ClosesOn::Event { pattern: name.into() }
}

fn check(name: &str) -> ClosesOn {
    ClosesOn::Check { name: name.into(), version: None }
}

fn report_event(thing: &ThingId, name: &str) -> Command {
    Command::ThingReport(ThingReport { thing: thing.clone(), state: None, version: None, event: Some(name.into()), check: None })
}

fn report_passed(thing: &ThingId, name: &str) -> Command {
    command("thing.report", json!({ "thing": thing, "check": { "name": name, "passed": true } }))
}

fn wait_on_event(item: &ItemId, name: &str) -> Command {
    Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: name.into() }, why: "Goes on once it ships.".into(), stuck_after: None })
}

fn waits_on_event(w: &World, item: &ItemId, name: &str) -> bool {
    w.item(item).open_waits().any(|wait| matches!(&wait.on, WaitOn::Event { pattern } if pattern == name))
}

fn wake_on(thread: &ThreadId, name: &str) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: None, event: Some(name.into()) })
}

fn wake_on_item(item: &ItemId, name: &str) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: None, event: Some(name.into()) })
}

fn wake_state(w: &World, id: &WakeId) -> WakeState {
    w.store.find::<Wake>(id.as_str()).unwrap().expect("the wake is there").state
}

fn run_now(w: &mut World, routine: &RoutineId) {
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
}

/// A routine of `scope` the member makes, that runs the check `name`, with
/// a run open.
fn checking_routine(w: &mut World, scope: serde_json::Value, name: &str) -> RoutineId {
    let create = json!({
        "scope": scope,
        "name": format!("Nightly {name}"),
        "when": { "kind": "manual" },
        "does": { "kind": "check", "name": name },
    });
    let routine: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    run_now(w, &routine);
    routine
}

/// A check routine proposed in the owner's assistant thread and accepted:
/// a workspace routine of no assistant, his by `proposed_in`, with a run
/// open.
fn proposed_in_his(w: &mut World, assistant: &ThreadId, name: &str) -> RoutineId {
    let routine_name = format!("His {name}");
    let proposal = w.ok(
        World::agent(assistant),
        command(
            "routine.propose",
            json!({ "scope": { "kind": "workspace" }, "name": routine_name, "when": { "kind": "manual" }, "does": { "kind": "check", "name": name } }),
        ),
    );
    let Output::Raised { ask } = &proposal.output else { panic!("proposing gave {:?}", proposal.output) };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let row = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == routine_name).expect("accepted");
    assert_eq!(row.proposed_in.as_ref(), Some(assistant), "proposed in his assistant");
    assert!(row.assistant.is_none(), "his by `proposed_in` alone");
    run_now(w, &row.id);
    row.id
}

/// The owner's own assistant routine (no contact), with a run open.
fn his_assistant_routine(w: &mut World, name: &str) -> RoutineId {
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner: None,
            line: LINE.into(),
            when: RoutineWhen::Manual,
            text: format!("{name}, as asked"),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    let row = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
    assert_eq!(row.assistant.as_ref().map(|o| o.contact.is_none()), Some(true), "his own assistant routine");
    run_now(w, &routine);
    routine
}

/// The case the follow-up was filed for: an item the owner's assistant
/// owes is never met by a filing from work on a thing they share, from
/// any decision: an open project's worker, a Home thread, the member
/// filing into an open project (the new item's place is work), and a
/// member-made workspace routine all file a new item alone, the
/// assistant's untouched and unnamed. The assistant itself, the member
/// filing for it, and his assistant's own routine still meet it.
#[test]
fn a_thing_filing_from_work_never_meets_an_item_the_owners_assistant_owes() {
    const KEY: &str = "tracker.example/issue/7";
    const TITLE: &str = "Book the venue for the launch party";
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    thing(&mut w, KEY);
    let (held, _) = w.file(w.member(), owed_by(&assistant, TITLE, KEY, ClosesOn::Manual));
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Party planning");
    let home = w.thread(None, "Setting up");

    let file = in_project(&mut w, &launch, TITLE, KEY);
    let before = snapshot(&w, &held);
    let applied = w.ok(World::agent(&worker), Command::ItemFile(file));
    alone(&w, &applied, &held, &before, "an open project's worker");
    drop_it(&mut w, &applied);

    let applied = w.ok(World::agent(&home), Command::ItemFile(owed_by(&home, TITLE, KEY, ClosesOn::Manual)));
    alone(&w, &applied, &held, &before, "a Home thread, for itself");
    drop_it(&mut w, &applied);

    let file = in_project(&mut w, &launch, TITLE, KEY);
    let applied = w.ok(w.member(), Command::ItemFile(file));
    alone(&w, &applied, &held, &before, "the member, into an open project");
    drop_it(&mut w, &applied);

    // A member-made workspace routine's filing: behaviour change 3.
    let routine = checking_routine(&mut w, json!({ "kind": "workspace" }), "ci");
    let file = in_project(&mut w, &launch, TITLE, KEY);
    let applied = w.ok(Actor::Routine { routine }, Command::ItemFile(file));
    alone(&w, &applied, &held, &before, "a member-made workspace routine");
    drop_it(&mut w, &applied);

    // The guard agrees: neither thread may name it.
    assert!(!guard_lets_through(&mut w, &worker, &held), "the guard lets the worker name the assistant's item");
    assert!(!guard_lets_through(&mut w, &home, &held), "the guard lets a Home thread name the assistant's item");

    // Controls: the assistant meets its own, and so do the member filing
    // for the assistant and his assistant's own routine (`owners`).
    let applied = w.ok(World::agent(&assistant), Command::ItemFile(owed_by(&assistant, TITLE, KEY, ClosesOn::Manual)));
    assert_eq!(filed(&applied).0, held, "the assistant's own filing merges into its item");
    let applied = w.ok(w.member(), Command::ItemFile(owed_by(&assistant, TITLE, KEY, ClosesOn::Manual)));
    assert_eq!(filed(&applied).0, held, "the member's filing for the assistant merges into its item");
    let his = his_assistant_routine(&mut w, "Venue follow-up");
    let applied = w.ok(Actor::Routine { routine: his }, Command::ItemFile(owed_by(&assistant, TITLE, KEY, ClosesOn::Manual)));
    assert_eq!(filed(&applied).0, held, "his assistant's routine's filing merges into its item");
}

/// The other way round: the owner's assistant sees work, so its filing
/// still meets an open project's item on a thing they share. But sight
/// does not run back: work sees neither his conversation nor what it owes,
/// so the merge the decider gives reads as a yield (`#21700` P2-2). His
/// filing is dropped against the work item, naming it on its own side
/// alone; the work item is not written (its `rev` and `sources` as they
/// were), nor joined, overlapped or told of, nor is the project's Hive.
#[test]
fn the_owners_assistant_still_meets_works_items() {
    const KEY: &str = "tracker.example/issue/8";
    const TITLE: &str = "Print the launch posters";
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    thing(&mut w, KEY);
    let launch = w.project("Spring launch");
    let file = in_project(&mut w, &launch, TITLE, KEY);
    let (work, _) = w.file(w.member(), file);
    let before = w.item(&work);
    let applied = w.ok(World::agent(&assistant), Command::ItemFile(owed_by(&assistant, TITLE, KEY, ClosesOn::Manual)));
    let (his, how, existing, undecided) = filed(&applied);
    assert_ne!(his, work, "merged into the work item");
    assert_eq!((how, existing, undecided), (FiledAs::Yielded, Some(work.clone()), Vec::new()));
    let row = w.item(&his);
    assert_eq!(row.state, ItemState::Dropped, "his filing is dropped against the work item");
    assert!(row.overlaps.iter().any(|o| o.other == work && o.decision == Decision::Yield), "his side names the work item: {:?}", row.overlaps);
    assert_eq!(w.item(&work), before, "the work item was written");
    assert!(!w.item(&work).sources.iter().any(|s| s.from == SourceOf::Thread { thread: assistant.clone() }), "his conversation joined the work item");
    let on_work: Vec<_> = applied.events.iter().filter(|e| e.row.id == work.as_str()).collect();
    assert!(on_work.is_empty(), "an event on the work item's row: {on_work:?}");
    assert!(events_of(&applied.events, EventKind::ItemJoined).is_empty(), "{:?}", applied.events);
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "the project's Hive was told: {:?}", events_of(&applied.events, EventKind::HiveTold));
    assert!(guard_lets_through(&mut w, &assistant, &work));
}

/// `hub::reported` goes by the same sight: work's report on a thing an
/// item of the owner's assistant, or of a contact's conversation, is
/// linked to never closes it (on an event or a check), never reopens it on
/// a new version, and never resolves its event wait. The assistant's own
/// report, and the member's, still do.
#[test]
fn a_report_from_work_never_acts_on_an_item_the_owners_assistant_owes() {
    const KEY: &str = "tracker.example/pr/12";
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let hers = mayas_conversation(&mut w);
    let shared = thing(&mut w, KEY);
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Release");
    let home = w.thread(None, "Setting up");

    // Closing on an event.
    let (on_event, _) = w.file(w.member(), owed_by(&assistant, "Tell the caterer it merged", KEY, event("merged")));
    let (theirs, _) = w.file(w.member(), owed_by(&hers, "Tell Maya it merged", KEY, event("merged")));
    assert_eq!((linked_to(&w, &on_event), linked_to(&w, &theirs)), (shared.clone(), shared.clone()), "both on the open wall's row");
    for by in [&worker, &home] {
        w.ok(World::agent(by), report_event(&shared, "merged"));
        assert_eq!(w.item(&on_event).state, ItemState::Open, "work's event closed the assistant's item");
        assert_eq!(w.item(&theirs).state, ItemState::Open, "work's event closed a contact's conversation's item");
    }
    w.ok(World::agent(&assistant), report_event(&shared, "merged"));
    assert_eq!(w.item(&on_event).state, ItemState::Closed, "the assistant's own event closes it");
    w.ok(w.member(), report_event(&shared, "merged"));
    assert_eq!(w.item(&theirs).state, ItemState::Closed, "the member's event closes a contact's conversation's item");

    // Closing on a check: neither an open project's worker nor a Home
    // thread reaches it.
    let (on_check, _) = w.file(w.member(), owed_by(&assistant, "Confirm the build for the caterer", KEY, check("ci")));
    for by in [&worker, &home] {
        w.ok(World::agent(by), report_passed(&shared, "ci"));
        assert_eq!(w.item(&on_check).state, ItemState::Open, "work's check closed the assistant's item");
    }
    w.ok(w.member(), report_passed(&shared, "ci"));
    assert_eq!(w.item(&on_check).state, ItemState::Closed, "the member's check closes it");

    // Reopening on a new version: closed on a check made for version 1.
    let (versioned, _) = w.file(w.member(), owed_by(&assistant, "Send the menu for this build", KEY, check("menu")));
    w.ok(w.member(), command("thing.report", json!({ "thing": shared, "version": "1", "check": { "name": "menu", "passed": true } })));
    assert_eq!(w.item(&versioned).state, ItemState::Closed);
    w.ok(World::agent(&worker), command("thing.report", json!({ "thing": shared, "version": "2" })));
    assert_eq!(w.item(&versioned).state, ItemState::Closed, "work's new version reopened the assistant's item");
    w.ok(World::agent(&assistant), command("thing.report", json!({ "thing": shared, "version": "3" })));
    assert_eq!(w.item(&versioned).state, ItemState::Open, "the assistant's own new version reopens it");

    // An event wait.
    let (waiting, _) = w.file(w.member(), owed_by(&assistant, "Book the photographer", KEY, ClosesOn::Manual));
    w.ok(w.member(), wait_on_event(&waiting, "shipped"));
    w.ok(World::agent(&worker), report_event(&shared, "shipped"));
    assert!(waits_on_event(&w, &waiting, "shipped"), "work's event resolved the assistant's item's wait");
    w.ok(World::agent(&assistant), report_event(&shared, "shipped"));
    assert!(!waits_on_event(&w, &waiting, "shipped"), "the assistant's own event resolves it");

    // The guard agrees on every one of them.
    for item in [&on_event, &on_check, &versioned, &waiting, &theirs] {
        assert!(!guard_lets_through(&mut w, &worker, item));
        assert!(!guard_lets_through(&mut w, &home, item));
    }
}

/// Work's report never fires a wake of the owner's assistant: what work may
/// not see it never reaches. The assistant's own report does, and the
/// assistant's report still reaches work's wake.
#[test]
fn a_report_from_work_never_fires_the_owners_assistants_wake() {
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let shared = thing(&mut w, "tracker.example/pr/13");
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Release");

    let his: WakeId = made(&w.ok(World::agent(&assistant), wake_on(&assistant, "deployed")));
    w.ok(World::agent(&worker), report_event(&shared, "deployed"));
    assert_eq!(wake_state(&w, &his), WakeState::Pending, "work's report fired the assistant's wake");

    let theirs: WakeId = made(&w.ok(World::agent(&worker), wake_on(&worker, "deployed")));
    w.ok(World::agent(&assistant), report_event(&shared, "deployed"));
    assert_eq!(wake_state(&w, &his), WakeState::Fired, "the assistant's own report fires its wake");
    assert_eq!(wake_state(&w, &theirs), WakeState::Fired, "the assistant's report reaches work's wake");
}

/// Routines report by the same sight (`Viewer::routine`): a member-made
/// workspace check routine's passed check and events, on the thing an
/// item the owner's assistant owes is linked to, leave the item open, its
/// event wait unresolved and the assistant's wake pending. A check routine
/// of his (proposed in his assistant thread, `owners`) reaches all three,
/// and still not an item a contact's conversation owes, which the member's
/// report does.
#[test]
fn a_routines_report_reaches_the_owners_assistant_only_when_it_is_his() {
    const KEY: &str = "tracker.example/pr/14";
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let hers = mayas_conversation(&mut w);
    let shared = thing(&mut w, KEY);

    let (on_check, _) = w.file(w.member(), owed_by(&assistant, "Confirm the build for the caterer", KEY, check("ci")));
    let (on_event, _) = w.file(w.member(), owed_by(&assistant, "Tell the caterer it merged", KEY, event("merged")));
    let (waiting, _) = w.file(w.member(), owed_by(&assistant, "Book the photographer", KEY, ClosesOn::Manual));
    w.ok(w.member(), wait_on_event(&waiting, "shipped"));
    let (theirs, _) = w.file(w.member(), owed_by(&hers, "Tell Maya it merged", KEY, event("merged")));
    let wake: WakeId = made(&w.ok(World::agent(&assistant), wake_on(&assistant, "merged")));

    let report_all = |w: &mut World, by: Actor| {
        w.ok(by.clone(), report_passed(&shared, "ci"));
        w.ok(by.clone(), report_event(&shared, "merged"));
        w.ok(by, report_event(&shared, "shipped"));
    };

    // A member-made workspace check routine: work, never his.
    let work = checking_routine(&mut w, json!({ "kind": "workspace" }), "ci");
    report_all(&mut w, Actor::Routine { routine: work });
    assert_eq!(w.item(&on_check).state, ItemState::Open, "a work routine's check closed the assistant's item");
    assert_eq!(w.item(&on_event).state, ItemState::Open, "a work routine's event closed the assistant's item");
    assert!(waits_on_event(&w, &waiting, "shipped"), "a work routine's event resolved the assistant's item's wait");
    assert_eq!(wake_state(&w, &wake), WakeState::Pending, "a work routine's event fired the assistant's wake");
    assert_eq!(w.item(&theirs).state, ItemState::Open, "a work routine's event closed a contact's conversation's item");

    // His own check routine (proposed in his assistant thread).
    let his = proposed_in_his(&mut w, &assistant, "ci");
    report_all(&mut w, Actor::Routine { routine: his });
    assert_eq!(w.item(&on_check).state, ItemState::Closed, "his routine's check closes his assistant's item");
    assert_eq!(w.item(&on_event).state, ItemState::Closed, "his routine's event closes his assistant's item");
    assert!(!waits_on_event(&w, &waiting, "shipped"), "his routine's event resolves his assistant's item's wait");
    assert_eq!(wake_state(&w, &wake), WakeState::Fired, "his routine's event fires his assistant's wake");
    assert_eq!(w.item(&theirs).state, ItemState::Open, "his routine's event closed a contact's conversation's item");

    w.ok(w.member(), report_event(&shared, "merged"));
    assert_eq!(w.item(&theirs).state, ItemState::Closed, "the member's event closes it");
}

/// Neither a member-made routine nor his assistant's own meets, by a
/// filing on a thing they share, an item a contact's conversation owes.
#[test]
fn no_routine_filing_meets_an_item_a_contacts_conversation_owes() {
    const KEY: &str = "tracker.example/issue/15";
    const TITLE: &str = "Send Maya the guest list";
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let hers = mayas_conversation(&mut w);
    thing(&mut w, KEY);
    let launch = w.project("Spring launch");
    let (kept, _) = w.file(w.member(), owed_by(&hers, TITLE, KEY, ClosesOn::Manual));
    let before = snapshot(&w, &kept);

    let work = checking_routine(&mut w, json!({ "kind": "workspace" }), "ci");
    let file = in_project(&mut w, &launch, TITLE, KEY);
    let applied = w.ok(Actor::Routine { routine: work }, Command::ItemFile(file));
    alone(&w, &applied, &kept, &before, "a member-made workspace routine");
    drop_it(&mut w, &applied);

    let his = his_assistant_routine(&mut w, "Guest list");
    let applied = w.ok(Actor::Routine { routine: his }, Command::ItemFile(owed_by(&assistant, TITLE, KEY, ClosesOn::Manual)));
    alone(&w, &applied, &kept, &before, "his assistant's own routine");

    // Control: the member filing for her conversation meets it.
    let applied = w.ok(w.member(), Command::ItemFile(owed_by(&hers, TITLE, KEY, ClosesOn::Manual)));
    assert_eq!(filed(&applied).0, kept, "the member's filing for her conversation merges into its item");
}

/// `#6089 N2`: a sealed helper's item is in no project, and is its
/// compartment's through the helper, so it is linked to that wall's row of
/// its key. An open thread's report, on the open wall's row of the very
/// key, never resolves its event wait (once read as open, by its project
/// alone), nor may the open thread report on the sealed row at all; the
/// member's report on the open row does not reach it either. Its own
/// compartment's report on its row does, and the member's on that row.
#[test]
fn a_sealed_helpers_item_wait_is_its_compartments_alone() {
    const KEY: &str = "tracker.example/pr/21";
    let mut w = World::new();
    let vault = sealed_project(&mut w, "Vault");
    let root = w.thread(Some(&vault), "Client work");
    let helper = helper_of(&mut w, &root, "Look it up");
    let sibling = w.thread(Some(&vault), "Client CI");
    let open = w.project("Spring launch");
    let outside = w.thread(Some(&open), "Release");

    let open_row = thing(&mut w, KEY);
    let sealed_row = thing_in(&mut w, KEY, &vault);
    assert_ne!(open_row, sealed_row, "one row of the key on each wall");
    let (kept, _) = w.file(World::agent(&helper), owed_by(&helper, "Check the clause", KEY, ClosesOn::Manual));
    let row = w.item(&kept);
    assert_eq!((row.project, row.thread), (None, Some(helper.clone())), "the helper's item is in no project");
    assert_eq!(linked_to(&w, &kept), sealed_row, "linked to its compartment's row");
    w.ok(World::agent(&helper), wait_on_event(&kept, "merged"));

    // An open thread's report, on the open row of the very key.
    w.ok(World::agent(&outside), report_event(&open_row, "merged"));
    assert!(waits_on_event(&w, &kept, "merged"), "an open thread's report resolved a sealed helper's item's wait");
    let refused = w.refused(World::agent(&outside), report_event(&sealed_row, "merged"));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thing), "{refused:?}");
    assert!(waits_on_event(&w, &kept, "merged"));
    assert!(!guard_lets_through(&mut w, &outside, &kept), "the guard lets an open thread name it");

    // The member's report on the open row.
    w.ok(w.member(), report_event(&open_row, "merged"));
    assert!(waits_on_event(&w, &kept, "merged"), "a member's report on the open row resolved a sealed wait");

    // Its own compartment's thread reaches it.
    w.ok(World::agent(&sibling), report_event(&sealed_row, "merged"));
    assert!(!waits_on_event(&w, &kept, "merged"), "its own compartment's report resolves it");

    // And a member's report on the row it is linked to does too.
    w.ok(World::agent(&helper), wait_on_event(&kept, "deployed"));
    w.ok(w.member(), report_event(&sealed_row, "deployed"));
    assert!(!waits_on_event(&w, &kept, "deployed"), "a member's report on its compartment's row resolves it");
}

/// A thread that straddles a sealed wall (a sealed root's helper moved into
/// an open project, as `straddler_of` builds it) keeps no things and
/// bridges nothing: its `thing.report` on either wall's row is refused as a
/// thing that is not there; its filing naming a thing is refused, so it
/// never merges into either side's items; and no report (an open
/// thread's, a sealed thread's, the member's, on either wall) fires its
/// wakes, closes the item it owes, or resolves its wait. The same reports
/// still act on each side's own items.
#[test]
fn a_straddler_reports_nothing_and_no_report_reaches_it() {
    const KEY: &str = "tracker.example/pr/31";
    let mut w = World::new();
    let vault = sealed_project(&mut w, "Vault");
    let launch = w.project("Spring launch");
    let sealed_root = w.thread(Some(&vault), "Client work");
    let sealed_worker = w.thread(Some(&vault), "Client CI");
    let open_worker = w.thread(Some(&launch), "Release");
    let open_row = thing(&mut w, KEY);
    let sealed_row = thing_in(&mut w, KEY, &vault);

    // Each side's own item, closing on the event.
    let mut file = in_project(&mut w, &launch, "Ship the posters", KEY);
    file.closes_on = event("merged");
    let (open_item, _) = w.file(w.member(), file);
    let mut file = in_project(&mut w, &vault, "Ship the filing", KEY);
    file.closes_on = event("merged");
    let (sealed_item, _) = w.file(w.member(), file);
    assert_eq!((linked_to(&w, &open_item), linked_to(&w, &sealed_item)), (open_row.clone(), sealed_row.clone()));

    // The straddler: a sealed root's helper, its items filed while sealed
    // (one linked to the sealed row), then moved into the open project.
    let straddler = helper_of(&mut w, &sealed_root, "Autumn notes");
    let (owes, _) = w.file(w.member(), owed_by(&straddler, "Ship the notes", KEY, event("merged")));
    assert_eq!(linked_to(&w, &owes), sealed_row, "filed while sealed, on the sealed row");
    let (waiting, _) = w.file(w.member(), owed_bare(&straddler, "Wait for the ship"));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: straddler.clone(), project: Some(launch.clone()) }));
    assert_eq!(w.item(&owes).project, None, "its own item stays outside projects");
    w.ok(w.member(), wait_on_event(&waiting, "merged"));
    let thread_wake: WakeId = made(&w.ok(w.member(), wake_on(&straddler, "merged")));
    let item_wake: WakeId = made(&w.ok(w.member(), wake_on_item(&waiting, "merged")));

    // It reports on neither wall.
    for row in [&open_row, &sealed_row] {
        let refused = w.refused(World::agent(&straddler), report_event(row, "merged"));
        assert!(matches!(&refused, Rejected::NotFound { row: missing } if missing.kind == RowKind::Thing), "{refused:?}");
    }

    // Its filing naming the thing is refused, and meets neither side.
    let sides = [&open_item, &sealed_item, &owes];
    let before: Vec<_> = sides.iter().map(|item| snapshot(&w, item)).collect();
    let items = w.store.all::<Item>().unwrap().len();
    for file in [owed_by(&straddler, "Ship the posters", KEY, ClosesOn::Manual), owed_by(&straddler, "Ship the filing", KEY, ClosesOn::Manual)] {
        assert!(w.send(World::agent(&straddler), Command::ItemFile(file)).is_err(), "a straddler's filing named a thing");
    }
    assert_eq!(w.store.all::<Item>().unwrap().len(), items, "nothing was filed");
    let after: Vec<_> = sides.iter().map(|item| snapshot(&w, item)).collect();
    assert_eq!(after, before, "a straddler's filing wrote a side's item");

    // No report on either wall reaches it.
    w.ok(World::agent(&open_worker), report_event(&open_row, "merged"));
    w.ok(World::agent(&sealed_worker), report_event(&sealed_row, "merged"));
    w.ok(w.member(), report_event(&open_row, "merged"));
    w.ok(w.member(), report_event(&sealed_row, "merged"));
    assert_eq!(w.item(&owes).state, ItemState::Open, "a report closed a straddler's item");
    assert!(waits_on_event(&w, &waiting, "merged"), "a report resolved a straddler's item's wait");
    assert_eq!(wake_state(&w, &thread_wake), WakeState::Pending, "a report fired a straddler's wake");
    assert_eq!(wake_state(&w, &item_wake), WakeState::Pending, "a report fired the wake on a straddler's item");

    // The same reports acted on each side's own items.
    assert_eq!(w.item(&open_item).state, ItemState::Closed, "the open report closes the open item");
    assert_eq!(w.item(&sealed_item).state, ItemState::Closed, "the sealed report closes the sealed item");
}

/// The three agree, case by case: for each caller and each item owner,
/// whether the guard lets the caller name the item, whether the caller's
/// filing on a shared key meets it, and whether the caller's report on its
/// own wall's row of that key closes it, come out the same.
#[test]
fn the_guard_the_merge_and_a_report_keep_the_same_items() {
    let mut w = World::new();
    let assistant = owners_assistant(&mut w);
    let hers = mayas_conversation(&mut w);
    let vault = sealed_project(&mut w, "Vault");
    let sealed_root = w.thread(Some(&vault), "Client work");
    let sealed_helper = helper_of(&mut w, &sealed_root, "Look it up");
    let other_helper = helper_of(&mut w, &sealed_root, "Draft the reply");
    let sealed_worker = w.thread(Some(&vault), "Client CI");
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Release");
    let colleague = w.thread(Some(&launch), "Posters");
    let home = w.thread(None, "Setting up");

    // (caller, owner of the item, whether the caller sees it). Each caller
    // that sees the item may also close it (`reporter_owns`): a thread of
    // another project, though it sees a project-less helper's item, would
    // not close it, so the sealed side's seeing case is a fellow helper.
    let cases: Vec<(&str, &ThreadId, &ThreadId, bool)> = vec![
        ("worker vs the assistant's item", &worker, &assistant, false),
        ("home vs the assistant's item", &home, &assistant, false),
        ("sealed worker vs the assistant's item", &sealed_worker, &assistant, false),
        ("worker vs a contact's conversation's item", &worker, &hers, false),
        ("home vs a contact's conversation's item", &home, &hers, false),
        ("worker vs a sealed helper's item", &worker, &sealed_helper, false),
        ("sealed worker vs an open worker's item", &sealed_worker, &colleague, false),
        ("the assistant vs an open worker's item", &assistant, &colleague, true),
        ("worker vs a colleague's item", &worker, &colleague, true),
        ("sealed_root's other helper vs sealed_root's helper's item", &other_helper, &sealed_helper, true),
        ("the assistant vs its own item", &assistant, &assistant, true),
    ];
    for (n, (what, caller, owner, sees)) in cases.into_iter().enumerate() {
        let key = format!("tracker.example/case/{n}");
        let title = format!("Case {n}: follow up on the shared thing");
        let (item, _) = w.file(w.member(), owed_by(owner, &title, &key, event("done")));

        let guard = guard_lets_through(&mut w, caller, &item);

        let applied = w.ok(World::agent(caller), Command::ItemFile(owed_by(caller, &title, &key, ClosesOn::Manual)));
        let (filed_as, how, _, _) = filed(&applied);
        let merge = filed_as == item || how != FiledAs::New;
        // The caller's own wall's row of the key, as its filing linked it.
        let mine = linked_to(&w, &filed_as);
        if merge && filed_as != item && w.item(&filed_as).state.owed() {
            // Met but not merged into: take back the caller's own item so
            // the report below sees one item only (one yielded, as a merge
            // the item's own place does not see both ways reads, is
            // dropped already).
            w.ok(w.member(), command("item.drop", json!({ "item": filed_as, "note": "Not needed." })));
        }

        w.ok(World::agent(caller), report_event(&mine, "done"));
        let report = w.item(&item).state == ItemState::Closed;

        assert_eq!((guard, merge, report), (sees, sees, sees), "{what}: guard / merge / report");
    }
}
