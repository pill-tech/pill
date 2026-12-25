//! A project's check-in ledger holds items back (`check_in_ledger.holds`),
//! and the member may hold one the project's work cannot see: owed by one
//! of the assistant's conversations (a helper of the owner's assistant
//! moved out, a contact's conversation) or by a thread since moved behind
//! a sealed wall. The check-in digest names only the holds on items the
//! project's work sees (and, read for a caller, whose owing thread the
//! caller sees too): `ledger.holds`, the `Held` line and each ready item's
//! `held`. A Hive keeping the ledger can neither name such a hold's item
//! (refused as a ghost is, ahead of its project, state or words), let go
//! of it, nor count it against the most. The project's row keeps every
//! hold, the next periodic check-in counting them down as before.
//!
//! `itm_01M9TY43TXEP5G9B3RCQ0WVQMN` (`#12878` M3).
//!
//! Run with `cargo test -p pill-record --test check_in_sight check_in_hold_sight::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, CHECK_IN, CHECK_IN_LINE, DIGEST_HEAD, EVENT_COALESCE_MS, TOLD};

const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const DANA_PHONE: &str = "+1 555 0123";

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

fn move_to(w: &mut World, thread: &ThreadId, project: Option<&ProjectId>) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() }));
    assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.as_ref(), project, "moved");
}

fn seal(w: &mut World, project: &ProjectId, name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// An open, unclaimed item in `thread`'s project that `thread` owes, filed
/// by the member: one a hold may be placed on, ready to place (held for
/// any role, never started by the hub on its own).
fn owed_by(w: &mut World, thread: &ThreadId, title: &str) -> ItemId {
    let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let row = w.item(&item);
    assert_eq!(row.thread.as_ref(), Some(thread));
    assert!(row.state == ItemState::Open && row.claim.is_none(), "the premise: open and unclaimed: {row:?}");
    item
}

/// A ready item of the project's own work: held for its workhorse, which
/// the hub never starts on its own.
fn ready_work(w: &mut World, project: &ProjectId, outcome: &OutcomeId, title: &str) -> ItemId {
    let workhorse = w.project_role(project, ProjectRole::Workhorse);
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(workhorse) });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
}

/// A helper of the owner's assistant started in `project`: the project's
/// work until it moves out to Home, where it is the owner's own.
fn owners_helper_in(w: &mut World, assistant: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: assistant.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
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
/// row, its words, and the row as JSON.
fn read(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>) -> (CheckInDigest, String, String) {
    let (digest, text) = w.store.check_in_digest(project, w.now, caller, Some(&pill_record::ReadGate::open())).unwrap();
    let json = serde_json::to_string(&digest).unwrap();
    (digest, text, json)
}

/// The `Held` line of a digest, if it says one.
fn held_line(digest: &str) -> Option<&str> {
    digest.lines().find_map(|l| l.strip_prefix("  Held: "))
}

fn held_ids(holds: &[CheckInHold]) -> Vec<ItemId> {
    holds.iter().map(|h| h.item.clone()).collect()
}

fn stored(w: &World, project: &ProjectId) -> Vec<CheckInHold> {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_ledger.holds
}

fn holding(project: Option<&ProjectId>, upsert: &[(&ItemId, &str, &str)], remove: &[&ItemId]) -> Command {
    Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
        project: project.cloned(),
        upsert_holds: (!upsert.is_empty()).then(|| upsert.iter().map(|(item, reason, recheck)| CheckInHoldInput { item: (*item).clone(), reason: (*reason).into(), recheck_condition: (*recheck).into(), release_item: None, remaining_check_ins: (), updated_at: () }).collect()),
        remove_holds: (!remove.is_empty()).then(|| remove.iter().map(|item| (*item).clone()).collect()),
        ..Default::default()
    })
}

fn reason(what: &str) -> String {
    format!("waits on the {what} decision")
}

fn recheck(what: &str) -> String {
    format!("once the {what} is settled")
}

