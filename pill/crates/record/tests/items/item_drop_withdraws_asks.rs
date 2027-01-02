//! An item dropped (`item.drop`) takes its open asks with it: one raised to
//! Hive (`for_hive`) and one in the member's Needs you are withdrawn, said
//! so (`ask.withdrawn`, naming the drop), and gone from Needs you and from
//! the check-in's open asks. Its answered and withdrawn asks, and another
//! item's open ask, stay as they were.
//!
//! An ask other items still need stays open, and goes with the last of them
//! dropped, in whichever order: one with another item's draft merged in, a
//! draft whose sending closes another owed item, or an answer another owed
//! item closes on. An item closed is not dropped: its draft is still the
//! member's to send, so an ask it is named on stays open. And only one the dropper may withdraw (`ask.withdraw`'s rule): a worker
//! takes its own and its helpers' asks, Hive its project's threads', the
//! member every one. What waited on a withdrawn ask's answer is let go:
//! wakes cancelled, waits resolved `withdrawn`, the asker and each woken
//! thread told once (never the dropper).
//!
//! Run with `cargo test -p pill-record --test items item_drop_withdraws_asks::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, TOLD};

fn text_part(id: &str) -> serde_json::Value {
    let mut part = PartKind::Text.example();
    part["id"] = id.into();
    part["required"] = true.into();
    part
}

fn question(thread: &ThreadId, item: &ItemId, title: &str) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(text_part("p1")).unwrap()],
        together: false,
        brief: Brief { context: "A thread asks about its item so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn answer(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value: AnswerValue::Text { text: "Gloss.".into() },
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn needs(w: &World) -> Vec<AskId> {
    w.store.needs(&w.owner).unwrap().into_iter().map(|need| need.ask.id).collect()
}

/// The asks the check-in names open: Hive's first, then the member's.
fn check_in_open(w: &World, project: &ProjectId) -> (Vec<AskId>, Vec<AskId>) {
    let (digest, _) = w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    (digest.asks_for_hive.into_iter().map(|a| a.ask).collect(), digest.member_asks.into_iter().map(|a| a.ask).collect())
}

#[test]
fn dropping_an_item_withdraws_its_open_asks_and_leaves_the_rest() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (other, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    let worker = w.thread(Some(&launch), "Write the kit");
    let hive = w.hive(&launch);

    // Raised by a worker: Hive's, never in Needs you.
    let for_hive = raised(&w.ok(World::agent(&worker), question(&worker, &item, "Matte or gloss?")));
    assert!(for_hive.for_hive.is_some(), "the premise: raised to Hive");
    // Raised by Hive: the member's.
    let members = raised(&w.ok(World::agent(&hive), question(&hive, &item, "Which printer?")));
    assert!(members.for_hive.is_none(), "the premise: the member's");
    // Already answered, and already withdrawn: both stay as they are.
    let answered = raised(&w.ok(World::agent(&hive), question(&hive, &item, "How many copies?")));
    w.ok(w.member(), answer(&answered.id));
    let withdrawn = raised(&w.ok(World::agent(&hive), question(&hive, &item, "Which paper weight?")));
    w.ok(World::agent(&hive), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: withdrawn.id.clone(), note: "Settled on the call.".into() }));
    let withdrawn_before = w.ask(&withdrawn.id);
    let answered_before = w.ask(&answered.id);
    // Another item's open ask: untouched.
    let unrelated = raised(&w.ok(World::agent(&hive), question(&hive, &other, "Which hall?")));

    let owed = needs(&w);
    assert!(owed.contains(&members.id) && owed.contains(&unrelated.id) && !owed.contains(&for_hive.id), "{owed:?}");
    let (hives, members_open) = check_in_open(&w, &launch);
    assert!(hives.contains(&for_hive.id), "the premise: the check-in names Hive's ask: {hives:?}");
    assert!(members_open.contains(&members.id) && members_open.contains(&unrelated.id), "{members_open:?}");

    let applied = w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Not needed after all".into() }));

    // The two open asks about it are withdrawn, each said once.
    let said: Vec<&str> = events_of(&applied.events, EventKind::AskWithdrawn).into_iter().map(|e| e.row.id.as_str()).collect();
    let mut want = vec![for_hive.id.as_str(), members.id.as_str()];
    let mut got = said.clone();
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, want, "only the dropped item's open asks: {said:?}");
    for id in [&for_hive.id, &members.id] {
        let ask = w.ask(id);
        assert_eq!(ask.state, AskState::Withdrawn, "{ask:?}");
        let why = ask.withdrawn.as_ref().expect("withdrawn says why");
        assert!(why.note.contains("item was dropped") && why.note.contains("Not needed after all"), "{why:?}");
        assert!(!why.explicit, "the record withdrew it, not its own command: {why:?}");
    }
    assert_eq!(w.item(&item).state, ItemState::Dropped);

    // Gone from Needs you and from the check-in; the rest still there.
    let owed = needs(&w);
    assert!(!owed.contains(&members.id) && !owed.contains(&for_hive.id), "{owed:?}");
    assert!(owed.contains(&unrelated.id), "another item's ask stays: {owed:?}");
    let (hives, members_open) = check_in_open(&w, &launch);
    assert!(!hives.contains(&for_hive.id), "{hives:?}");
    assert!(!members_open.contains(&members.id), "{members_open:?}");
    assert!(members_open.contains(&unrelated.id), "{members_open:?}");

    // Answered and withdrawn asks are left exactly as they were.
    for before in [&answered_before, &withdrawn_before] {
        let now = w.ask(&before.id);
        assert_eq!((&now.state, &now.withdrawn, &now.parts), (&before.state, &before.withdrawn, &before.parts), "{now:?}");
    }
    assert_eq!(answered_before.state, AskState::Answered);
    assert_eq!(w.ask(&unrelated.id).state, AskState::Open);
}

