//! A project's check-in digest names only the asks its own work sees whole,
//! as a Hive thread of it finds an ask named by its id
//! (`setting::Viewer::sees_ask`): `check_in::AskSight` reads every thread a
//! draft was merged from, every item the ask names (its own, a merged
//! draft's, the one a draft closes once sent) and the thread that owes
//! each, never only the thread that asked. Read for a caller, the caller
//! sees each of those threads too. The ledger's tracked asks are read the
//! same way in the digest, and a Hive replacing them keeps the member's
//! that it is kept from, never counting them against what it names.
//!
//! `itm_01M9P1164SKFY37E4SMEN550HF` (`#9365` N4/M3/M4) and
//! `itm_01M9P80M0PTZAJQFTTRQEQ617R` (`#9160` / `#9606` L2).
//!
//! Run with `cargo test -p pill-record --test check_in_sight check_in_ask_sight::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, ASK_REFRESH_AGE_MS, CHECK_IN, CHECK_IN_LINE, DIGEST_HEAD, TOLD};

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const DANA_PHONE: &str = "+1 555 0123";
const CONTEXT: &str = "The launch's printer waits on this before the kit goes out.";

// ----------------------------------------------------------------- setup

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The iMessage line, with the owner's own conversation on it opened: his
/// assistant thread, outside every project.
fn imessage(w: &mut World) -> ThreadId {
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
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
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
    assert!(w.store.find::<Thread>(conversation.as_str()).unwrap().unwrap().contact_conversation(), "{name}'s own conversation");
    conversation
}

/// The member moves a thread into a project, or outside any.
fn move_to(w: &mut World, thread: &ThreadId, project: Option<&ProjectId>) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() }));
    assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.as_ref(), project, "moved");
}

fn remove(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: thread.clone() }.into()));
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "removed");
}

fn seal(w: &mut World, project: &ProjectId, name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// An item in `thread`'s project that `thread` owes, filed by the member.
fn owed_by(w: &mut World, thread: &ThreadId, title: &str) -> ItemId {
    let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    let (item, _) = w.file(w.member(), file);
    assert_eq!(w.item(&item).thread.as_ref(), Some(thread));
    item
}

fn approve() -> NewPart {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    serde_json::from_value(part).unwrap()
}

fn draft(recipient: &str, text: &str, then: Option<&ItemId>) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: recipient.into(), text: text.into(), quoted: String::new(), then: then.cloned(), messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn raising(thread: Option<&ThreadId>, item: Option<&ItemId>, title: &str, part: NewPart) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: item.cloned(),
        thread: thread.cloned(),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: pill_proto::Brief { context: CONTEXT.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("{other:?}"),
    }
}

/// An approval `by` raises itself, on `item` when one is named.
fn ask_by(w: &mut World, by: &ThreadId, item: Option<&ItemId>, title: &str) -> AskId {
    raised(&w.ok(World::agent(by), raising(Some(by), item, title, approve()))).id
}

/// An approval the member raises, for no thread, on `item`.
fn members_ask(w: &mut World, item: &ItemId, title: &str) -> AskId {
    let ask = raised(&w.ok(w.member(), raising(None, Some(item), title, approve())));
    assert_eq!(ask.thread, None);
    ask.id
}

/// A draft the member raises for `thread`, on `item`.
fn draft_for(w: &mut World, thread: Option<&ThreadId>, item: Option<&ItemId>, recipient: &str, then: Option<&ItemId>) -> Ask {
    raised(&w.ok(w.member(), raising(thread, item, "To send", draft(recipient, "The kit is ready.", then))))
}

/// Two drafts to one person close together, the member's for `first` then
/// for `second` (on `item`): one ask, the second merged into the first.
fn merged(w: &mut World, first: &ThreadId, second: Option<&ThreadId>, item: Option<&ItemId>, to: &str) -> AskId {
    let a = draft_for(w, Some(first), None, to, None);
    w.pass(MINUTE);
    let b = draft_for(w, second, item, to, None);
    assert_eq!(a.id, b.id, "the premise: the drafts are one ask");
    let ask = w.ask(&a.id);
    assert_eq!(ask.thread.as_ref(), Some(first));
    assert_eq!(ask.merged.len(), 2, "{:?}", ask.merged);
    assert_eq!(ask.merged[1].thread.as_ref(), second);
    assert_eq!(ask.merged[1].item.as_ref(), item);
    a.id
}

/// Every part of an ask answered by the member.
fn answer_all(w: &mut World, ask: &AskId) {
    for part in w.ask(ask).parts.iter().map(|p| p.id.clone()).collect::<Vec<_>>() {
        w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part, value: AnswerValue::No, through: "the app".into(), note: String::new(), expect_rev: None }));
    }
    assert_eq!(w.ask(ask).state, AskState::Answered);
}

// ------------------------------------------------------------ check-ins

fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

fn check_in_thread(w: &World, project: &ProjectId) -> Thread {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN) && t.state != ThreadState::Archived)
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all.pop().expect("a check-in is opened")
}