/// The member holds `item` for `what`'s words.
fn hold(w: &mut World, project: &ProjectId, item: &ItemId, what: &str) {
    w.ok(w.member(), holding(Some(project), &[(item, &reason(what), &recheck(what))], &[]));
}

/// Neither words nor anything of a hold on `item` (for `what`) is told:
/// not in `ledger.holds`, the `Held` line, a ready item's `held`, or
/// anywhere its reason or recheck condition could be read.
fn hold_hidden(digest: &CheckInDigest, text: &str, json: &str, item: &ItemId, what: &str, who: &str) {
    assert!(!digest.ledger.holds.iter().any(|h| &h.item == item), "{who}: {what}'s hold is in the ledger: {json}");
    assert!(!held_line(text).is_some_and(|line| line.contains(item.as_str())), "{who}: {what}'s hold is on the Held line: {text}");
    for ready in &digest.ready {
        if &ready.item == item {
            assert_eq!(ready.held, None, "{who}: {what} is told held among the ready items: {text}");
        }
    }
    for words in [reason(what), recheck(what)] {
        assert!(!text.contains(&words), "{who}: {what}'s words in the digest: {text}");
        assert!(!json.contains(&words), "{who}: {what}'s words in the digest's row: {json}");
    }
}

fn hold_shown(digest: &CheckInDigest, text: &str, item: &ItemId, what: &str, who: &str) {
    let hold = digest.ledger.holds.iter().find(|h| &h.item == item).unwrap_or_else(|| panic!("{who}: {what}'s hold is not in the ledger: {text}"));
    assert_eq!(hold.reason, reason(what), "{who}");
    let line = held_line(text).unwrap_or_else(|| panic!("{who}: no Held line: {text}"));
    assert!(line.contains(item.as_str()) && line.contains(&reason(what)), "{who}: {what} is not on the Held line: {line}");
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
    ready_work(&mut w, &launch, &outcome, "Keep the lights on");
    let vault = w.project("Client A");
    seal(&mut w, &vault, "Client A's");
    w.hive(&vault);
    let vault_outcome = w.outcome(&vault, "The backlog");
    ready_work(&mut w, &vault, &vault_outcome, "Keep the vault's lights on");
    scheduled(&mut w, &launch);
    scheduled(&mut w, &vault);
    Desk { w, launch, hive, outcome, assistant, vault }
}

/// Items of the launch the member holds, each owed where the work cannot
/// see it, beside one of the project's own: (item, its words' name).
struct Held {
    seen: ItemId,
    his: ItemId,
    hers: ItemId,
    walled: ItemId,
}

fn held_from_work(d: &mut Desk) -> Held {
    let Desk { w, launch, outcome, assistant, vault, .. } = d;
    let seen = ready_work(w, launch, outcome, "Print the kit");
    // The owner's helper, moved out of the project: the owner's own.
    let helper = owners_helper_in(w, assistant, launch, "Dinner notes");
    let his = owed_by(w, &helper, "Book the dinner");
    // A contact's conversation in the project.
    let dana = contact(w, "Dana", DANA_PHONE, 2);
    move_to(w, &dana, Some(&*launch));
    let hers = owed_by(w, &dana, "Dana's order");
    // A thread of the project, moved behind a sealed wall.
    let brief = w.discussion(launch, "Client brief");
    let walled = owed_by(w, &brief, "Write the brief");
    for (item, what) in [(&seen, "seen"), (&his, "his"), (&hers, "hers"), (&walled, "walled")] {
        hold(w, launch, item, what);
    }
    move_to(w, &helper, None);
    move_to(w, &brief, Some(&*vault));
    for item in [&seen, &his, &hers, &walled] {
        let row = w.item(item);
        assert_eq!(row.project.as_ref(), Some(&*launch), "the premise: {item} stays the launch's");
        assert!(row.state == ItemState::Open && row.claim.is_none(), "the premise: {item} still held: {row:?}");
    }
    assert_eq!(held_ids(&stored(w, launch)), [seen.clone(), his.clone(), hers.clone(), walled.clone()], "the premise: every hold stored");
    Held { seen, his, hers, walled }
}