/// Dropping an item with no open ask withdraws nothing.
#[test]
fn dropping_an_item_with_no_open_asks_withdraws_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let applied = w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Not needed".into() }));
    assert!(events_of(&applied.events, EventKind::AskWithdrawn).is_empty());
    assert_eq!(w.item(&item).state, ItemState::Dropped);
}

// ------------------------------------------------------------ fixtures

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The lines the hub told a thread that no turn has taken yet.
fn told_lines(w: &World, thread: &ThreadId) -> Vec<String> {
    thread_row(w, thread)
        .queued
        .iter()
        .filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .flat_map(|m| m.text.lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// The told lines that name `ask`.
fn told_of(w: &World, thread: &ThreadId, ask: &AskId) -> Vec<String> {
    told_lines(w, thread).into_iter().filter(|l| l.contains(ask.as_str())).collect()
}

fn helper_in(w: &mut World, project: &ProjectId, root: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    create.origin = Some(ThreadOrigin::Thread { thread: root.clone() });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn raise_by(w: &mut World, actor: Actor, thread: Option<&ThreadId>, item: &ItemId, title: &str, part: serde_json::Value) -> AskId {
    made(&w.ok(
        actor,
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: thread.cloned(),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

fn drop_by(w: &mut World, actor: Actor, item: &ItemId) -> Applied {
    w.ok(actor, Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Not needed after all".into() }))
}

fn withdrawn_in(applied: &Applied) -> Vec<String> {
    let mut ids: Vec<String> = events_of(&applied.events, EventKind::AskWithdrawn).into_iter().map(|e| e.row.id.clone()).collect();
    ids.sort_unstable();
    ids
}

fn ids(asks: &[&AskId]) -> Vec<String> {
    let mut ids: Vec<String> = asks.iter().map(|a| a.to_string()).collect();
    ids.sort_unstable();
    ids
}

/// One item with an open ask from each kind of asker: its worker (raised
/// to Hive), a helper the worker started, Hive, the member, and a thread
/// of another project.
struct Asked {
    w: World,
    item: ItemId,
    worker: ThreadId,
    hive: ThreadId,
    workers: AskId,
    helpers: AskId,
    hives: AskId,
    members: AskId,
    across: AskId,
}

fn asked_by_everyone() -> Asked {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let worker = w.thread(Some(&launch), "Write the kit");
    let helper = helper_in(&mut w, &launch, &worker, "Check the paper");
    let hive = w.hive(&launch);
    let venue = w.project("Venue");
    let elsewhere = w.thread(Some(&venue), "Book the hall");
    let text = || text_part("p1");
    let workers = raise_by(&mut w, World::agent(&worker), Some(&worker), &item, "Matte or gloss?", text());
    let helpers = raise_by(&mut w, World::agent(&helper), Some(&helper), &item, "Which weight?", text());
    let hives = raise_by(&mut w, World::agent(&hive), Some(&hive), &item, "Which printer?", text());
    let me = w.member();
    let members = raise_by(&mut w, me, None, &item, "How many copies?", text());
    let across = raise_by(&mut w, World::agent(&elsewhere), Some(&elsewhere), &item, "Kits at the hall?", text());
    assert!(w.ask(&workers).for_hive.is_some(), "the premise: a worker's ask is Hive's");
    Asked { w, item, worker, hive, workers, helpers, hives, members, across }
}

fn open(w: &World, ask: &AskId) -> bool {
    w.ask(ask).state == AskState::Open
}

// -------------------------------------------------- who may withdraw

/// A worker dropping an item takes only what `ask.withdraw` lets it: its
/// own ask and its helper's. Hive's, the member's and another project's
/// stay open, and it is never told of its own doing.
#[test]
fn a_worker_dropping_it_withdraws_only_its_own_and_its_helpers_asks() {
    let Asked { mut w, item, worker, workers, helpers, hives, members, across, .. } = asked_by_everyone();
    let applied = drop_by(&mut w, World::agent(&worker), &item);
    assert_eq!(withdrawn_in(&applied), ids(&[&workers, &helpers]));
    for kept in [&hives, &members, &across] {
        assert!(open(&w, kept), "{kept} stays open: {:?}", w.ask(kept));
    }
    assert_eq!(w.item(&item).state, ItemState::Dropped);
    assert!(told_of(&w, &worker, &workers).is_empty(), "the dropper is not told of its own doing: {:?}", told_lines(&w, &worker));
}

/// Hive dropping it takes its project's threads' asks (the worker's to
/// it, the helper's, its own), never the member's or another project's.
#[test]
fn hive_dropping_it_withdraws_its_projects_asks_only() {
    let Asked { mut w, item, worker, hive, workers, helpers, hives, members, across } = asked_by_everyone();
    let applied = drop_by(&mut w, World::agent(&hive), &item);
    assert_eq!(withdrawn_in(&applied), ids(&[&workers, &helpers, &hives]));
    assert!(open(&w, &members) && open(&w, &across));
    // The worker, its asker, is told once why.
    let said = told_of(&w, &worker, &workers);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("was withdrawn: its item was dropped: Not needed after all"), "{said:?}");
}

/// The member dropping it takes every open ask about it alone.
#[test]
fn the_member_dropping_it_withdraws_every_ask_wholly_its_own() {
    let Asked { mut w, item, workers, helpers, hives, members, across, .. } = asked_by_everyone();
    let me = w.member();
    let applied = drop_by(&mut w, me, &item);
    assert_eq!(withdrawn_in(&applied), ids(&[&workers, &helpers, &hives, &members, &across]));
}

// ------------------------------------------------ shared asks stay

fn for_owner(w: &World, outcome: &OutcomeId, title: &str) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Member { member: w.owner.clone() });
    file
}

fn draft(recipient: &str, then: Option<&ItemId>) -> serde_json::Value {
    let mut part = PartKind::Draft.example();
    part["id"] = "p1".into();
    part["recipient"] = recipient.into();
    if let Some(then) = then {
        part["then"] = then.to_string().into();
    }
    part
}

/// A `To send` ask holding another item's merged draft, and a draft whose
/// sending closes another owed item, stay open when the item they are on
/// is dropped.
#[test]
fn an_ask_other_owed_work_still_needs_stays_open() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let mut on_owner = Vec::new();
    for title in ["Reply to the printer", "Reply to the venue", "Thank the caterer"] {
        let file = for_owner(&w, &outcome, title);
        on_owner.push(w.file(World::agent(&hive), file).0);
    }
    let (first, second, third) = (on_owner[0].clone(), on_owner[1].clone(), on_owner[2].clone());
    let me = w.member();
    let into = raise_by(&mut w, me.clone(), None, &first, "Send to the supplier", draft("the supplier's account manager", None));
    raise_by(&mut w, me.clone(), None, &second, "Send to the supplier too", draft("the supplier's account manager", None));
    let merged = w.ask(&into);
    assert!(merged.item.as_ref() == Some(&first) && merged.merged.iter().any(|m| m.item.as_ref() == Some(&second)), "the premise: merged: {merged:?}");
    let then = raise_by(&mut w, me.clone(), None, &first, "Send the thanks", draft("the caterer", Some(&third)));
    assert!(w.ask(&then).merged.is_empty(), "the premise: its own ask");

    let applied = drop_by(&mut w, me.clone(), &first);
    assert!(withdrawn_in(&applied).is_empty(), "{:?}", applied.events);
    assert!(open(&w, &into), "the second item's draft is still to send");
    assert!(open(&w, &then), "its sending still closes the third");
}

/// The same, once the other item is gone first: the draft whose sending
/// closed it is wholly the dropped item's, and goes.
#[test]
fn a_draft_whose_then_item_is_gone_goes_with_its_item() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let (first, _) = { let f = for_owner(&w, &outcome, "Reply to the printer"); w.file(World::agent(&hive), f) };
    let (third, _) = { let f = for_owner(&w, &outcome, "Thank the caterer"); w.file(World::agent(&hive), f) };
    let me = w.member();
    let then = raise_by(&mut w, me.clone(), None, &first, "Send the thanks", draft("the caterer", Some(&third)));
    drop_by(&mut w, me.clone(), &third);
    assert!(open(&w, &then), "the premise: on the first, not the third");
    let applied = drop_by(&mut w, me, &first);
    assert_eq!(withdrawn_in(&applied), ids(&[&then]));
}

/// Another owed item that closes on an ask's answer keeps it open; once
/// that item is no longer owed, dropping the ask's own item takes it.
#[test]
fn an_answer_another_owed_item_closes_on_keeps_the_ask_open() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let hive = w.hive(&launch);
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let ask = raise_by(&mut w, World::agent(&hive), Some(&hive), &item, "Which printer?", text_part("p1"));
    let mut closing = item_under(&outcome, "Book the printer");
    closing.closes_on = ClosesOn::Answer { ask: Some(ask.clone()) };
    let (other, _) = w.file(w.member(), closing);

    // A second item with the same shape, to drop once the closer is gone.
    let (item2, _) = w.file(w.member(), item_under(&outcome, "Bind the kit"));
    let ask2 = raise_by(&mut w, World::agent(&hive), Some(&hive), &item2, "Which binder?", text_part("p1"));
    let mut closing2 = item_under(&outcome, "Book the binder");
    closing2.closes_on = ClosesOn::Answer { ask: Some(ask2.clone()) };
    let (other2, _) = w.file(w.member(), closing2);

    let me = w.member();
    let applied = drop_by(&mut w, me, &item);
    assert!(withdrawn_in(&applied).is_empty(), "{:?}", applied.events);
    assert!(open(&w, &ask), "the other item still closes on its answer");
    assert_eq!(w.item(&other).state, ItemState::Open);

    let me = w.member();
    drop_by(&mut w, me, &other2);
    let me = w.member();
    let applied = drop_by(&mut w, me, &item2);
    assert_eq!(withdrawn_in(&applied), ids(&[&ask2]), "nothing owed closes on it now");
}

// ------------------------------------ shared asks go with the last

/// Two owner's items whose drafts merged into one open ask: the item the
/// ask is on, the one merged in, and the ask.
fn merged_drafts(w: &mut World) -> (ItemId, ItemId, AskId) {
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let file = for_owner(w, &outcome, "Reply to the printer");
    let (first, _) = w.file(World::agent(&hive), file);
    let file = for_owner(w, &outcome, "Reply to the venue");
    let (second, _) = w.file(World::agent(&hive), file);
    let me = w.member();
    let ask = raise_by(w, me.clone(), None, &first, "Send to the supplier", draft("the supplier's account manager", None));
    raise_by(w, me, None, &second, "Send to the supplier too", draft("the supplier's account manager", None));
    let merged = w.ask(&ask);
    assert!(merged.item.as_ref() == Some(&first) && merged.merged.iter().any(|m| m.item.as_ref() == Some(&second)), "the premise: merged: {merged:?}");
    (first, second, ask)
}

fn close(w: &mut World, item: &ItemId) {
    let me = w.member();
    let close = ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "Done on the phone.".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
    w.ok(me, Command::ItemClose(close));
    assert_eq!(w.item(item).state, ItemState::Closed);
}

/// A merged ask stays open while either item is there, and goes with the
/// second of them dropped, whichever that is: never left in Needs you with
/// nothing behind it.
#[test]
fn a_merged_ask_goes_with_the_last_of_its_items_dropped_in_either_order() {
    for merged_first in [false, true] {
        let mut w = World::new();
        let (first, second, ask) = merged_drafts(&mut w);
        let (one, last) = if merged_first { (&second, &first) } else { (&first, &second) };
        let me = w.member();
        let applied = drop_by(&mut w, me.clone(), one);
        assert!(withdrawn_in(&applied).is_empty() && open(&w, &ask), "merged first {merged_first}: the other still needs it");
        let applied = drop_by(&mut w, me, last);
        assert_eq!(withdrawn_in(&applied), ids(&[&ask]), "merged first {merged_first}");
        assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "merged first {merged_first}");
        assert!(!needs(&w).contains(&ask), "merged first {merged_first}");
    }
}

