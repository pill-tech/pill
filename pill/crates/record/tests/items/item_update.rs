//! `item.update`: an open (or parked) item's title or body edited in place,
//! as a spec is written into the item or amended. By the member, the
//! project's Hive, the thread that owes it, the thread holding its active
//! claim (or a helper of it), or a thread outside every project; never by
//! another project's thread, a sibling worker, a thread that only reads, a
//! contact's conversation, a View or the hub. A run whose claim is over is told it is stale, and newer work is
//! never overwritten. Its input is checked before it is found a no-op, and
//! a caller that may not update it is refused before either.
//!
//! `itm_01MAAGYZRMQS1K29B7ZMNS3JQ7` (`waves/active #38723`).
//!
//! Run with `cargo test -p pill-record --test items item_update::`.

use crate::common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

fn update(item: &ItemId, title: Option<&str>, body: Option<&str>, epoch: Option<u64>) -> Command {
    Command::ItemUpdate(ItemUpdate { item: item.clone(), title: title.map(str::to_owned), body: body.map(str::to_owned), epoch, retention_sources: Vec::new() })
}

fn title(item: &ItemId, to: &str) -> Command {
    update(item, Some(to), None, None)
}

fn body(item: &ItemId, to: &str) -> Command {
    update(item, None, Some(to), None)
}

/// An item under an outcome of `project`, for an agent to hold.
fn task(w: &mut World, outcome: &OutcomeId, name: &str) -> ItemId {
    let mut file = item_under(outcome, name);
    file.holder = Some(Holder::Agent { role: None });
    file.body = "The first draft of the spec.".into();
    w.file(w.member(), file).0
}

/// An item owed by a thread, filed by the member.
fn owed_by(w: &mut World, thread: &ThreadId, name: &str) -> ItemId {
    let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), name);
    file.outcome = None;
    file.thread = Some(thread.clone());
    w.file(w.member(), file).0
}

fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, name: &str) -> ThreadId {
    let mut create = new_thread(project, name);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn not_allowed(refused: &Rejected) -> bool {
    matches!(refused, Rejected::NotAllowed { .. })
}

fn invalid(refused: &Rejected) -> bool {
    matches!(refused, Rejected::Invalid { .. })
}

fn conflict(refused: &Rejected) -> bool {
    matches!(refused, Rejected::Conflict { .. })
}

fn skipped(applied: &Applied) -> bool {
    matches!(applied.output, Output::Skipped { .. })
}

/// The member retitles and rewrites an item: both change, one
/// `item.updated` event says what changed and by whom (the body's size, not
/// its words), and the same words again are skipped, with no event.
#[test]
fn the_member_updates_title_and_body_and_the_same_again_is_skipped() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let item = task(&mut w, &kit, "Write the release text");

    let spec = "## Spec\n\n- 300 words\n- One quote from the founder";
    let applied = w.ok(w.member(), update(&item, Some("Write the press release"), Some(spec), None));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let row = w.item(&item);
    assert_eq!(row.title, "Write the press release");
    assert_eq!(row.body, spec);
    let said = events_of(&applied.events, EventKind::ItemUpdated);
    assert_eq!(said.len(), 1, "{:?}", applied.events);
    assert_eq!(said[0].row.id, item.as_str());
    assert_eq!(said[0].detail["changed"], json!(["title", "body"]));
    assert_eq!(said[0].detail["title"], "Write the press release");
    assert_eq!(said[0].detail["body_bytes"], spec.len());
    assert_eq!(said[0].detail["by"], serde_json::to_value(w.member()).unwrap());
    assert!(said[0].detail.get("body").is_none(), "the body's words are not in the event");

    // The same words again: nothing to do.
    let again = w.ok(w.member(), update(&item, Some("Write the press release"), Some(spec), None));
    assert!(skipped(&again), "{:?}", again.output);
    assert!(events_of(&again.events, EventKind::ItemUpdated).is_empty());

    // The body alone: the title is kept, and only the body is said.
    let applied = w.ok(w.member(), body(&item, "Shorter spec."));
    let said = events_of(&applied.events, EventKind::ItemUpdated);
    assert_eq!(said[0].detail["changed"], json!(["body"]));
    assert!(said[0].detail.get("title").is_none());
    assert_eq!(said[0].detail["body_bytes"], "Shorter spec.".len());
    assert_eq!(w.item(&item).title, "Write the press release");

    // The title alone: the body is kept.
    let applied = w.ok(w.member(), title(&item, "Press release"));
    let said = events_of(&applied.events, EventKind::ItemUpdated);
    assert_eq!(said[0].detail["changed"], json!(["title"]));
    assert!(said[0].detail.get("body_bytes").is_none());
    assert_eq!(w.item(&item).body, "Shorter spec.");
}

