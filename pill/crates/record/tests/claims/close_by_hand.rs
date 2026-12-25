//! Who says an item that closes by hand is done: a member or the hub; the
//! project's Hive, for an item held for agents or no one, claimed or not;
//! the thread whose claim it is, and a helper of that thread. A lapsed claim
//! is still its thread's to close until the hub's next tick takes it; after
//! the tick the thread claims the item again first, then closes it. A thread
//! of another project, a rival of the holder, a stale or handed-on run, a
//! thread that never claimed it, and a routine or caller from outside are
//! refused, each with a reason it can act on.
//!
//! Run with `cargo test -p pill-record --test claims close_by_hand::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn close(item: &ItemId, epoch: Option<u64>) -> Command {
    Command::ItemClose(ItemClose {
        retention_sources: Default::default(),
        item: item.clone(),
        proof: ProofOf::Manual { note: "Done".into() },
        version: None,
        epoch,
        result: None,
        tags: Vec::new(),
    })
}

/// A project with an outcome, a worker thread in it, and an item held for
/// agents that closes by hand.
struct Shop {
    w: World,
    launch: ProjectId,
    worker: ThreadId,
    item: ItemId,
}

fn shop() -> Shop {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let worker = w.thread(Some(&launch), "The press kit");
    let mut text = item_under(&kit, "Write the release text");
    text.holder = Some(Holder::Agent { role: None });
    let (item, _) = w.file(w.member(), text);
    Shop { w, launch, worker, item }
}

/// A helper `parent` starts under itself, in the project's workhorse role.
fn helper_under(w: &mut World, project: &ProjectId, parent: &ThreadId) -> ThreadId {
    let mut helper = new_thread(Some(project), "The review");
    helper.role = Some(w.project_role(project, ProjectRole::Workhorse));
    helper.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(World::agent(parent), Command::ThreadCreate(helper)))
}

fn says(refused: &Rejected, words: &str) {
    assert!(refused.to_string().contains(words), "{refused} does not say `{words}`");
}