fn refused_as_no_item(refused: &Rejected, id: &str, what: &str) {
    match refused {
        Rejected::NotFound { row } => {
            assert_eq!(row.kind, RowKind::Item, "{what}: {refused:?}");
            assert_eq!(row.id, id, "{what}");
        }
        other => panic!("{what}: refused as {other:?}, not as no item"),
    }
}

/// `kept` (naming `kept_id`) reads word for word as `missing` (naming the
/// ghost item): no existence, state or words oracle.
fn read_alike(kept: &Rejected, kept_id: &str, missing: &Rejected, what: &str) {
    refused_as_no_item(kept, kept_id, what);
    refused_as_no_item(missing, GHOST_ITEM, what);
    assert_eq!(format!("{kept} | {kept:?}").replace(kept_id, "<id>"), format!("{missing} | {missing:?}").replace(GHOST_ITEM, "<id>"), "{what}: read apart");
}

// ---------------------------------------------------------------- digest

/// A hold on an item the project's work does not see is named nowhere in
/// its digest, read now or told to a scheduled check-in: not in
/// `ledger.holds`, the `Held` line, a ready item's `held`, nor its words.
/// The project's own hold is. The row keeps every hold, and the scheduled
/// check-in counts every one down, the hidden ones too.
#[test]
fn holds_on_items_the_work_does_not_see_are_left_out_of_the_digest() {
    let mut d = desk();
    let Held { seen, his, hers, walled } = held_from_work(&mut d);
    let Desk { mut w, launch, .. } = d;
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);
    let hidden = [(&his, "his"), (&hers, "hers"), (&walled, "walled")];

    let (digest, text, json) = read(&w, &launch, None);
    assert_eq!(held_ids(&digest.ledger.holds), std::slice::from_ref(&seen), "{text}");
    hold_shown(&digest, &text, &seen, "seen", "the work");
    let ready = digest.ready.iter().find(|r| r.item == seen).unwrap_or_else(|| panic!("the premise: the seen item is ready: {text}"));
    assert_eq!(ready.held.as_deref(), Some(reason("seen").as_str()), "the project's own hold is told on its ready item");
    for (item, what) in hidden {
        hold_hidden(&digest, &text, &json, item, what, "the work");
        // An item the work does not see is not among the ready items at
        // all (`check_in::BehindSight`), held or not.
        assert!(!digest.ready.iter().any(|r| &r.item == item), "{what} is among the ready items: {text}");
    }

    let told = scheduled(&mut w, &launch);
    let line = held_line(&told).unwrap_or_else(|| panic!("no Held line told: {told}"));
    assert!(line.contains(seen.as_str()), "{told}");
    for (item, what) in hidden {
        assert!(!line.contains(item.as_str()), "{what} told held: {told}");
        assert!(!told.contains(&reason(what)) && !told.contains(&recheck(what)), "{what}'s words told: {told}");
    }

    // Every hold kept and counted down alike (`open_periodic` untouched).
    let kept = stored(&w, &launch);
    assert_eq!(held_ids(&kept), [seen.clone(), his.clone(), hers.clone(), walled.clone()], "every hold is kept");
    assert!(kept.iter().all(|h| h.remaining_check_ins == CHECK_IN_HOLD_CHECK_INS - 1), "every hold counted down: {kept:?}");
}