/// An empty body clears it; an empty or blank title, or neither field, is
/// refused as invalid, even when nothing would change otherwise, and the
/// item is left as it was.
#[test]
fn an_empty_body_clears_it_and_bad_input_is_refused_never_skipped() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let item = task(&mut w, &kit, "Write the release text");
    let before = w.item(&item);

    for (what, command) in [
        ("an empty title", title(&item, "")),
        ("a blank title", title(&item, "   \n")),
        ("an empty title with the same body", update(&item, Some(""), Some(&before.body), None)),
        ("neither field", update(&item, None, None, None)),
    ] {
        let refused = w.refused(w.member(), command);
        assert!(invalid(&refused), "{what}: {refused:?}");
        let row = w.item(&item);
        assert_eq!((row.title, row.body), (before.title.clone(), before.body.clone()), "{what}");
    }
    let refused = w.refused(w.member(), update(&item, None, None, None));
    assert!(refused.to_string().contains("`title`, `body` or both"), "{refused}");

    let applied = w.ok(w.member(), body(&item, ""));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert_eq!(w.item(&item).body, "");
    assert_eq!(w.item(&item).title, before.title);
    // Cleared already: skipped.
    assert!(skipped(&w.ok(w.member(), body(&item, ""))));
}

/// The project's Hive, the thread that owes an item, the thread holding its
/// active claim and a helper of that thread update it. A sibling worker,
/// another project's thread and another project's Hive are refused as not
/// allowed, a no-op included, and the item is left as it was.
#[test]
fn who_may_update_an_item_and_who_may_not() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let hive = w.hive(&launch);
    let holder = w.thread(Some(&launch), "The press kit");
    let sibling = w.thread(Some(&launch), "The photos");
    let helper = helper_of(&mut w, &holder, Some(&launch), "Proofread");
    let office = w.project("Office");
    let elsewhere = w.thread(Some(&office), "Office notes");
    let other_hive = w.hive(&office);

    let item = task(&mut w, &kit, "Write the release text");
    w.ok(World::agent(&hive), title(&item, "Hive's title"));
    assert_eq!(w.item(&item).title, "Hive's title");

    w.claim(&holder, &item, HOUR).unwrap();
    w.ok(World::agent(&holder), body(&item, "The holder's spec."));
    w.ok(World::agent(&helper), body(&item, "The helper's spec."));
    assert_eq!(w.item(&item).body, "The helper's spec.");

    let owes = w.thread(Some(&launch), "Owes one");
    let owed = owed_by(&mut w, &owes, "Its own follow-up");
    w.ok(World::agent(&owes), body(&owed, "What it owes, spelled out."));
    assert_eq!(w.item(&owed).body, "What it owes, spelled out.");

    for (who, by) in [("a sibling worker", &sibling), ("another project's thread", &elsewhere), ("another project's Hive", &other_hive)] {
        let before = w.item(&item);
        for command in [body(&item, "Not theirs."), title(&item, &before.title), body(&item, &before.body)] {
            let refused = w.send(World::agent(by), command);
            assert!(matches!(&refused, Err(r) if not_allowed(r)), "{who}: {refused:?}");
        }
        assert_eq!(w.item(&item), before, "{who}");
    }
    // Neither the hub nor a View edits an item's words.
    let refused = w.hub(body(&item, "The hub's."));
    assert!(matches!(&refused, Err(r) if not_allowed(r)), "{refused:?}");
    let view = Actor::Page { page: "spg_01JD0000000000000000000000".parse().unwrap(), member: w.owner.clone() };
    let refused = w.refused(view, body(&item, "The view's."));
    assert!(not_allowed(&refused), "{refused:?}");
    assert_eq!(w.item(&item).body, "The helper's spec.");
}