/// The schedule's next check-in comes due: the digest it is told.
fn scheduled(w: &mut World, project: &ProjectId) -> String {
    drain(w, project);
    w.pass(10 * MINUTE);
    w.tick();
    let thread = check_in_thread(w, project);
    let message = thread.queued.iter().find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).expect("the check-in is told");
    let text = message.text.strip_prefix("What happened:\n- ").expect("a told message");
    let (digest, standing) = text.rsplit_once("\n- ").expect("the digest, then the standing line");
    assert_eq!(standing, CHECK_IN_LINE, "{text}");
    assert!(digest.starts_with(DIGEST_HEAD), "{digest}");
    digest.to_owned()
}

/// The digest as `project.check_in_state` reads it now, for `caller`: the
/// row and its words, and the row as JSON (its asks, its delta, its ledger).
fn read(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>) -> (CheckInDigest, String, String) {
    let (digest, text) = w.store.check_in_digest(project, w.now, caller, Some(&pill_record::ReadGate::open())).unwrap();
    let json = serde_json::to_string(&digest).unwrap();
    (digest, text, json)
}

fn hidden(w: &World, project: &ProjectId, ask: &AskId, caller: Option<&dyn Fn(&ThreadId) -> bool>, what: &str) {
    let (digest, text, json) = read(w, project, caller);
    assert!(!text.contains(ask.as_str()), "{what}: named in the digest: {text}");
    assert!(!json.contains(ask.as_str()), "{what}: named in the digest's row: {json}");
    assert!(digest.delta.is_some(), "{what}: the premise: a delta is said");
}

/// Named among the open asks and, raised since the last check-in, in the
/// delta too.
fn shown(w: &World, project: &ProjectId, ask: &AskId, caller: Option<&dyn Fn(&ThreadId) -> bool>, what: &str) {
    let (digest, text, _) = read(w, project, caller);
    let open = digest.asks_for_hive.iter().chain(&digest.member_asks).any(|a| &a.ask == ask);
    assert!(open, "{what}: not among the open asks: {text}");
    let delta = digest.delta.as_ref().expect("a delta is said");
    assert!(delta.asks_raised.iter().any(|named| named.contains(ask.as_str())), "{what}: not in the delta: {text}");
}

/// The answered asks the delta names.
fn answered_in(w: &World, project: &ProjectId, ask: &AskId) -> bool {
    let (digest, _, _) = read(w, project, None);
    digest.delta.as_ref().expect("a delta is said").asks_answered.iter().any(|named| named.contains(ask.as_str()))
}

/// Open work the hub starts nothing for, so the schedule's check-ins open
/// (a project with no open work is passed over).
fn open_work(w: &mut World, project: &ProjectId) -> OutcomeId {
    let outcome = w.outcome(project, "The backlog");
    let workhorse = w.project_role(project, ProjectRole::Workhorse);
    let mut file = item_under(&outcome, "Keep the lights on");
    file.holder = Some(Holder::Agent { role: Some(workhorse) });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file);
    outcome
}

struct Desk {
    w: World,
    launch: ProjectId,
    hive: ThreadId,
    outcome: OutcomeId,
    assistant: ThreadId,
    /// A sealed project, with its own Hive.
    vault: ProjectId,
}

fn desk() -> Desk {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let assistant = imessage(&mut w);
    open_work(&mut w, &launch);
    let vault = w.project("Client A");
    seal(&mut w, &vault, "Client A's");
    w.hive(&vault);
    open_work(&mut w, &vault);
    scheduled(&mut w, &launch);
    scheduled(&mut w, &vault);
    Desk { w, launch, hive, outcome, assistant, vault }
}

/// A helper of the owner's assistant started in `project`: untagged, the
/// project's work, until it moves out to Home, where it is the owner's own
/// (held from work) by its parent (`assistant::contain_helper`).
fn owners_helper_in(w: &mut World, assistant: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: assistant.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let row = w.store.find::<Thread>(helper.as_str()).unwrap().unwrap();
    assert_eq!(row.project.as_ref(), Some(project), "the premise: started in the project");
    assert!(row.assistant.is_none(), "the premise: untagged, the project's work");
    helper
}

// ------------------------------------------------- merged drafts' threads