/// Closing an item leaves its draft for the member to send, so the other
/// item dropped never takes a merged ask with it: the ask's own item closed
/// and the merged one dropped, or the other way round, and whether the close
/// came before the drop or after.
#[test]
fn a_merged_ask_with_a_closed_item_stays_open_when_the_other_is_dropped() {
    for closed_primary in [true, false] {
        for close_first in [true, false] {
            let what = format!("closed primary {closed_primary}, close first {close_first}");
            let mut w = World::new();
            let (first, second, ask) = merged_drafts(&mut w);
            let (closed, dropped) = if closed_primary { (&first, &second) } else { (&second, &first) };
            if close_first {
                close(&mut w, closed);
                assert!(open(&w, &ask), "{what}: the premise: a close leaves the draft to send");
            }
            let me = w.member();
            let applied = drop_by(&mut w, me, dropped);
            assert!(withdrawn_in(&applied).is_empty(), "{what}: {:?}", applied.events);
            if !close_first {
                close(&mut w, closed);
            }
            assert_eq!(w.ask(&ask).state, AskState::Open, "{what}");
            assert!(needs(&w).contains(&ask), "{what}: still the member's to send");
        }
    }
}

/// The ask's own item dropped first, the draft whose sending closes another
/// item goes as that other item is dropped.
#[test]
fn a_draft_goes_with_its_then_item_dropped_last() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let file = for_owner(&w, &outcome, "Reply to the printer");
    let (first, _) = w.file(World::agent(&hive), file);
    let file = for_owner(&w, &outcome, "Thank the caterer");
    let (third, _) = w.file(World::agent(&hive), file);
    let me = w.member();
    let then = raise_by(&mut w, me.clone(), None, &first, "Send the thanks", draft("the caterer", Some(&third)));
    let applied = drop_by(&mut w, me.clone(), &first);
    assert!(withdrawn_in(&applied).is_empty() && open(&w, &then), "its sending still closes the third");
    let applied = drop_by(&mut w, me, &third);
    assert_eq!(withdrawn_in(&applied), ids(&[&then]));
}