/// A contact's conversation edits no item, not even one it owes, and is
/// told why in its own words.
#[test]
fn a_contacts_conversation_updates_nothing() {
    let dir = std::env::temp_dir().join(format!("pill-item-update-{}-{}", std::process::id(), ulid::Ulid::new()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let desk = w.thread(None, "Front desk");
    let owed = owed_by(&mut w, &desk, "Call Noor back");

    let raw = rusqlite::Connection::open(&path).unwrap();
    let tag = json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000000", "contact_name": "Noor", "contact_tier": "trusted", "line": "iMessage" });
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1)) WHERE id = ?2", rusqlite::params![tag.to_string(), desk.as_str()]).unwrap();
    assert!(w.store.find::<Thread>(desk.as_str()).unwrap().unwrap().contact_conversation());

    // The record's contact-conversation guard refuses it before the
    // reducer's own check (kept as defense in depth) is reached.
    let refused = w.refused(World::agent(&desk), body(&owed, "Noor's words."));
    assert!(not_allowed(&refused), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains("never touches your projects") || said.contains("a contact's conversation cannot edit an item's title or body"), "{said}");
    assert_eq!(w.item(&owed).body, "");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread that only reads edits no item, not even one it owes, and a
/// lapsed claim is no claim: its thread is refused like any sibling.
#[test]
fn a_reader_and_a_lapsed_claim_update_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let reviewer = w.role("Reviewer", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.reads_only = true;
    });
    let reader = w.thread_in(&launch, &reviewer, "Review the release");
    let its_own = owed_by(&mut w, &reader, "Review notes");
    let refused = w.refused(World::agent(&reader), body(&its_own, "Notes."));
    assert!(not_allowed(&refused), "{refused:?}");
    assert!(refused.to_string().contains("a thread that only reads cannot edit an item's title or body"), "{refused}");
    assert_eq!(w.item(&its_own).body, "");

    let writer = w.thread(Some(&launch), "The press kit");
    let item = task(&mut w, &kit, "Write the release text");
    w.claim(&writer, &item, HOUR).unwrap();
    w.pass(2 * HOUR);
    let refused = w.refused(World::agent(&writer), body(&item, "Late words."));
    assert!(not_allowed(&refused), "{refused:?}");
    assert_eq!(w.item(&item).body, "The first draft of the spec.");
}

/// The claim's holder speaking for its item is activity: idle from now,
/// its nudge and stalled count cleared. The member's and Hive's edits are
/// not the holder's activity.
#[test]
fn the_holders_update_touches_its_claim() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let hive = w.hive(&launch);
    let holder = w.thread(Some(&launch), "The press kit");
    let item = task(&mut w, &kit, "Write the release text");
    w.claim(&holder, &item, 4 * HOUR).unwrap();
    let claimed = w.item(&item).claim.unwrap();

    w.pass(30 * MINUTE);
    w.ok(w.member(), body(&item, "The member's spec."));
    w.ok(World::agent(&hive), title(&item, "Hive's title"));
    assert_eq!(w.item(&item).claim.unwrap().active_at, claimed.active_at, "only the holder's word is its activity");

    w.pass(30 * MINUTE);
    w.ok(World::agent(&holder), body(&item, "The holder's spec."));
    let claim = w.item(&item).claim.unwrap();
    assert_eq!(claim.active_at, Some(w.now));
    assert_eq!(claim.nudged_at, None);
    assert_eq!(claim.idle_check_ins, 0);
    assert_eq!((claim.thread, claim.epoch), (claimed.thread, claimed.epoch), "the claim is the same claim");
}