/// A draft merged from a thread that is later held from work (a helper of
/// the owner's assistant, moved back out of the project) hides the whole
/// ask from the project's digest: its open asks, raised and answered.
#[test]
fn a_merged_draft_whose_thread_is_held_hides_the_ask() {
    let Desk { mut w, launch, assistant, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let helper = owners_helper_in(&mut w, &assistant, &launch, "Dinner notes");
    let ask = merged(&mut w, &first, Some(&helper), None, "Robin");
    shown(&w, &launch, &ask, None, "the premise: both threads are the project's work");

    move_to(&mut w, &helper, None);
    hidden(&w, &launch, &ask, None, "merged from a held thread");
    let told = scheduled(&mut w, &launch);
    assert!(!told.contains(ask.as_str()), "{told}");
    answer_all(&mut w, &ask);
    assert!(!answered_in(&w, &launch, &ask), "never counted as answered either");
}

/// Across a sealed wall either way: a draft merged from a thread later
/// moved into a sealed project hides the ask from the open project; one
/// filed under a project later sealed, merged from a thread now open, is
/// hidden from that sealed project's own digest.
#[test]
fn a_merged_draft_across_a_sealed_wall_hides_the_ask_either_way() {
    let Desk { mut w, launch, vault, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let second = w.discussion(&launch, "The invoice");
    let ask = merged(&mut w, &first, Some(&second), None, "Robin");
    shown(&w, &launch, &ask, None, "the premise");
    move_to(&mut w, &second, Some(&vault));
    hidden(&w, &launch, &ask, None, "merged from a sealed thread");
    answer_all(&mut w, &ask);
    assert!(!answered_in(&w, &launch, &ask));

    // The other way: drafts of a project that is sealed later.
    let autumn = w.project("Autumn fair");
    w.hive(&autumn);
    open_work(&mut w, &autumn);
    scheduled(&mut w, &autumn);
    let stalls = w.discussion(&autumn, "Stalls");
    let orchard = w.discussion(&autumn, "Orchard");
    let theirs = merged(&mut w, &stalls, Some(&orchard), None, "Kai");
    shown(&w, &autumn, &theirs, None, "the premise");
    move_to(&mut w, &orchard, Some(&launch));
    seal(&mut w, &autumn, "Autumn's");
    assert_eq!(w.ask(&theirs).project.as_ref(), Some(&autumn), "filed under the sealed project");
    hidden(&w, &autumn, &theirs, None, "sealed project: merged from an open thread");
}

/// A draft merged from a thread that is gone: whose it was cannot be told,
/// so the ask is hidden even though it is filed under the project.
#[test]
fn a_merged_draft_whose_thread_is_gone_fails_closed() {
    let Desk { mut w, launch, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let second = w.discussion(&launch, "The invoice");
    let ask = merged(&mut w, &first, Some(&second), None, "Robin");
    shown(&w, &launch, &ask, None, "the premise");
    remove(&mut w, &second);
    assert_eq!(w.ask(&ask).state, AskState::Open, "the premise: the ask stays open");
    assert_eq!(w.ask(&ask).project.as_ref(), Some(&launch));
    hidden(&w, &launch, &ask, None, "merged from a gone thread");
}

// ---------------------------------------------------------- items' owners

/// An ask raised by no thread, on a project item owed by a thread the
/// project's work does not see (the owner's assistant's, a contact's
/// conversation, one moved behind a sealed wall), is hidden. One whose
/// owing thread was removed is still the project's.
#[test]
fn an_ask_on_an_item_owed_by_an_unseen_thread_is_hidden() {
    let Desk { mut w, launch, assistant, vault, .. } = desk();

    let helper = owners_helper_in(&mut w, &assistant, &launch, "Dinner notes");
    let his = owed_by(&mut w, &helper, "Book the dinner");
    let on_his = members_ask(&mut w, &his, "Book it?");
    shown(&w, &launch, &on_his, None, "the premise");
    move_to(&mut w, &helper, None);
    hidden(&w, &launch, &on_his, None, "an item the owner's assistant's thread owes");

    let dana = contact(&mut w, "Dana", DANA_PHONE, 2);
    move_to(&mut w, &dana, Some(&launch));
    let hers = owed_by(&mut w, &dana, "Dana's order");
    let on_hers = members_ask(&mut w, &hers, "Order it?");
    hidden(&w, &launch, &on_hers, None, "an item a contact's conversation owes");

    let sealed = w.discussion(&launch, "Client brief");
    let brief = owed_by(&mut w, &sealed, "Write the brief");
    let on_brief = members_ask(&mut w, &brief, "Send the brief?");
    shown(&w, &launch, &on_brief, None, "the premise");
    move_to(&mut w, &sealed, Some(&vault));
    assert_eq!(w.item(&brief).project.as_ref(), Some(&launch), "the item stays the project's");
    hidden(&w, &launch, &on_brief, None, "an item a sealed thread owes");

    // Positive control: its owing thread removed, the item is the project's.
    let gone = w.discussion(&launch, "Old notes");
    let notes = owed_by(&mut w, &gone, "Tidy the notes");
    let on_notes = members_ask(&mut w, &notes, "Tidy them?");
    remove(&mut w, &gone);
    assert_eq!(w.ask(&on_notes).state, AskState::Open, "the premise: the ask stays open");
    shown(&w, &launch, &on_notes, None, "an item whose owing thread was removed");
}

/// A merged draft's item, and the item a draft closes once sent
/// (`Draft.then`), are read as the ask's own item is.
#[test]
fn merged_items_and_draft_then_items_are_read_too() {
    let Desk { mut w, launch, assistant, vault, .. } = desk();
    let first = w.discussion(&launch, "The announcement");

    let helper = owners_helper_in(&mut w, &assistant, &launch, "Dinner notes");
    let his = owed_by(&mut w, &helper, "Book the dinner");
    let ask = merged(&mut w, &first, None, Some(&his), "Robin");
    shown(&w, &launch, &ask, None, "the premise");
    move_to(&mut w, &helper, None);
    hidden(&w, &launch, &ask, None, "a merged draft's item a held thread owes");

    let sealed = w.discussion(&launch, "Client brief");
    let brief = owed_by(&mut w, &sealed, "Write the brief");
    let other = w.discussion(&launch, "The invoice");
    let theirs = merged(&mut w, &other, None, Some(&brief), "Kai");
    shown(&w, &launch, &theirs, None, "the premise");
    move_to(&mut w, &sealed, Some(&vault));
    hidden(&w, &launch, &theirs, None, "a merged draft's item a sealed thread owes");

    let helper_too = owners_helper_in(&mut w, &assistant, &launch, "Gift notes");
    let gift = owed_by(&mut w, &helper_too, "Send the gift");
    let then = draft_for(&mut w, Some(&first), None, "Sam", Some(&gift)).id;
    assert_eq!(w.ask(&then).project.as_ref(), Some(&launch));
    shown(&w, &launch, &then, None, "the premise");
    move_to(&mut w, &helper_too, None);
    hidden(&w, &launch, &then, None, "a draft closing an item a held thread owes");
}

// ---------------------------------------------------------------- caller

/// Read for a caller: it sees every thread a draft was merged from and
/// each live thread owing an item the ask names, or the ask is not named.
#[test]
fn a_caller_sees_every_merged_thread_and_live_item_owner() {
    let Desk { mut w, launch, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let second = w.discussion(&launch, "The invoice");
    let ask = merged(&mut w, &first, Some(&second), None, "Robin");
    let all: &dyn Fn(&ThreadId) -> bool = &|_: &ThreadId| true;
    shown(&w, &launch, &ask, Some(all), "a caller that sees both");
    let not_second: &dyn Fn(&ThreadId) -> bool = &|t: &ThreadId| t != &second;
    hidden(&w, &launch, &ask, Some(not_second), "a caller that does not see the merged thread");

    let owner = w.discussion(&launch, "Print notes");
    let item = owed_by(&mut w, &owner, "Print the kit");
    let on_item = members_ask(&mut w, &item, "Print it?");
    let by_first = ask_by(&mut w, &first, Some(&item), "Which paper?");
    shown(&w, &launch, &on_item, Some(all), "a caller that sees the owner");
    shown(&w, &launch, &by_first, Some(all), "a caller that sees the owner");
    let not_owner: &dyn Fn(&ThreadId) -> bool = &|t: &ThreadId| t != &owner;
    hidden(&w, &launch, &on_item, Some(not_owner), "asked by no thread, the item's owner not seen");
    hidden(&w, &launch, &by_first, Some(not_owner), "asked by a seen thread, the item's owner not seen");
    shown(&w, &launch, &ask, Some(not_owner), "the merged ask names neither");
}

// ----------------------------------------------------------------- micro

/// A new ask for Hive the project's work sees still opens a micro check-in
/// naming it (`check_in_ops::micro_ask_for_hive` reads `AskSight`).
#[test]
fn a_seen_ask_for_hive_still_opens_a_micro_check_in() {
    let Desk { mut w, launch, outcome, .. } = desk();
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut file = item_under(&outcome, "Print the kit");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    drain(&mut w, &launch);
    w.pass(HOUR);
    let applied = w.ok(World::agent(&worker), raising(Some(&worker), Some(&item), "Which paper stock?", approve()));
    let ask = raised(&applied);
    assert!(ask.for_hive.is_some(), "a worker's ask goes to Hive");
    let micro = events_of(&applied.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "{:?}", applied.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(micro[0].detail["trigger"], "ask_for_hive");
}

// ---------------------------------------------------------------- ledger

fn tracking(project: Option<&ProjectId>, asks: &[(&AskId, &str)]) -> Command {
    Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
        project: project.cloned(),
        pending_asks: Some(asks.iter().map(|(ask, note)| CheckInPendingAskInput { ask: (*ask).clone(), note: (*note).into(), recorded_at: () }).collect()),
        ..Default::default()
    })
}

fn pending(w: &World, project: &ProjectId) -> Vec<CheckInPendingAsk> {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_ledger.pending_asks
}

fn ids(pending: &[CheckInPendingAsk]) -> Vec<AskId> {
    pending.iter().map(|p| p.ask.clone()).collect()
}

/// The `Waiting on asks` line of a digest, if it says one.
fn waiting_line(digest: &str) -> Option<&str> {
    digest.lines().find_map(|l| l.strip_prefix("  Waiting on asks: "))
}

fn read_alike(kept: &Rejected, kept_id: &str, missing: &Rejected, what: &str) {
    for (refused, id) in [(kept, kept_id), (missing, GHOST_ASK)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, RowKind::Ask, "{what}: {refused:?}");
                assert_eq!(row.id, id, "{what}");
            }
            other => panic!("{what}: refused as {other:?}, not as no ask"),
        }
    }
    assert_eq!(format!("{kept} | {kept:?}").replace(kept_id, "<id>"), format!("{missing} | {missing:?}").replace(GHOST_ASK, "<id>"), "{what}: read apart");
}