/// The ask's own item dropped first, the ask another item closes on goes
/// as that item is dropped. With the ask's own item closed instead, it
/// stays.
#[test]
fn an_answer_an_item_closes_on_goes_with_that_item_dropped_last() {
    for own_closed in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let outcome = w.outcome(&launch, "The kit ships");
        let hive = w.hive(&launch);
        let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
        let ask = raise_by(&mut w, World::agent(&hive), Some(&hive), &item, "Which printer?", text_part("p1"));
        let mut closing = item_under(&outcome, "Book the printer");
        closing.closes_on = ClosesOn::Answer { ask: Some(ask.clone()) };
        let (other, _) = w.file(w.member(), closing);
        let me = w.member();
        if own_closed {
            close(&mut w, &item);
        } else {
            drop_by(&mut w, me.clone(), &item);
        }
        assert!(open(&w, &ask), "own closed {own_closed}: the other item still closes on its answer");
        let applied = drop_by(&mut w, me, &other);
        if own_closed {
            assert!(withdrawn_in(&applied).is_empty() && open(&w, &ask), "a closed item's ask stays: {:?}", applied.events);
        } else {
            assert_eq!(withdrawn_in(&applied), ids(&[&ask]));
        }
    }
}

/// The last item dropped by one who may not withdraw the ask leaves it
/// open, as any drop does.
#[test]
fn the_last_drop_takes_only_an_ask_the_dropper_may_withdraw() {
    let mut w = World::new();
    let (first, second, ask) = merged_drafts(&mut w);
    let me = w.member();
    drop_by(&mut w, me, &second);
    let project = w.item(&first).project.clone().expect("its project");
    let hive = w.hive(&project);
    let applied = drop_by(&mut w, World::agent(&hive), &first);
    assert!(withdrawn_in(&applied).is_empty() && open(&w, &ask), "the member raised it: {:?}", applied.events);
}