/// A run whose claim was taken over never rewrites the new holder's item,
/// with or without its old epoch; an epoch that is not the claim's is
/// refused even from the holder and from the Hive. The holder naming its
/// claim, and the Hive naming none, update it.
#[test]
fn a_stale_run_never_overwrites_the_new_holders_item() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let hive = w.hive(&launch);
    let first = w.thread(Some(&launch), "First writer");
    let second = w.thread(Some(&launch), "Second writer");
    let item = task(&mut w, &kit, "Write the release text");
    w.claim(&first, &item, HOUR).unwrap();
    let old = w.item(&item).claim.unwrap().epoch;
    w.pass(2 * HOUR);
    w.claim(&second, &item, HOUR).unwrap();
    let new = w.item(&item).claim.unwrap().epoch;
    assert!(new > old);

    for epoch in [None, Some(old)] {
        let refused = w.refused(World::agent(&first), update(&item, None, Some("The old run's spec."), epoch));
        assert!(conflict(&refused) && refused.to_string().contains("stale run"), "{refused}");
    }
    for by in [&second, &hive] {
        let refused = w.refused(World::agent(by), update(&item, None, Some("An old claim's spec."), Some(old)));
        assert!(refused.to_string().contains("stale run"), "{refused}");
    }
    assert_eq!(w.item(&item).body, "The first draft of the spec.");

    w.ok(World::agent(&second), update(&item, None, Some("The new holder's spec."), Some(new)));
    w.ok(World::agent(&hive), update(&item, Some("Hive's title"), None, None));
    let row = w.item(&item);
    assert_eq!((row.title.as_str(), row.body.as_str()), ("Hive's title", "The new holder's spec."));
}

/// A Home thread (outside every project) updates an item it sees, but never
/// one another thread holds the claim on.
#[test]
fn home_updates_what_it_sees_but_never_a_claimed_item() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let home = w.thread(None, "Setting up");
    let writer = w.thread(Some(&launch), "The press kit");
    let item = task(&mut w, &kit, "Write the release text");

    w.ok(World::agent(&home), body(&item, "Home's spec."));
    assert_eq!(w.item(&item).body, "Home's spec.");

    w.claim(&writer, &item, HOUR).unwrap();
    let refused = w.refused(World::agent(&home), body(&item, "Home again."));
    assert!(conflict(&refused) && refused.to_string().contains("stale run"), "{refused}");
    assert_eq!(w.item(&item).body, "Home's spec.");
}

/// A parked item is still owed and is updated; a closed or dropped one is
/// refused as a conflict, before its input is read.
#[test]
fn a_parked_item_is_updated_and_a_closed_or_dropped_one_is_not() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let parked = task(&mut w, &kit, "Later");
    w.ok(w.member(), Command::ItemPark(ItemPark { item: parked.clone(), until: Some(w.now + 7 * DAY), event: None, epoch: None }));
    assert_eq!(w.item(&parked).state, ItemState::Later);
    w.ok(w.member(), body(&parked, "Picked up after the call."));
    assert_eq!(w.item(&parked).body, "Picked up after the call.");
    assert_eq!(w.item(&parked).state, ItemState::Later, "updating it does not bring it back");

    let closed = task(&mut w, &kit, "Closed");
    w.close(&closed, "Shipped.");
    let dropped = task(&mut w, &kit, "Dropped");
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: dropped.clone(), note: "Not needed.".into() }));
    for item in [&closed, &dropped] {
        for command in [body(item, "Too late."), title(item, "")] {
            let refused = w.refused(w.member(), command);
            assert!(conflict(&refused), "{item}: {refused:?}");
        }
        assert_eq!(w.item(item).body, "The first draft of the spec.");
    }
}

/// The wire: `item.update` reads its `title`, `body` and `epoch` as
/// optional, a `null` as none.
#[test]
fn the_command_reads_its_fields_as_optional() {
    let item: ItemId = "itm_01JD0000000000000000000000".parse().unwrap();
    let read = |args: serde_json::Value| -> ItemUpdate {
        match serde_json::from_value(json!({ "name": "item.update", "args": args })).unwrap() {
            Command::ItemUpdate(a) => a,
            other => panic!("{other:?}"),
        }
    };
    let a = read(json!({ "item": item }));
    assert_eq!((a.title, a.body, a.epoch), (None, None, None));
    let a = read(json!({ "item": item, "title": null, "body": "", "epoch": 3 }));
    assert_eq!((a.title, a.body.as_deref(), a.epoch), (None, Some(""), Some(3)));
}