/// The ledger's tracked asks are named in the digest only when seen; a
/// Hive replacing them keeps the member's it is kept from, with their
/// notes and times, and is bounded by what it names alone.
#[test]
fn tracked_asks_are_read_as_open_asks_are_and_hive_keeps_the_members_hidden_ones() {
    let Desk { mut w, launch, hive, outcome, assistant, .. } = desk();
    let (item, _) = w.file(World::agent(&hive), item_under(&outcome, "Print the kit"));
    let held = ask_by(&mut w, &assistant, Some(&item), "Print the menus too?");
    assert_eq!(w.ask(&held).project.as_ref(), Some(&launch), "the premise: filed under the project");
    let seen = ask_by(&mut w, &hive, None, "May we print?");
    let seen_too = ask_by(&mut w, &hive, None, "May we post?");

    // The member tracks the held ask and a seen one.
    w.ok(w.member(), tracking(Some(&launch), &[(&held, "the owner's own"), (&seen, "the printer")]));
    let (digest, text, json) = read(&w, &launch, None);
    assert_eq!(ids(&digest.ledger.pending_asks), std::slice::from_ref(&seen));
    assert!(!text.contains(held.as_str()) && !json.contains(held.as_str()), "{text}");
    assert_eq!(waiting_line(&text), Some(format!("`{seen}` the printer").as_str()), "{text}");
    let told = scheduled(&mut w, &launch);
    assert_eq!(waiting_line(&told), Some(format!("`{seen}` the printer").as_str()), "{told}");
    assert!(!told.contains(held.as_str()), "{told}");
    let stored = pending(&w, &launch);
    let held_entry = stored.iter().find(|p| p.ask == held).cloned().expect("the member's stays stored");

    // Only the held one tracked: none said, no line.
    w.ok(w.member(), tracking(Some(&launch), &[(&held, "the owner's own")]));
    let (digest, text, _) = read(&w, &launch, None);
    assert!(digest.ledger.pending_asks.is_empty());
    assert_eq!(waiting_line(&text), None, "{text}");
    let told = scheduled(&mut w, &launch);
    assert_eq!(waiting_line(&told), None, "{told}");
    w.ok(w.member(), tracking(Some(&launch), &[(&held, "the owner's own"), (&seen, "the printer")]));
    assert_eq!(pending(&w, &launch)[0], held_entry, "the member's own keeps its time");

    // Hive replaces what it sees; the member's held one stays as it was.
    w.pass(MINUTE);
    w.ok(World::agent(&hive), tracking(None, &[(&seen_too, "the post")]));
    let stored = pending(&w, &launch);
    assert_eq!(ids(&stored), [seen_too.clone(), held.clone()]);
    assert_eq!(stored[1], held_entry, "its note and time kept");
    w.ok(World::agent(&hive), tracking(None, &[]));
    assert_eq!(pending(&w, &launch), std::slice::from_ref(&held_entry));

    // Bounded by what Hive names alone: the hidden one is never counted.
    let many: Vec<AskId> = (0..=CHECK_IN_PENDING_ASKS_MOST).map(|n| ask_by(&mut w, &hive, None, &format!("Print run {n}?"))).collect();
    let most: Vec<(&AskId, &str)> = many.iter().take(CHECK_IN_PENDING_ASKS_MOST).map(|a| (a, "")).collect();
    w.ok(World::agent(&hive), tracking(None, &most));
    assert_eq!(pending(&w, &launch).len(), CHECK_IN_PENDING_ASKS_MOST + 1);
    let (digest, _, _) = read(&w, &launch, None);
    assert_eq!(digest.ledger.pending_asks.len(), CHECK_IN_PENDING_ASKS_MOST);
    let over: Vec<(&AskId, &str)> = many.iter().map(|a| (a, "")).collect();
    let refused = w.refused(World::agent(&hive), tracking(None, &over));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(pending(&w, &launch).len(), CHECK_IN_PENDING_ASKS_MOST + 1, "left as it was");

    // Naming the member's held one still reads as a ghost, the ledger as it was.
    let before = pending(&w, &launch);
    let ghost: AskId = GHOST_ASK.parse().unwrap();
    let gone = w.refused(World::agent(&hive), tracking(None, &[(&ghost, "")]));
    let kept = w.refused(World::agent(&hive), tracking(None, &[(&held, "")]));
    read_alike(&kept, held.as_str(), &gone, "Hive names the member's held ask");
    assert_eq!(pending(&w, &launch), before);

    // The member replaces the whole list.
    w.ok(w.member(), tracking(Some(&launch), &[]));
    assert!(pending(&w, &launch).is_empty());

    // Answered, the held one is let go as the next check-in opens.
    w.ok(w.member(), tracking(Some(&launch), &[(&held, "the owner's own")]));
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: held.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
    scheduled(&mut w, &launch);
    assert!(pending(&w, &launch).is_empty());
}