#[test]
fn the_projects_hive_closes_an_item_a_worker_holds() {
    let Shop { mut w, launch, worker, item } = shop();
    w.claim(&worker, &item, HOUR).unwrap();
    let hive = w.hive(&launch);
    w.ok(World::agent(&hive), close(&item, None));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

#[test]
fn the_projects_hive_closes_an_item_nobody_claimed() {
    let Shop { mut w, launch, item, .. } = shop();
    let hive = w.hive(&launch);
    w.ok(World::agent(&hive), close(&item, None));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

#[test]
fn another_projects_hive_does_not_close_it() {
    let Shop { mut w, worker, item, .. } = shop();
    let other = w.project("Autumn fair");
    let theirs = w.hive(&other);

    // Unclaimed: it is not that Hive's, and it could not claim it either,
    // so it is not told to.
    let refused = w.refused(World::agent(&theirs), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "this thread is not in its project");
    assert!(!refused.to_string().contains("claim it first"), "{refused}");

    // Claimed by the project's worker: newer work it never overwrites.
    w.claim(&worker, &item, HOUR).unwrap();
    let refused = w.refused(World::agent(&theirs), close(&item, None));
    says(&refused, "stale run");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

#[test]
fn a_helper_of_the_holder_closes_it() {
    let Shop { mut w, launch, worker, item } = shop();
    w.claim(&worker, &item, HOUR).unwrap();
    let review = helper_under(&mut w, &launch, &worker);
    w.ok(World::agent(&review), close(&item, None));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

/// A lease that lapsed, before the hub's tick takes the claim and with
/// nobody taking the item over, is still the thread's to finish.
#[test]
fn the_holder_closes_its_item_after_its_lease_lapsed_before_the_tick() {
    let Shop { mut w, worker, item, .. } = shop();
    w.claim(&worker, &item, HOUR).unwrap();
    let epoch = w.item(&item).claim.unwrap().epoch;
    w.pass(2 * HOUR);
    let claim = w.item(&item).claim.expect("no tick ran, so the claim is still there");
    assert!(claim.lease_until <= w.now, "the lease lapsed");
    w.ok(World::agent(&worker), close(&item, Some(epoch)));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

/// A thread at Home (no project, no role) may claim a project's item, so
/// closing it unclaimed tells it to claim it first; claimed, it closes.
/// Another project's Hive, which may not claim it, is never told to.
#[test]
fn a_thread_at_home_is_told_to_claim_it_first_then_closes_it() {
    let Shop { mut w, item, .. } = shop();
    let home = w.thread(None, "At home");
    let refused = w.refused(World::agent(&home), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "claim it first (`item_claim`), then close it");
    assert!(!refused.to_string().contains("not in its project"), "{refused}");
    w.claim(&home, &item, HOUR).unwrap();
    w.ok(World::agent(&home), close(&item, None));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

/// A thread of another project is never told to claim this project's item:
/// every thread of a project holds a role of its own project (a member's is
/// its Hive, one a thread starts takes its starter's, and a thread at Home
/// may not start one in a project), so `may::pick_up` holds it back, and the
/// hint needs a thread at Home besides. Closing it unclaimed says only that
/// it is not in its project.
#[test]
fn a_thread_of_another_project_is_never_told_to_claim_it() {
    let Shop { mut w, item, .. } = shop();
    let other = w.project("Autumn fair");
    // No thread of another project without a role of its own: a thread at
    // Home may not start one there.
    let home = w.thread(None, "At home");
    let refused = w.refused(World::agent(&home), Command::ThreadCreate(new_thread(Some(&other), "Stalls")));
    says(&refused, "a thread starts threads in its own project");
    // Its workhorse, in its own project's role.
    let stalls = w.thread(Some(&other), "Stalls");
    let refused = w.refused(World::agent(&stalls), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "this thread is not in its project");
    assert!(!refused.to_string().contains("claim it first"), "{refused}");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

/// A thread at Home is never pointed at an item a sealed compartment keeps
/// from it: closing it unclaimed says only that it is not in its project.
#[test]
fn a_thread_at_home_is_not_told_to_claim_a_sealed_compartments_item() {
    let Shop { mut w, launch, item, .. } = shop();
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: launch.clone(), compartment: Some(vault) }));
    let home = w.thread(None, "At home");
    let refused = w.refused(World::agent(&home), close(&item, None));
    assert!(!refused.to_string().contains("claim it first"), "{refused}");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

/// An item in no project, owed by `thread`, that closes by hand and is
/// held for agents.
fn owed_by(thread: &ThreadId, title: &str) -> ItemFile {
    ItemFile {
        retention_sources: Default::default(),
        target: None,
        id: None,
        project: None,
        outcome: None,
        thread: Some(thread.clone()),
        title: title.into(),
        body: String::new(),
        rank: None,
        holder: Some(Holder::Agent { role: None }),
        closes_on: ClosesOn::Manual,
        waits_on: Vec::new(),
        gate: Vec::new(),
        things: Vec::new(),
        source: None,
        claim: None,
        max_runs: None,
        place: None,
        paths: Vec::new(),
        repo: None,
        auto_dispatch: None,
        lanes: Vec::new(),
        touches: Vec::new(),
    }
}

/// A thread at Home and an item in no project share no project: an item a
/// sealed helper outside projects owes (its compartment's through its
/// root) is never one Home is told to claim. Closing it unclaimed is
/// refused (as not there, or not Home's), the item stays open, and the
/// refusal never says to claim it first.
#[test]
fn a_thread_at_home_is_not_told_to_claim_a_sealed_helpers_projectless_item() {
    let mut w = World::new();
    let vaulted = w.project("Client audit");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vaulted.clone(), compartment: Some(vault) }));
    let root = w.thread(Some(&vaulted), "The audit");
    let mut create = new_thread(None, "Looks a thing up");
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let (item, _) = w.file(w.member(), owed_by(&helper, "Note the ledger's gaps"));
    assert_eq!(w.item(&item).project, None, "an item in no project");

    let home = w.thread(None, "At home");
    let refused = w.refused(World::agent(&home), close(&item, None));
    // The record's guard answers first: an item Home does not see reads as
    // not there (`setting::guard`), before `may_close_by_hand`, which
    // stays a second line behind it.
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    assert!(!refused.to_string().contains("claim it first"), "{refused}");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

/// An item in no project that Home sees but may not pick up (it is held
/// for a role a thread at Home does not hold): closing it unclaimed is
/// refused as its holder's to close, never with "claim it first", and
/// never said to be outside a project it does not have.
#[test]
fn a_thread_at_home_is_not_told_to_claim_a_projectless_item_it_may_not_pick_up() {
    let mut w = World::new();
    let writer: RoleId = made(&w.ok(
        Actor::Hub,
        Command::RoleCreate(RoleCreate {
            stuck_if_silent: None,
            id: None,
            scope: Scope::Workspace,
            name: "writer".into(),
            model: None,
            harness: None,
            effort: None,
            fallbacks: Vec::new(),
            picks_up: PicksUp::default(),
            may_decide: Vec::new(),
            may_use: MayUse::default(),
            drafts_outward: false,
            asks_first: None,
            at_once: None,
            compact: Compact::default(),
            text: String::new(),
            auto_dispatch: None,
            reads_only: false,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    ));
    let owner = w.thread(None, "Owes it");
    let mut held = owed_by(&owner, "Draft the notes");
    held.holder = Some(Holder::Agent { role: Some(writer) });
    let (item, _) = w.file(w.member(), held);
    assert_eq!(w.item(&item).project, None, "an item in no project");

    let home = w.thread(None, "At home");
    let refused = w.refused(World::agent(&home), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "closed by its holder");
    assert!(!refused.to_string().contains("claim it first"), "{refused}");
    assert!(!refused.to_string().contains("not in its project"), "{refused}");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

/// The other side: an item in no project that Home sees (one another
/// thread at Home owes) is one a thread at Home is told to claim first.
#[test]
fn a_thread_at_home_is_told_to_claim_an_open_projectless_item_first() {
    let mut w = World::new();
    let owner = w.thread(None, "Owes it");
    let (item, _) = w.file(w.member(), owed_by(&owner, "Tidy the notes"));
    let home = w.thread(None, "At home");
    let refused = w.refused(World::agent(&home), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "claim it first (`item_claim`), then close it");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

/// Once the hub's tick has taken the lapsed claim, the item is unclaimed:
/// the thread is told to claim it again, and its old epoch is a stale run's.
/// Claimed again, it closes.
#[test]
fn after_the_tick_the_holder_claims_again_then_closes() {
    let Shop { mut w, worker, item, .. } = shop();
    w.claim(&worker, &item, HOUR).unwrap();
    let old = w.item(&item).claim.unwrap().epoch;
    w.pass(2 * HOUR);
    w.tick();
    assert!(w.item(&item).claim.is_none(), "the tick took the lapsed claim");

    let refused = w.refused(World::agent(&worker), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "this item is unclaimed; claim it first (`item_claim`), then close it");
    assert_eq!(w.item(&item).state, ItemState::Open);

    w.claim(&worker, &item, HOUR).unwrap();
    let new = w.item(&item).claim.unwrap().epoch;
    assert!(new > old);
    let refused = w.refused(World::agent(&worker), close(&item, Some(old)));
    says(&refused, "stale run");
    assert_eq!(w.item(&item).state, ItemState::Open);
    w.ok(World::agent(&worker), close(&item, Some(new)));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

#[test]
fn a_stale_epoch_is_refused_even_from_the_holder() {
    let Shop { mut w, worker, item, .. } = shop();
    w.claim(&worker, &item, HOUR).unwrap();
    let epoch = w.item(&item).claim.unwrap().epoch;
    let refused = w.refused(World::agent(&worker), close(&item, Some(epoch + 1)));
    says(&refused, "stale run");
    assert_eq!(w.item(&item).state, ItemState::Open);
}

/// Taken over after its lease lapsed and then let go by the new holder, the
/// first run is still fenced: it claims again before it closes. The project's
/// Hive is not fenced.
#[test]
fn a_run_whose_claim_was_handed_on_is_refused() {
    let Shop { mut w, launch, worker, item } = shop();
    let second = w.thread(Some(&launch), "Second writer");
    w.claim(&worker, &item, HOUR).unwrap();
    w.pass(2 * HOUR);
    w.claim(&second, &item, HOUR).unwrap();
    w.ok(World::agent(&second), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
    let item_now = w.item(&item);
    assert!(item_now.claim.is_none());
    assert_eq!(item_now.fenced.as_ref().map(|f| &f.thread), Some(&worker));

    let refused = w.refused(World::agent(&worker), close(&item, None));
    says(&refused, "claim was handed on");
    assert_eq!(w.item(&item).state, ItemState::Open);

    let hive = w.hive(&launch);
    w.ok(World::agent(&hive), close(&item, None));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

#[test]
fn a_rival_thread_is_refused() {
    let Shop { mut w, launch, worker, item } = shop();
    let rival = w.thread(Some(&launch), "Second writer");
    w.claim(&worker, &item, HOUR).unwrap();
    let refused = w.refused(World::agent(&rival), close(&item, None));
    says(&refused, "stale run");
    says(&refused, worker.as_str());
    assert_eq!(w.item(&item).state, ItemState::Open);
}

#[test]
fn a_thread_that_never_claimed_it_is_told_to_claim_it_first() {
    let Shop { mut w, worker, item, .. } = shop();
    let refused = w.refused(World::agent(&worker), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "unclaimed; claim it first");
    assert_eq!(w.item(&item).state, ItemState::Open);
    // Claimed, it closes.
    w.claim(&worker, &item, HOUR).unwrap();
    w.ok(World::agent(&worker), close(&item, None));
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

/// An item held by a member is the member's to say done: not even the
/// project's Hive closes it by hand. The member does.
#[test]
fn an_item_a_member_holds_is_closed_by_the_member_not_hive() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let mut proofread = item_under(&kit, "Proofread the notes");
    proofread.holder = Some(Holder::Member { member: w.owner.clone() });
    let (item, _) = w.file(w.member(), proofread);
    let hive = w.hive(&launch);
    let refused = w.refused(World::agent(&hive), close(&item, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    says(&refused, "closed by its holder; this one is held by a member");
    w.close(&item, "Read");
    assert_eq!(w.item(&item).state, ItemState::Closed);
}

/// The project's Hive is told how to close an item a system holds: take
/// hold of it first, which it may, and then the close goes through. Nobody
/// else is pointed there: not a worker, not another project's Hive, and not
/// the Hive itself for an item a member, someone outside or a timer holds.
#[test]
fn only_the_projects_hive_is_told_to_take_hold_of_a_systems_item() {
    const HINT: &str = "; if you mean to close it by hand, take hold with item_hold first";
    let Shop { mut w, launch, worker, .. } = shop();
    let hive = w.hive(&launch);
    let other = w.project("Autumn fair");
    let theirs = w.hive(&other);
    let kit = w.outcome(&launch, "Print run");
    let held_by = |w: &mut World, holder: Holder| {
        let mut held = item_under(&kit, &format!("Held by {}", holder.kind()));
        held.holder = Some(holder);
        w.file(w.member(), held).0
    };
    let (until, owner) = (w.now + DAY, w.owner.clone());
    let system = held_by(&mut w, Holder::System { name: "merge-train".into() });

    let refused = w.refused(World::agent(&hive), close(&system, None));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if *reason == format!("an item that closes by hand is closed by its holder; this one is held by the system{HINT}")), "{refused:?}");
    for by in [&worker, &theirs] {
        let refused = w.refused(World::agent(by), close(&system, None));
        assert!(!refused.to_string().contains("item_hold"), "{refused}");
    }
    for holder in [Holder::Member { member: owner }, Holder::Outside { who: "The caterer".into() }, Holder::Time { until }] {
        let item = held_by(&mut w, holder);
        let refused = w.refused(World::agent(&hive), close(&item, None));
        says(&refused, "closed by its holder; this one is held by");
        assert!(!refused.to_string().contains("item_hold"), "{refused}");
    }

    // As it was told.
    let hold = Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: system.clone(), holder: Holder::Agent { role: None }, note: None, epoch: None, auto_dispatch: None, handoff: None, handoff_post: None });
    w.ok(World::agent(&hive), hold);
    w.ok(World::agent(&hive), close(&system, None));
    assert_eq!(w.item(&system).state, ItemState::Closed);
}

/// The edges, one row each: helpers after the lease lapsed and helpers of
/// helpers close; the Hive does not close items held by a time, someone
/// outside or a system; a routine and a caller from outside are refused.
#[test]
fn the_edges_of_closing_by_hand() {
    enum By {
        Helper { lapsed: bool },
        HelperOfHelper,
        Hive(Holder),
        Routine,
        Outside,
    }
    let rows: Vec<(&str, By, Option<&str>)> = vec![
        ("a helper, once its parent's lease lapsed", By::Helper { lapsed: true }, None),
        ("a helper, while its parent's lease runs", By::Helper { lapsed: false }, None),
        ("a helper of a helper", By::HelperOfHelper, None),
        ("Hive, on an item held until a time", By::Hive(Holder::Time { until: 0 }), Some("held by a timer")),
        ("Hive, on an item held outside", By::Hive(Holder::Outside { who: "The caterer".into() }), Some("held by someone outside")),
        ("Hive, on an item a system holds", By::Hive(Holder::System { name: "ci".into() }), Some("held by the system")),
        // A running routine is stopped before the close: it never says done.
        ("a routine", By::Routine, Some("not `item.close`")),
        ("a caller from outside", By::Outside, Some("closed by its holder")),
    ];
    for (what, by, refused) in rows {
        let Shop { mut w, launch, worker, item } = shop();
        let (actor, item) = match by {
            By::Helper { lapsed } => {
                w.claim(&worker, &item, HOUR).unwrap();
                let review = helper_under(&mut w, &launch, &worker);
                if lapsed {
                    w.pass(2 * HOUR);
                }
                (World::agent(&review), item)
            }
            By::HelperOfHelper => {
                w.claim(&worker, &item, HOUR).unwrap();
                let review = helper_under(&mut w, &launch, &worker);
                let deeper = helper_under(&mut w, &launch, &review);
                (World::agent(&deeper), item)
            }
            By::Hive(holder) => {
                let kit = w.outcome(&launch, "Catering");
                let mut held = item_under(&kit, "The food arrives");
                held.holder = Some(match holder {
                    Holder::Time { .. } => Holder::Time { until: w.now + DAY },
                    other => other,
                });
                let (held, _) = w.file(w.member(), held);
                (World::agent(&w.hive(&launch)), held)
            }
            By::Routine => {
                w.claim(&worker, &item, HOUR).unwrap();
                let create = serde_json::json!({ "name": "routine.create", "args": {
                    "scope": { "kind": "project", "project": launch },
                    "name": "Sweep", "when": { "kind": "manual" },
                    "does": { "kind": "turn", "text": "Sum up", "thread": worker },
                } });
                let routine: RoutineId = made(&w.ok(w.member(), serde_json::from_value(create).unwrap()));
                w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
                (Actor::Routine { routine }, item)
            }
            By::Outside => {
                w.claim(&worker, &item, HOUR).unwrap();
                (Actor::Outside { name: "ci".into() }, item)
            }
        };
        match refused {
            None => {
                w.ok(actor, close(&item, None));
                assert_eq!(w.item(&item).state, ItemState::Closed, "{what}");
            }
            Some(words) => {
                let no = w.refused(actor, close(&item, None));
                assert!(no.to_string().contains(words), "{what}: {no} does not say `{words}`");
                assert_eq!(w.item(&item).state, ItemState::Open, "{what}");
            }
        }
    }
}

/// B118: a proof of the wrong kind is refused with how the item closes:
/// `manual` with a note for an item filed with no `closes_on`, the check to
/// report once it passes, the ask whose answer closes it, and for an event
/// no `proof` at all (the record does not check that it happened; it closes
/// the item when it is reported). Each name is written as a JSON string.
#[test]
fn a_proof_of_the_wrong_kind_is_told_how_the_item_closes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    // A real ask for the item that names the ask it closes on.
    let asker = w.thread(Some(&launch), "The release notes");
    let raise: AskRaise = serde_json::from_value(serde_json::json!({
        "thread": asker,
        "title": "Ship the release notes?",
        "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
        "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
    }))
    .expect("an ask");
    let named_ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    let mut file_closing_on = |closes_on: ClosesOn| {
        let mut text = item_under(&kit, "Write the release text");
        text.closes_on = closes_on;
        w.file(w.member(), text).0
    };
    let by_hand = file_closing_on(ClosesOn::Manual);
    let on_check = file_closing_on(ClosesOn::Check { name: "ci \"main\"".into(), version: None });
    let on_event = file_closing_on(ClosesOn::Event { pattern: "deploy.done".into() });
    let on_any_answer = file_closing_on(ClosesOn::Answer { ask: None });
    let on_named_answer = file_closing_on(ClosesOn::Answer { ask: Some(named_ask.clone()) });

    let ask = AskId::parse("ask_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    let done = || ProofOf::Manual { note: "Done".into() };
    let mut close_with = |item: &ItemId, proof: ProofOf| {
        w.refused(w.member(), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof, version: None, epoch: None, result: None, tags: Vec::new() }))
    };

    let refused = close_with(&by_hand, ProofOf::Answer { ask: ask.clone() });
    says(&refused, "the item closes on its holder's word; this proof is of another kind (`answer`)");
    says(&refused, r#"use proof: {"kind": "manual", "note": "..."}"#);

    let refused = close_with(&on_check, done());
    says(&refused, "the item closes on a check; this proof is of another kind (`manual`)");
    says(&refused, r#"once the check `ci "main"` passes, report it with proof: {"kind": "check", "name": "ci \"main\""}"#);
    assert!(!refused.to_string().contains("version"), "no version is needed: {refused}");

    let refused = close_with(&on_event, done());
    says(&refused, "the item closes on an event; this proof is of another kind (`manual`)");
    says(&refused, "it closes by itself when the event `deploy.done` is reported");
    assert!(!refused.to_string().contains("use proof:") && !refused.to_string().contains(r#""kind": "event""#), "no proof to send for an event: {refused}");

    let refused = close_with(&on_any_answer, done());
    says(&refused, "the item closes on an answer; this proof is of another kind (`manual`)");
    says(&refused, "it closes once an ask raised on this item is answered");
    assert!(!refused.to_string().contains('<'), "no placeholder id: {refused}");

    let refused = close_with(&on_named_answer, done());
    says(&refused, &format!(r#"it closes once ask {named_ask} is answered, with proof: {{"kind": "answer", "ask": "{named_ask}"}}"#));

    for item in [&by_hand, &on_check, &on_event, &on_any_answer, &on_named_answer] {
        assert_eq!(w.item(item).state, ItemState::Open, "{item} is still open");
    }

    // The proof it names closes it.
    w.ok(w.member(), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: by_hand.clone(), proof: done(), version: None, epoch: None, result: None, tags: Vec::new() }));
    assert_eq!(w.item(&by_hand).state, ItemState::Closed);
}

/// B118 (P2-2): an item that closes on a check pinned to a version is told
/// the check and the top-level `version` the proof is made for (not inside
/// `proof`); sending both closes it.
#[test]
fn a_wrong_proof_for_a_pinned_check_names_the_version_it_needs() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let mut text = item_under(&kit, "Ship the build");
    text.closes_on = ClosesOn::Check { name: "ci".into(), version: Some("1.2.0".into()) };
    let (item, _) = w.file(w.member(), text);

    let refused = w.refused(
        w.member(),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "Done".into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    );
    says(&refused, "the item closes on a check; this proof is of another kind (`manual`)");
    says(&refused, r#"once the check `ci` passes, report it with proof: {"kind": "check", "name": "ci"} and top-level "version": "1.2.0""#);

    w.ok(
        w.member(),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Check { name: "ci".into(), thing: None }, version: Some("1.2.0".into()), epoch: None, result: None, tags: Vec::new() }),
    );
    assert_eq!(w.item(&item).state, ItemState::Closed);
}