/// Read for a caller (`project.check_in_state`), a hold is named only when
/// the caller sees the thread that owes its item too; the project's work
/// seeing it is not enough.
#[test]
fn read_for_a_caller_a_hold_is_named_only_where_the_caller_sees_its_owner() {
    let Desk { mut w, launch, outcome, .. } = desk();
    let print = w.discussion(&launch, "Print run");
    let theirs = owed_by(&mut w, &print, "Order the paper stock");
    let ours = ready_work(&mut w, &launch, &outcome, "Print the kit");
    hold(&mut w, &launch, &theirs, "theirs");
    hold(&mut w, &launch, &ours, "ours");

    let everyone = |_: &ThreadId| true;
    let (digest, text, _) = read(&w, &launch, Some(&everyone));
    hold_shown(&digest, &text, &theirs, "theirs", "a caller seeing every thread");
    hold_shown(&digest, &text, &ours, "ours", "a caller seeing every thread");

    let not_print = |thread: &ThreadId| thread != &print;
    let (digest, text, json) = read(&w, &launch, Some(&not_print));
    hold_hidden(&digest, &text, &json, &theirs, "theirs", "a caller not seeing the print run");
    hold_shown(&digest, &text, &ours, "ours", "a caller not seeing the print run");
}

// ---------------------------------------------------------------- ledger

/// A Hive naming a hold's item it does not see is refused as an item that
/// is not there, word for word, whatever that item's state or the hold's
/// words: never told it is another's, closed, or held in the same words.
/// One behind a seen one in the same call is refused the same, the ledger
/// left as it was. The member places and renews them as before.
#[test]
fn hive_naming_an_unseen_item_to_hold_reads_as_a_ghost() {
    let mut d = desk();
    let Held { seen, his, hers, walled } = held_from_work(&mut d);
    let Desk { mut w, launch, hive, outcome, vault, .. } = d;
    let ghost: ItemId = GHOST_ITEM.parse().unwrap();
    let before = stored(&w, &launch);
    let missing = w.refused(World::agent(&hive), holding(None, &[(&ghost, "new words", "a new condition")], &[]));
    refused_as_no_item(&missing, GHOST_ITEM, "a ghost");

    for (item, what) in [(&his, "his"), (&hers, "hers"), (&walled, "walled")] {
        // New words, the same words (no `conflict`), and behind a seen one.
        let fresh = w.refused(World::agent(&hive), holding(None, &[(item, "new words", "a new condition")], &[]));
        read_alike(&fresh, item.as_str(), &missing, &format!("{what}, new words"));
        let same = w.refused(World::agent(&hive), holding(None, &[(item, &reason(what), &recheck(what))], &[]));
        read_alike(&same, item.as_str(), &missing, &format!("{what}, the member's own words"));
        let behind = w.refused(World::agent(&hive), holding(None, &[(&seen, "new words", "a new condition"), (item, "new words", "a new condition")], &[]));
        read_alike(&behind, item.as_str(), &missing, &format!("{what}, behind a seen one"));
        assert_eq!(stored(&w, &launch), before, "{what}: the ledger is left as it was");
    }

    // An unseen item that is closed, or another project's, reads the same.
    let elsewhere = w.discussion(&launch, "Client invoice");
    let closed = owed_by(&mut w, &elsewhere, "Send the invoice");
    w.close(&closed, "sent");
    move_to(&mut w, &elsewhere, Some(&vault));
    let refused = w.refused(World::agent(&hive), holding(None, &[(&closed, "new words", "a new condition")], &[]));
    read_alike(&refused, closed.as_str(), &missing, "an unseen closed item");
    let vaults = w.discussion(&vault, "Vault notes");
    let theirs = owed_by(&mut w, &vaults, "The vault's own");
    let refused = w.refused(World::agent(&hive), holding(None, &[(&theirs, "new words", "a new condition")], &[]));
    read_alike(&refused, theirs.as_str(), &missing, "a sealed project's item");

    // Positive controls: a seen closed item is skipped as not open, a seen
    // item held in the same words as the same words (Wave 5C: left out,
    // never refused), new words renew it.
    let done = ready_work(&mut w, &launch, &outcome, "Already printed");
    w.close(&done, "printed");
    let skipped = w.ok(World::agent(&hive), holding(None, &[(&done, "new words", "a new condition")], &[])).output;
    assert_eq!(skipped, Output::LedgerSet { adjusted: vec![], skipped: vec![LedgerSkipped { item: done.clone(), why: "not_open".into() }] }, "a seen closed item");
    let skipped = w.ok(World::agent(&hive), holding(None, &[(&seen, &reason("seen"), &recheck("seen"))], &[])).output;
    assert_eq!(skipped, Output::LedgerSet { adjusted: vec![], skipped: vec![LedgerSkipped { item: seen.clone(), why: "same_words".into() }] }, "a seen item held in the same words");
    w.ok(World::agent(&hive), holding(None, &[(&seen, "new words", "a new condition")], &[]));
    assert_eq!(stored(&w, &launch).iter().find(|h| h.item == seen).unwrap().reason, "new words");

    // The member renews a hidden one with new words.
    w.ok(w.member(), holding(Some(&launch), &[(&walled, "the member's words", "the member's condition")], &[]));
    assert_eq!(stored(&w, &launch).iter().find(|h| h.item == walled).unwrap().reason, "the member's words");
}