// ------------------------------------------------------ positive controls

/// The project's own asks (Hive's, a worker's, the member's), an ask
/// merged from two of its threads, and a sealed project's own asks in its
/// own digest are all still named: open, raised and tracked.
#[test]
fn the_projects_own_asks_are_still_named() {
    let Desk { mut w, launch, hive, outcome, vault, .. } = desk();
    let (item, _) = w.file(World::agent(&hive), item_under(&outcome, "Print the kit"));
    let hives = ask_by(&mut w, &hive, None, "May we print?");
    let worker = w.thread(Some(&launch), "Print quotes");
    let workers = ask_by(&mut w, &worker, Some(&item), "Which printer?");
    let members = members_ask(&mut w, &item, "Print it now?");
    let first = w.discussion(&launch, "The announcement");
    let second = w.discussion(&launch, "The invoice");
    let both = merged(&mut w, &first, Some(&second), None, "Robin");
    for (what, ask) in [("Hive's", &hives), ("a worker's", &workers), ("the member's", &members), ("merged from two of its threads", &both)] {
        shown(&w, &launch, ask, None, what);
    }
    w.ok(World::agent(&hive), tracking(None, &[(&hives, "the printer"), (&both, "the post")]));
    let told = scheduled(&mut w, &launch);
    assert_eq!(waiting_line(&told), Some(format!("`{hives}` the printer; `{both}` the post").as_str()), "{told}");

    let vault_hive = w.hive(&vault);
    let inside = w.discussion(&vault, "Client work");
    let theirs = ask_by(&mut w, &inside, None, "Which clause?");
    let a = w.discussion(&vault, "Contract");
    let b = w.discussion(&vault, "Invoice");
    let their_merged = merged(&mut w, &a, Some(&b), None, "Kai");
    shown(&w, &vault, &theirs, None, "a sealed project's own ask");
    shown(&w, &vault, &their_merged, None, "a sealed project's own merged ask");
    w.ok(World::agent(&vault_hive), tracking(None, &[(&theirs, "")]));
    let (digest, _, _) = read(&w, &vault, None);
    assert_eq!(ids(&digest.ledger.pending_asks), std::slice::from_ref(&theirs));
    answer_all(&mut w, &theirs);
    assert!(answered_in(&w, &vault, &theirs));
}