// ------------------------------------- what waited on the answer

fn wake_on(w: &mut World, target: WakeTarget, event: &str) -> WakeId {
    made(&w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target, due_at: None, event: Some(event.into()) })))
}

fn wake_row(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().unwrap()
}

/// An item waiting on the answer has its wait resolved `withdrawn` and its
/// wake cancelled; a thread's wake on it is cancelled and the thread told;
/// the asker, with a wake of its own on it, is told once of both; the
/// dropper is told nothing.
#[test]
fn what_waits_on_a_withdrawn_asks_answer_is_let_go_and_told() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (waiting, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let worker = w.thread(Some(&launch), "Write the kit");
    let sibling = w.thread(Some(&launch), "Print the flyers");
    let hive = w.hive(&launch);
    let ask = raise_by(&mut w, World::agent(&worker), Some(&worker), &item, "Matte or gloss?", text_part("p1"));
    let event = format!("ask.answered:{ask}");

    w.ok(
        w.member(),
        Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: waiting.clone() }, on: WaitOn::Event { pattern: event.clone() }, why: "Ships once the finish is picked.".into(), stuck_after: None }),
    );
    let item_wake = w.store.all::<Wake>().unwrap().into_iter().find(|wk| wk.target == WakeTarget::Item { item: waiting.clone() } && wk.event.as_deref() == Some(event.as_str())).expect("the wait's wake").id;
    let siblings = wake_on(&mut w, WakeTarget::Thread { thread: sibling.clone() }, &event);
    let askers = wake_on(&mut w, WakeTarget::Thread { thread: worker.clone() }, &event);

    let applied = drop_by(&mut w, World::agent(&hive), &item);
    assert_eq!(withdrawn_in(&applied), ids(&[&ask]));

    for id in [&item_wake, &siblings, &askers] {
        assert_eq!(wake_row(&w, id).state, WakeState::Cancelled, "{id}");
        assert!(events_of(&applied.events, EventKind::WakeCancelled).iter().any(|e| e.row.id == id.as_str()), "{id} said cancelled");
    }
    let wait = w.item(&waiting).waits_on.into_iter().find(|wt| matches!(&wt.on, WaitOn::Event { pattern } if *pattern == event)).expect("the wait");
    assert_eq!(wait.resolved.as_ref().map(|r| r.how.as_str()), Some("withdrawn"), "{wait:?}");

    let sibling_said = told_of(&w, &sibling, &ask);
    assert_eq!(sibling_said.len(), 1, "{sibling_said:?}");
    assert!(sibling_said[0].contains("was withdrawn") && sibling_said[0].contains("was cancelled"), "{sibling_said:?}");
    let asker_said = told_of(&w, &worker, &ask);
    assert_eq!(asker_said.len(), 1, "once, never a line for the ask and another for its wake: {asker_said:?}");
    assert!(asker_said[0].contains("was withdrawn: its item was dropped") && asker_said[0].contains("was cancelled"), "{asker_said:?}");
    assert!(told_lines(&w, &hive).iter().all(|l| !l.contains("was withdrawn")), "the dropper is not told: {:?}", told_lines(&w, &hive));
}