/// A Hive letting go of holds it does not see lets go of nothing, refused
/// nothing; the member's hidden holds stay as they were. Its own it lets
/// go of. The member lets go of any.
#[test]
fn hive_letting_go_of_unseen_holds_keeps_them() {
    let mut d = desk();
    let Held { seen, his, hers, walled } = held_from_work(&mut d);
    let Desk { mut w, launch, hive, .. } = d;
    let before = stored(&w, &launch);
    let ghost: ItemId = GHOST_ITEM.parse().unwrap();

    w.ok(World::agent(&hive), holding(None, &[], &[&his, &hers, &walled, &ghost]));
    assert_eq!(stored(&w, &launch), before, "every hidden hold is kept as it was");

    w.ok(World::agent(&hive), holding(None, &[], &[&seen, &his, &hers, &walled]));
    let after = stored(&w, &launch);
    assert_eq!(held_ids(&after), [his.clone(), hers.clone(), walled.clone()], "only the seen one is let go of");
    assert_eq!(after, before[1..].to_vec(), "the hidden ones kept whole");

    w.ok(w.member(), holding(Some(&launch), &[], &[&his, &walled]));
    assert_eq!(held_ids(&stored(&w, &launch)), std::slice::from_ref(&hers), "the member lets go of hidden ones");
}

/// A Hive is bounded by the holds it sees alone: holds the member placed
/// on items it does not see never count against the most, nor make a
/// count it could read them by. A call that leaves no more holds than
/// there were is never refused for the most.
#[test]
fn holds_a_hive_does_not_see_are_never_counted_against_it() {
    let mut d = desk();
    let Held { seen, .. } = held_from_work(&mut d);
    let Desk { mut w, launch, hive, outcome, .. } = d;
    w.ok(World::agent(&hive), holding(None, &[], &[&seen]));
    assert_eq!(stored(&w, &launch).len(), 3, "the premise: three hidden holds");

    let items: Vec<ItemId> = (0..=CHECK_IN_HOLDS_MOST).map(|n| ready_work(&mut w, &launch, &outcome, &format!("Print run {n}"))).collect();
    let words: Vec<(String, String)> = (0..items.len()).map(|n| (format!("waits on run {n}"), format!("once run {n} is booked"))).collect();
    let upserts: Vec<(&ItemId, &str, &str)> = items.iter().zip(&words).map(|(item, (r, c))| (item, r.as_str(), c.as_str())).collect();

    // The most it sees, beside the three hidden: accepted.
    w.ok(World::agent(&hive), holding(None, &upserts[..CHECK_IN_HOLDS_MOST], &[]));
    assert_eq!(stored(&w, &launch).len(), CHECK_IN_HOLDS_MOST + 3);
    let (digest, _, _) = read(&w, &launch, None);
    assert_eq!(digest.ledger.holds.len(), CHECK_IN_HOLDS_MOST, "its digest names the most");

    // One past what it sees is left out (Wave 5C: skipped, never refused),
    // as it would be with none hidden.
    let full = || LedgerSkipped { item: items[CHECK_IN_HOLDS_MOST].clone(), why: format!("at_most_{CHECK_IN_HOLDS_MOST}_holds") };
    let over = w.ok(World::agent(&hive), holding(None, &upserts[CHECK_IN_HOLDS_MOST..], &[])).output;
    assert_eq!(over, Output::LedgerSet { adjusted: vec![], skipped: vec![full()] });
    assert_eq!(stored(&w, &launch).len(), CHECK_IN_HOLDS_MOST + 3, "left as it was");

    // Neither is stuck: a call adding no hold is accepted, by either.
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { commitments: Some(vec!["Ship it".into()]), ..Default::default() }));
    w.ok(w.member(), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { project: Some(launch.clone()), commitments: Some(vec!["Ship it".into()]), ..Default::default() }));
    w.ok(w.member(), holding(Some(&launch), &[(&items[0], "the member's words", "the member's condition")], &[]));
    // The member counts every hold: past the most, adding one is left out.
    let over = w.ok(w.member(), holding(Some(&launch), &[upserts[CHECK_IN_HOLDS_MOST]], &[])).output;
    assert_eq!(over, Output::LedgerSet { adjusted: vec![], skipped: vec![full()] });
    assert_eq!(stored(&w, &launch).len(), CHECK_IN_HOLDS_MOST + 3, "left as it was");
    // Letting go of one to hold another leaves no more: accepted.
    w.ok(World::agent(&hive), holding(None, &[upserts[CHECK_IN_HOLDS_MOST]], &[&items[1]]));
    assert_eq!(stored(&w, &launch).len(), CHECK_IN_HOLDS_MOST + 3);
}