// ------------------------------------------------------- Step 4 (Review 1)

/// Answered since the last check-in, an ask the digest leaves out for an
/// item it names is never counted as answered either: one on an item a
/// held thread owes, one with a merged draft's item a held thread owes, and
/// a draft closing such an item once sent. One the project's work sees is.
#[test]
fn answered_asks_left_out_for_their_items_are_never_counted() {
    let Desk { mut w, launch, assistant, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let helper = owners_helper_in(&mut w, &assistant, &launch, "Dinner notes");
    let owed = owed_by(&mut w, &helper, "Book the dinner");
    let table = owed_by(&mut w, &helper, "Book the table");
    let gift = owed_by(&mut w, &helper, "Send the gift");
    let on_item = members_ask(&mut w, &owed, "Book it?");
    let with_item = merged(&mut w, &first, None, Some(&table), "Robin");
    let closing = draft_for(&mut w, Some(&first), None, "Sam", Some(&gift)).id;
    let seen = ask_by(&mut w, &first, None, "May we print?");
    let left_out = [("on an item a held thread owes", &on_item), ("a merged draft's item a held thread owes", &with_item), ("a draft closing an item a held thread owes", &closing)];
    for (what, ask) in left_out {
        shown(&w, &launch, ask, None, &format!("the premise: {what}"));
    }

    move_to(&mut w, &helper, None);
    for ask in [&on_item, &with_item, &closing, &seen] {
        answer_all(&mut w, ask);
    }
    for (what, ask) in left_out {
        assert!(!answered_in(&w, &launch, ask), "{what}: counted as answered");
        hidden(&w, &launch, ask, None, what);
    }
    assert!(answered_in(&w, &launch, &seen), "the project's own answered ask is counted");
}

/// A merged draft's item moved into a sealed project hides the ask from
/// the open project's digest, whether that draft came from one of its
/// threads or from none.
#[test]
fn a_merged_drafts_item_in_a_sealed_project_hides_the_ask() {
    let Desk { mut w, launch, outcome, vault, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let second = w.discussion(&launch, "The invoice");
    let (flyers, _) = w.file(w.member(), item_under(&outcome, "Print the flyers"));
    let (posters, _) = w.file(w.member(), item_under(&outcome, "Print the posters"));
    let from_none = merged(&mut w, &first, None, Some(&flyers), "Robin");
    let from_thread = merged(&mut w, &first, Some(&second), Some(&posters), "Kai");
    for ask in [&from_none, &from_thread] {
        shown(&w, &launch, ask, None, "the premise");
    }
    for item in [&flyers, &posters] {
        w.ok(w.member(), Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(vault.clone()), rank: None }));
        assert_eq!(w.item(item).project.as_ref(), Some(&vault), "the premise: moved into the sealed project");
    }
    for (what, ask) in [("merged with no thread", &from_none), ("merged from an open thread", &from_thread)] {
        assert_eq!(w.ask(ask).project.as_ref(), Some(&launch), "{what}: still filed under the open project");
        hidden(&w, &launch, ask, None, what);
    }
}