// ------------------------------------------- held and Hive's check-in

/// An ask held while its project is paused is still open, and goes with
/// its item.
#[test]
fn a_held_ask_goes_with_its_item() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let hive = w.hive(&launch);
    let ask = raise_by(&mut w, World::agent(&hive), Some(&hive), &item, "Which printer?", text_part("p1"));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "Waiting on the launch date".into(), keep: Keep::default() }));
    assert!(w.ask(&ask).held.is_some() && open(&w, &ask), "the premise: held, open: {:?}", w.ask(&ask));
    let me = w.member();
    let applied = drop_by(&mut w, me, &item);
    assert_eq!(withdrawn_in(&applied), ids(&[&ask]));
}

fn accepted(w: &mut World, discussion: &ThreadId, title: &str) -> OutcomeId {
    let ask: AskId = made(&w.ok(World::agent(discussion), Command::OutcomePropose(OutcomePropose { id: None, title: title.into(), statement: String::new() })));
    let yes = w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask, part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    events_of(&yes.events, EventKind::OutcomeAccepted)[0].detail["outcome"].as_str().unwrap().parse().unwrap()
}

fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// The hidden check-in (the item's worker) a worker's ask was raised to,
/// its turn over and
/// held only by that ask, is kept when the ask goes with its item: the
/// worker it started is told its ask went, and is at work until a turn takes
/// that word. Once the worker's turn taking it completes, the check-in is
/// archived.
#[test]
fn the_check_in_held_by_the_last_ask_for_it_is_archived_when_it_goes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let keeper = w.discussion(&launch, "The press kit");
    let press = accepted(&mut w, &keeper, "Press kit ready");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut notes = item_under(&press, "Draft the release notes");
    notes.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    notes.auto_dispatch = Some(false);
    let (notes, _) = w.file(World::agent(&keeper), notes);
    drain(&mut w, &launch);
    // An ask about the item is told as the item's (CB-3D): the check-in is
    // its hidden worker, opened here by its claimer getting stuck.
    let claimer = w.thread(Some(&launch), "Claimer");
    w.claim(&claimer, &notes, HOUR).unwrap();
    let stuck = w.ok(World::agent(&claimer), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: notes.clone(), reason: "No tone yet".into(), epoch: None }));
    let check_in: ThreadId = events_of(&stuck.events, EventKind::HiveTold)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(thread_row(&w, &check_in).origin.is_hidden_hub(), "the premise: a hidden check-in");
    assert_eq!(thread_row(&w, &check_in).origin.hub_scope(), Some(&ReactionScope::Item { item: notes.clone() }), "the premise: the item's worker");
    let mut worker = new_thread(Some(&launch), "Notes");
    worker.role = Some(workhorse);
    let worker: ThreadId = made(&w.ok(World::agent(&check_in), Command::ThreadCreate(worker)));
    let asked = raise_by(&mut w, World::agent(&worker), Some(&worker), &notes, "Which tone for the notes?", text_part("p1"));
    assert_eq!(w.ask(&asked).for_hive.as_ref(), Some(&check_in), "the premise: raised to the check-in");

    // Its turn runs and ends cleanly: the open ask holds it.
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: check_in.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(&w, &check_in).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: check_in.clone(), message: message.id })).unwrap();
    }
    let turn = thread_row(&w, &check_in).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: check_in.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    let row = thread_row(&w, &check_in);
    assert!(row.state != ThreadState::Archived && row.queued.is_empty(), "the premise: kept by the ask alone: {:?} {:?}", row.state, row.queued);

    let me = w.member();
    let applied = drop_by(&mut w, me, &notes);
    assert_eq!(withdrawn_in(&applied), ids(&[&asked]));
    // The worker the check-in started is told its ask went: until a turn
    // takes that, it is at work, and keeps the check-in (its word may still
    // come back to it).
    assert!(!thread_row(&w, &worker).queued.is_empty(), "the worker is told its ask went");
    assert!(archived_in(&applied.events, &check_in).is_none(), "{:?}", applied.events);
    assert_eq!(thread_row(&w, &check_in).state, ThreadState::Warm, "its worker has a turn to take");
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(&w, &worker).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: message.id })).unwrap();
    }
    let turn = thread_row(&w, &worker).turn;
    let events = w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap().events;
    let archived = events_of(&events, EventKind::ThreadArchived);
    assert!(archived.iter().any(|e| e.row.id == check_in.as_str() && e.detail["reason"] == "hidden check-in completed"), "{events:?}");
    assert_eq!(thread_row(&w, &check_in).state, ThreadState::Archived);
}

fn archived_in(events: &[Event], thread: &ThreadId) -> Option<String> {
    events_of(events, EventKind::ThreadArchived)
        .into_iter()
        .find(|e| e.row.id == thread.as_str())
        .map(|e| e.detail["reason"].as_str().unwrap_or_default().to_owned())
}