// ------------------------------------------------------------ item.batch

/// `item.batch` as `by`: its results.
fn batch(w: &mut World, by: Actor, args: serde_json::Value) -> Vec<BatchResult> {
    let command: Command = serde_json::from_value(serde_json::json!({ "name": "item.batch", "args": args })).unwrap();
    match w.ok(by, command).output {
        Output::Batched { results, attempted, succeeded, failed, .. } => {
            assert_eq!(attempted, succeeded + failed);
            results
        }
        other => panic!("a batch answered {other:?}"),
    }
}

/// Each item's code in a batch's results, `None` for one done.
fn codes(results: &[BatchResult], items: &[&ItemId]) -> Vec<Option<String>> {
    items.iter().map(|item| results.iter().find(|r| &r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}")).code.clone()).collect()
}

/// A Hive holding items through `item.batch`, kept in the ledger, is
/// bounded by the holds it sees alone, as through
/// `project.set_check_in_ledger`: three member holds it is kept from never
/// fill its room, and past 32 of its own it is refused `ledger_full`. The
/// member counts every hold.
#[test]
fn item_batch_holds_count_only_the_holds_a_hive_sees() {
    let mut d = desk();
    let Held { seen, .. } = held_from_work(&mut d);
    let Desk { mut w, launch, hive, outcome, .. } = d;
    w.ok(World::agent(&hive), holding(None, &[], &[&seen]));
    assert_eq!(stored(&w, &launch).len(), 3, "the premise: three hidden holds");

    let items: Vec<ItemId> = (0..CHECK_IN_HOLDS_MOST + 2).map(|n| ready_work(&mut w, &launch, &outcome, &format!("Print run {n}"))).collect();
    let words: Vec<(String, String)> = (0..items.len()).map(|n| (format!("waits on run {n}"), format!("once run {n} is booked"))).collect();
    let upserts: Vec<(&ItemId, &str, &str)> = items.iter().zip(&words).map(|(item, (r, c))| (item, r.as_str(), c.as_str())).collect();
    // 29 the Hive sees beside the 3 it does not: 32 stored.
    w.ok(World::agent(&hive), holding(None, &upserts[..29], &[]));
    assert_eq!(stored(&w, &launch).len(), CHECK_IN_HOLDS_MOST, "the premise: the ledger stores 32");

    let hold = |items: &[&ItemId]| serde_json::json!({ "action": "hold", "items": items, "reason": "waits on the printer", "recheck_condition": "once the printer answers" });
    // The 30th it sees is held: the stored 32 are not its room.
    let results = batch(&mut w, World::agent(&hive), hold(&[&items[29]]));
    assert_eq!(codes(&results, &[&items[29]]), [None], "{results:?}");
    // The 31st and 32nd too; the 33rd it would see is past its room.
    let results = batch(&mut w, World::agent(&hive), hold(&[&items[30], &items[31], &items[32]]));
    assert_eq!(codes(&results, &[&items[30], &items[31], &items[32]]), [None, None, Some("ledger_full".to_owned())], "{results:?}");
    let kept = stored(&w, &launch);
    assert_eq!(kept.len(), CHECK_IN_HOLDS_MOST + 3, "32 it sees, 3 it does not");
    assert!(!kept.iter().any(|h| h.item == items[32]), "the refused one is not held");
    let (digest, _, _) = read(&w, &launch, None);
    assert_eq!(digest.ledger.holds.len(), CHECK_IN_HOLDS_MOST, "its digest names its 32");

    // The member counts every hold: past the most, a new one is refused.
    let me = w.member();
    let results = batch(&mut w, me, serde_json::json!({ "project": launch, "action": "hold", "items": [items[33]], "reason": "the member's words", "recheck_condition": "the member's condition" }));
    assert_eq!(codes(&results, &[&items[33]]), [Some("ledger_full".to_owned())], "{results:?}");
}

/// A Hive holding an item whose hold it would not see through `item.batch`
/// is told there is no such item, the same as for one not there, whatever
/// the item's state and with or without words for the ledger: never
/// `not_open`, `claimed` or `ledger_full`. The member's hidden holds, and
/// the items, are left as they were.
#[test]
fn item_batch_holding_an_unseen_item_reads_as_not_found() {
    let mut d = desk();
    let Held { seen, his, hers, walled } = held_from_work(&mut d);
    let Desk { mut w, launch, hive, vault, .. } = d;
    // A hidden item that is closed.
    let elsewhere = w.discussion(&launch, "Client invoice");
    let closed = owed_by(&mut w, &elsewhere, "Send the invoice");
    w.close(&closed, "sent");
    move_to(&mut w, &elsewhere, Some(&vault));
    let ghost: ItemId = GHOST_ITEM.parse().unwrap();
    let before = stored(&w, &launch);
    let rows = |w: &World| -> Vec<Item> { [&his, &hers, &walled, &closed].iter().map(|i| w.item(i)).collect() };
    let items_before = rows(&w);

    let unseen = [&his, &hers, &walled, &closed, &ghost];
    for args in [
        serde_json::json!({ "action": "hold", "items": unseen, "reason": "new words", "recheck_condition": "a new condition" }),
        serde_json::json!({ "action": "hold", "items": unseen }),
    ] {
        let results = batch(&mut w, World::agent(&hive), args.clone());
        for item in unseen {
            let found = results.iter().find(|r| &r.item == item).unwrap_or_else(|| panic!("{item} not in {results:?}"));
            assert!(!found.ok, "{item} held: {results:?}");
            assert_eq!(found.code.as_deref(), Some("not_found"), "{item}: {results:?}");
            let error = found.error.clone().unwrap_or_default();
            assert_eq!(error.replace(item.as_str(), "<id>"), "there is no item <id> this caller may see", "{item}: read apart from a ghost");
        }
        assert_eq!(stored(&w, &launch), before, "{args}: the member's holds are left as they were");
        assert_eq!(rows(&w), items_before, "{args}: the items are left as they were");
    }

    // Positive control: the one it sees is held through the batch.
    let results = batch(&mut w, World::agent(&hive), serde_json::json!({ "action": "hold", "items": [seen], "reason": "new words", "recheck_condition": "a new condition" }));
    assert_eq!(codes(&results, &[&seen]), [None], "{results:?}");
    assert_eq!(stored(&w, &launch).iter().find(|h| h.item == seen).unwrap().reason, "new words");
}