/// A setting an ask would change that names a project later sealed (its
/// reach, `ask_sealed_for` across the wall) hides the ask from the open
/// project's digest, though the Hive thread that asked is its own.
#[test]
fn a_setting_naming_a_project_later_sealed_hides_the_ask() {
    let Desk { mut w, launch, hive, .. } = desk();
    let autumn = w.project("Autumn fair");
    w.account("Shared key");
    let reach = Reach { projects: ProjectReach::Only { projects: vec![autumn.clone()] }, ..Reach::nowhere() };
    let applied = w.ok(World::agent(&hive), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Account { account: "Shared key".into() }, reach: Some(reach), force: false }));
    let ask = raised(&applied);
    assert_eq!(ask.thread.as_ref(), Some(&hive), "the premise: Hive asked it");
    assert_eq!(ask.project.as_ref(), Some(&launch), "the premise: filed under the open project");
    assert!(matches!(&ask.parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. }), "{:?}", ask.parts[0].spec);
    shown(&w, &launch, &ask.id, None, "the premise: before the wall");

    seal(&mut w, &autumn, "Autumn's");
    hidden(&w, &launch, &ask.id, None, "a setting naming a sealed project");
}

/// A tracked ask that turns unseen (a merged draft's thread removed, or
/// held) is kept when Hive replaces the list, and left out of the digest;
/// Hive naming it is refused as a ghost is, word for word, the ledger as it
/// was. Another open project's seen ask is still not this project's.
#[test]
fn a_tracked_ask_that_turns_unseen_is_kept_and_refused_when_named() {
    let Desk { mut w, launch, hive, assistant, .. } = desk();
    let first = w.discussion(&launch, "The announcement");
    let second = w.discussion(&launch, "The invoice");
    let gone = merged(&mut w, &first, Some(&second), None, "Robin");
    let helper = owners_helper_in(&mut w, &assistant, &launch, "Dinner notes");
    let held = merged(&mut w, &first, Some(&helper), None, "Kai");
    let seen = ask_by(&mut w, &hive, None, "May we print?");
    w.ok(World::agent(&hive), tracking(None, &[(&gone, "the post"), (&held, "the dinner"), (&seen, "the printer")]));
    let before = pending(&w, &launch);
    assert_eq!(ids(&before), [gone.clone(), held.clone(), seen.clone()]);

    remove(&mut w, &second);
    assert_eq!(w.ask(&gone).state, AskState::Open, "the premise: the merged ask stays open");
    move_to(&mut w, &helper, None);
    let (digest, text, _) = read(&w, &launch, None);
    assert_eq!(ids(&digest.ledger.pending_asks), std::slice::from_ref(&seen));
    assert!(!text.contains(gone.as_str()) && !text.contains(held.as_str()), "{text}");

    let ghost: AskId = GHOST_ASK.parse().unwrap();
    let missing = w.refused(World::agent(&hive), tracking(None, &[(&ghost, "")]));
    for (what, ask) in [("merged from a removed thread", &gone), ("merged from a held thread", &held)] {
        let kept = w.refused(World::agent(&hive), tracking(None, &[(ask, "")]));
        read_alike(&kept, ask.as_str(), &missing, what);
        let behind = w.refused(World::agent(&hive), tracking(None, &[(&seen, ""), (ask, "")]));
        read_alike(&behind, ask.as_str(), &missing, &format!("{what}, behind a seen one"));
        assert_eq!(pending(&w, &launch), before, "{what}: the ledger is left as it was");
    }

    let autumn = w.project("Autumn fair");
    let stalls = w.thread(Some(&autumn), "Stalls");
    let elsewhere = ask_by(&mut w, &stalls, None, "Which orchard?");
    let refused = w.refused(World::agent(&hive), tracking(None, &[(&elsewhere, "")]));
    assert!(matches!(refused, Rejected::Invalid { .. }), "another open project's seen ask: {refused:?}");

    w.ok(World::agent(&hive), tracking(None, &[]));
    assert_eq!(pending(&w, &launch), before[..2].to_vec(), "the two it no longer sees are kept as they were");
    let (digest, text, _) = read(&w, &launch, None);
    assert!(digest.ledger.pending_asks.is_empty());
    assert!(waiting_line(&text).is_none(), "{text}");
}

/// An ask the project's work does not see (merged from a thread behind a
/// sealed wall, or from one of the owner's assistant's) is never named to
/// refresh nor kept as named, and never wakes a quiet project; one it sees
/// does. Read for a caller, only the asks that caller sees are named.
#[test]
fn an_unseen_ask_is_never_due_a_refresh_and_wakes_no_quiet_project() {
    let mut w = World::new();
    let assistant = imessage(&mut w);
    let vault = w.project("Client A");
    seal(&mut w, &vault, "Client A's");
    let quiet = w.project("Quiet");
    let hive = w.hive(&quiet);
    let first = w.discussion(&quiet, "The announcement");
    let walled = w.discussion(&quiet, "The invoice");
    let helper = owners_helper_in(&mut w, &assistant, &quiet, "Dinner notes");
    // Raised by the threads themselves: the member's own are never due.
    let role = w.project_role(&quiet, ProjectRole::Hive);
    w.ok(w.member(), serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": role, "drafts_outward": true } })).unwrap());
    let both = |w: &mut World, second: &ThreadId, to: &str| -> AskId {
        let [a, b] = [&first, second].map(|by| {
            w.pass(MINUTE);
            raised(&w.ok(World::agent(by), raising(Some(by), None, "To send", draft(to, "The kit is ready.", None)))).id
        });
        assert_eq!(a, b, "the premise: the drafts are one ask");
        a
    };
    let sealed = both(&mut w, &walled, "Robin");
    let private = both(&mut w, &helper, "Kai");
    drain(&mut w, &quiet);
    let due = |w: &World, caller: Option<&dyn Fn(&ThreadId) -> bool>| -> Vec<AskId> { read(w, &quiet, caller).0.asks_to_refresh.into_iter().map(|a| a.ask).collect() };
    let began = w.now;
    w.now = began + ASK_REFRESH_AGE_MS;
    assert_eq!(due(&w, None), [sealed.clone(), private.clone()], "the premise: seen, both are due");

    w.now = began;
    move_to(&mut w, &walled, Some(&vault));
    move_to(&mut w, &helper, None);
    drain(&mut w, &quiet);
    let opened = |w: &mut World| events_of(&w.tick(), EventKind::ProjectHiveCheckedIn).iter().filter(|e| e.row.id == quiet.as_str()).count();
    for hours in [1, 12, 13, 23] {
        w.now = began + hours * HOUR;
        assert_eq!(opened(&mut w), 0, "at {hours}h: no wake");
        let (digest, text, json) = read(&w, &quiet, None);
        assert_eq!(digest.asks_to_refresh_count, 0, "{text}");
        for ask in [&sealed, &private] {
            assert!(!text.contains(ask.as_str()) && !json.contains(ask.as_str()), "at {hours}h: {ask}: {text}");
        }
    }

    // Positive control: one it sees, asked 12 hours before.
    let seen = ask_by(&mut w, &hive, None, "May we print?");
    drain(&mut w, &quiet);
    w.pass(ASK_REFRESH_AGE_MS);
    assert_eq!(due(&w, None), std::slice::from_ref(&seen));
    let blind = |thread: &ThreadId| thread != &hive;
    assert!(due(&w, Some(&blind)).is_empty(), "a caller that does not see its thread");
    assert_eq!(opened(&mut w), 1, "it wakes the project");
    let row = w.store.find::<Project>(quiet.as_str()).unwrap().unwrap();
    assert_eq!(row.check_in_ask_refreshed_at.keys().collect::<Vec<_>>(), [&seen], "only what was named is kept");
    let told = serde_json::to_string(&check_in_thread(&w, &quiet).queued).unwrap();
    assert!(told.contains(seen.as_str()) && !told.contains(sealed.as_str()) && !told.contains(private.as_str()), "{told}");
}

// ----------------------------------------------------- who an ask goes to

/// An ask the owner's assistant raises about a project's item goes to the
/// member, never to that project's Hive (`hive_sees`), whose digest does
/// not name it: no check-in is woken for an ask nobody there can answer.
/// One the project's own worker raises about the same item is Hive's, and
/// its digest names it.
#[test]
fn an_assistants_ask_about_a_project_item_is_the_members_never_hives() {
    let Desk { mut w, launch, outcome, assistant, .. } = desk();
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let his = ask_by(&mut w, &assistant, Some(&item), "Book the private dinner?");
    let row = w.ask(&his);
    assert_eq!(row.project.as_ref(), Some(&launch), "the premise: the project's by its item");
    assert_eq!((row.for_hive.as_ref(), row.via.as_ref()), (None, None), "the member's: {row:?}");
    hidden(&w, &launch, &his, None, "raised in the assistant's conversation");

    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread_in(&launch, &workhorse, "Printer");
    let ours = ask_by(&mut w, &worker, Some(&item), "Print it on the heavy stock?");
    assert!(w.ask(&ours).for_hive.is_some(), "the control: the project's own work asks its Hive");
    shown(&w, &launch, &ours, None, "the control");
}
