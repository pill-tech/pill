//! Hub-direct dispatch (HM-3, HM-3b): a ready item held for a project's
//! role (not Hive), ungated, with `auto_dispatch` on, is claimed by a fresh
//! worker thread in that role, started by the hub itself, with no Hive turn:
//! when it is filed, when what it waits on closes, when room frees in its
//! role and when the role is given more. Highest rank first, within the
//! role's `at_once`; never beside claimed work it overlaps (named overlaps,
//! or paths that touch a claimed item's or a running thread's). Gated,
//! opted-out, Hive-held, unheld, sent-back, stuck or past-its-limit items,
//! and anything in a held project or while the hub is paused, are Hive's,
//! as before. What a worker lets go of, or whose lease lapses, is never
//! started again by the hub on its own.
//!
//! Run with `cargo test -p pill-record --test hive auto_dispatch::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const DISPATCHED: &str = "dispatch:";
/// What a trailing edge's check-in is told (`hub::PENDING_LINE`).
const PENDING: &str = "Work came while a check-in ran or just after one";

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The project's hidden Hive workers (check-ins and scoped workers) not archived.
fn hive_workers(w: &World, project: &ProjectId) -> Vec<Thread> {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .collect()
}

/// The thread that holds an item's claim.
fn claimer(w: &World, item: &ItemId) -> Option<ThreadId> {
    w.item(item).claim.map(|c| c.thread)
}

/// The first message the hub queued for a worker it started.
fn handoff(w: &World, thread: &ThreadId) -> QueuedMessage {
    let row = thread_row(w, thread);
    row.queued
        .iter()
        .find(|m| m.id.starts_with(DISPATCHED))
        .cloned()
        .unwrap_or_else(|| panic!("no hand-off queued for {thread}: {:?}", row.queued))
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file
}

fn member_files(w: &mut World, file: ItemFile) -> (ItemId, Applied) {
    let applied = w.ok(w.member(), Command::ItemFile(file));
    match &applied.output {
        Output::Filed { item, .. } => (item.clone(), applied),
        other => panic!("filing gave {other:?}"),
    }
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// Starts a thread's turn and hands it what waits in its queue.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap()
}

/// A worker closes the item it holds, by hand, with a note.
fn worker_closes(w: &mut World, worker: &ThreadId, item: &ItemId, note: &str) -> Applied {
    w.ok(
        World::agent(worker),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: note.into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    )
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) -> Applied {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(at_once),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    )
}

/// A project with an outcome, its workhorse and a reviewer of its own.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let scope = Scope::Project { project: project.clone() };
    let reviewer = w.role("Reviewer", |r| r.scope = scope);
    (project, outcome, workhorse, reviewer)
}

/// The change started no Hive turn: no hidden worker made, none told.
fn no_hive_turn(applied: &Applied) {
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "Hive was told: {:?}", events_of(&applied.events, EventKind::HiveTold));
    for made in events_of(&applied.events, EventKind::ThreadCreated) {
        assert_ne!(made.detail["hidden"], true, "a hidden Hive worker was opened: {made:?}");
    }
}

/// The one `item.dispatched` a change brought for `item`: the worker.
fn dispatched_in(applied: &Applied, item: &ItemId) -> ThreadId {
    let found: Vec<&Event> = events_of(&applied.events, EventKind::ItemDispatched).into_iter().filter(|e| e.row.id == item.as_str()).collect();
    assert_eq!(found.len(), 1, "dispatched once: {:?}", applied.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    found[0].detail["thread"].as_str().unwrap().parse().unwrap()
}

/// A worker the hub started: visible, in `role`, of the project, under the
/// item's outcome, holding the item's claim, its first message queued.
fn is_worker(w: &World, thread: &ThreadId, item: &ItemId, role: &RoleId) {
    let row = thread_row(w, thread);
    assert_eq!(row.role.as_ref(), Some(role));
    assert!(!row.origin.is_hidden_hub(), "a worker, never a hidden Hive worker");
    assert!(matches!(row.origin, ThreadOrigin::Hub { hidden: false, .. }), "{:?}", row.origin);
    let it = w.item(item);
    assert_eq!(row.project, it.project);
    assert_eq!(row.outcomes, it.outcome.iter().cloned().collect::<Vec<_>>());
    assert_eq!(row.title, it.title);
    assert_eq!(claimer(w, item).as_ref(), Some(thread));
    assert!(matches!(handoff(w, thread).by, Actor::Hub));
}

// ------------------------------------------------------------ HM-3: playbooks

/// A playbook filed hands step to step, worker to worker: step 1 starts in
/// its role at once; when it closes, step 2 starts in its own, told what
/// step 1 closed with, the things linked to it and the playbook's
/// guidance. No Hive turn at either hand-off.
#[test]
fn a_playbook_hands_off_worker_to_worker_with_no_hive_turn() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let mut build = PlaybookStep {
        title: "Implement".into(),
        role: Some(workhorse.clone()),
        closes_on: ClosesOn::Manual,
        gate: Vec::new(),
        loops: false,
        waits_on: None,
        max_runs: None,
        side_by_side: Vec::new(),
        auto_dispatch: true,
        wait_rules: Vec::new(),
    };
    let review = PlaybookStep { title: "Review".into(), role: Some(reviewer.clone()), ..build.clone() };
    build.max_runs = Some(3);
    let book: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate {
            id: None,
            scope: Scope::Project { project: project.clone() },
            name: "Build gate".into(),
            guidance: "Build on a branch; the reviewer reads the whole diff.".into(),
            steps: vec![build, review],
        }),
    ));
    let filed = w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook: book, outcome: outcome.clone(), title: "Login".into(), repeat: false }));
    no_hive_turn(&filed);
    let steps: Vec<ItemId> = serde_json::from_value(events_of(&filed.events, EventKind::PlaybookFiled)[0].detail["items"].clone()).unwrap();
    let (first, second) = (steps[0].clone(), steps[1].clone());
    let builder = dispatched_in(&filed, &first);
    is_worker(&w, &builder, &first, &workhorse);
    let told = handoff(&w, &builder).text;
    assert!(told.contains("Login: Implement") && told.contains(first.as_str()), "{told}");
    assert!(told.contains("The press kit") && told.contains("Build gate") && told.contains("the reviewer reads the whole diff"), "{told}");
    assert!(told.contains("`item_close`"), "{told}");
    // Step 2 waits on step 1.
    assert_eq!(claimer(&w, &second), None);
    assert!(hive_workers(&w, &project).is_empty());

    // Step 1's worker links its branch, then closes it with its proof.
    let thing: ThingId = made(&w.ok(
        World::agent(&builder),
        Command::ThingUpsert(ThingUpsert {
            id: None,
            key: "git.example/launch/tree/feat-login".into(),
            kind: "branch".into(),
            source: "git".into(),
            title: Some("feat/login".into()),
            url: Some("https://git.example/launch/tree/feat-login".into()),
            state: None,
            version: Some("4f2c9e1".into()),
            project: None,
        }),
    ));
    w.ok(World::agent(&builder), Command::ThingLink(ThingLink { item: first.clone(), thing, relation: "built on".into() }));
    let closed = worker_closes(&mut w, &builder, &first, "Built on feat/login at 4f2c9e1; 42 tests pass.");
    no_hive_turn(&closed);
    let checker = dispatched_in(&closed, &second);
    assert_ne!(checker, builder);
    is_worker(&w, &checker, &second, &reviewer);
    let told = handoff(&w, &checker).text;
    for words in ["Login: Review", "Login: Implement", first.as_str(), "42 tests pass", "feat/login", "https://git.example/launch/tree/feat-login", "4f2c9e1", "the reviewer reads the whole diff"] {
        assert!(told.contains(words), "{words:?} in {told}");
    }
    assert!(hive_workers(&w, &project).is_empty(), "no Hive turn for a routine hand-off");
}

/// A playbook step that opts out (`auto_dispatch: false`) and a Keep step
/// (side by side) are Hive's to place: never started by the hub.
#[test]
fn a_step_that_opts_out_and_a_keep_step_go_to_hive() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let step = PlaybookStep {
        title: "Draft".into(),
        role: Some(workhorse.clone()),
        closes_on: ClosesOn::Manual,
        gate: Vec::new(),
        loops: false,
        waits_on: None,
        max_runs: None,
        side_by_side: Vec::new(),
        auto_dispatch: false,
        wait_rules: Vec::new(),
    };
    let sides = PlaybookStep { title: "Try".into(), role: None, side_by_side: vec![workhorse.clone(), reviewer.clone()], auto_dispatch: true, waits_on: Some(Vec::new()), ..step.clone() };
    let book: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: project.clone() }, name: "Drafts".into(), guidance: String::new(), steps: vec![step, sides] }),
    ));
    let filed = w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook: book, outcome: outcome.clone(), title: String::new(), repeat: false }));
    let items: Vec<ItemId> = serde_json::from_value(events_of(&filed.events, EventKind::PlaybookFiled)[0].detail["items"].clone()).unwrap();
    let all: Vec<Item> = w.store.all::<Item>().unwrap().into_iter().filter(|i| i.outcome.as_ref() == Some(&outcome)).collect();
    let draft = w.item(&items[0]);
    assert!(!draft.auto_dispatch);
    assert_eq!(draft.claim, None, "opted out: Hive places it");
    let keep = all.iter().find(|i| i.title.starts_with("Keep one")).expect("a Keep step");
    assert!(!keep.auto_dispatch, "the Keep step asks the member: Hive's");
    // The two side-by-side tries wait on nothing and start, one per role.
    let tries: Vec<&Item> = all.iter().filter(|i| i.title.starts_with("Try (")).collect();
    assert_eq!(tries.len(), 2);
    for one in tries {
        assert!(one.claim.is_some(), "{} started", one.title);
    }
    assert!(!events_of(&filed.events, EventKind::HiveTold).is_empty(), "the opted-out step wakes Hive");
}

// ------------------------------------------------------------ HM-3b: any ready item

/// An item filed ready for a role with room starts a worker at once,
/// claimed in the same change, told the brief and files: no Hive turn.
#[test]
fn a_ready_item_starts_a_worker_in_its_role_with_no_hive_turn() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut file = held_for(&outcome, "Write the press release", &workhorse);
    file.body = "Two paragraphs, the quote from the founder last.".into();
    file.paths = vec!["/srv/press/kit".into()];
    let (item, filed) = member_files(&mut w, file);
    no_hive_turn(&filed);
    let worker = dispatched_in(&filed, &item);
    is_worker(&w, &worker, &item, &workhorse);
    assert!(thread_row(&w, &worker).paths.iter().any(|p| p == "/srv/press/kit"), "the claim gave it the task's paths");
    let told = handoff(&w, &worker).text;
    assert!(told.contains("Two paragraphs, the quote from the founder last.") && told.contains("/srv/press/kit"), "{told}");
    let event = &events_of(&filed.events, EventKind::ItemDispatched)[0];
    assert_eq!(event.detail["role"], workhorse.as_str());
    assert_eq!(event.detail["trigger"], "filed");
    assert!(matches!(event.actor, Actor::Hub));
    let claimed = events_of(&filed.events, EventKind::ItemClaimed);
    assert_eq!(claimed.len(), 1);
    assert!(matches!(claimed[0].actor, Actor::Hub));
    assert!(hive_workers(&w, &project).is_empty());
}

/// Highest rank first, within the role's `at_once` (a worker started and
/// not yet running counts): a slot freed starts the next with no Hive
/// turn, and more room given starts as many more.
#[test]
fn ready_items_drain_into_the_roles_room_in_rank_order() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 2);
    let top = Rank::first();
    let ranks = [Rank::after(&Rank::after(&top)), Rank::after(&top), top.clone()];
    let (a, _) = member_files(&mut w, held_for(&outcome, "A", &workhorse));
    let (b, _) = member_files(&mut w, held_for(&outcome, "B", &workhorse));
    let mut later = Vec::new();
    for (title, rank) in ["C", "D", "E"].iter().zip(ranks.iter()) {
        let mut file = held_for(&outcome, title, &workhorse);
        file.rank = Some(rank.clone());
        let (item, filed) = member_files(&mut w, file);
        assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty(), "{title}: the role is full");
        no_hive_turn(&filed);
        later.push(item);
    }
    let (c, d, e) = (later[0].clone(), later[1].clone(), later[2].clone());
    let worker_a = claimer(&w, &a).expect("A started");
    assert!(claimer(&w, &b).is_some(), "B started");
    for item in [&c, &d, &e] {
        assert_eq!(claimer(&w, item), None);
    }

    // A's turn runs and ends: its slot starts the top-ranked of the rest, E.
    run(&mut w, &worker_a);
    let ended = end(&mut w, &worker_a);
    no_hive_turn(&ended);
    dispatched_in(&ended, &e);
    assert_eq!(claimer(&w, &c), None);
    assert_eq!(claimer(&w, &d), None);

    // More room: the next by rank, D, then C.
    let raised = set_at_once(&mut w, &workhorse, 4);
    no_hive_turn(&raised);
    dispatched_in(&raised, &d);
    dispatched_in(&raised, &c);
    let workers: Vec<ThreadId> = [&a, &b, &c, &d, &e].iter().map(|i| claimer(&w, i).unwrap()).collect();
    let mut distinct = workers.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 5, "one worker per item");
    assert!(hive_workers(&w, &project).is_empty());
}

// ------------------------------------------------------------ overlaps

/// Two items about one thing whose overlap nobody decided: Hive decides,
/// so the hub never starts the second, nor holds it as its own.
#[test]
fn an_undecided_overlap_is_hives_to_decide() {
    let mut w = World::new();
    let (_, outcome, _, reviewer) = launch(&mut w);
    let mut first = held_for(&outcome, "Fix the sign-in check", &reviewer);
    first.things = vec![about("tracker.example/issue/42")];
    let (x, _) = member_files(&mut w, first);
    assert!(claimer(&w, &x).is_some(), "X started");
    let mut second = held_for(&outcome, "Look at the sign-in failure", &reviewer);
    second.things = vec![about("tracker.example/issue/42")];
    let (y, filed) = member_files(&mut w, second);
    assert!(w.item(&y).overlaps.iter().any(|o| o.other == x && o.decision == Decision::Undecided));
    assert_eq!(claimer(&w, &y), None);
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty());
    assert!(!events_of(&filed.events, EventKind::HiveTold).is_empty(), "Hive decides an undecided overlap");
}

/// Every overlap queues the new item behind the one it overlaps.
struct Queues;

impl pill_record::FileDecider for Queues {
    fn decide(&self, _new: &pill_record::Candidate<'_>, _existing: &Item, _thing: &Thing, _rules: &[Rule]) -> pill_record::Verdict {
        pill_record::Verdict { decision: Decision::Queue, rule: None, note: Some("one at a time".into()) }
    }
}

/// A decided overlap, named either way: an item waits while an open item
/// it overlaps is claimed, and starts by itself once that one is let go.
#[test]
fn a_named_overlap_holds_an_item_back_until_the_claimed_one_goes() {
    let mut w = World::with(pill_record::SqliteStore::in_memory().unwrap().with_decider(Box::new(Queues)));
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 1);
    let (p, _) = member_files(&mut w, held_for(&outcome, "Pack the kit", &workhorse));
    let p_worker = claimer(&w, &p).expect("P started");
    let mut e = held_for(&outcome, "Reword the error", &workhorse);
    e.things = vec![about("tracker.example/issue/7")];
    let (e, _) = member_files(&mut w, e);
    assert_eq!(claimer(&w, &e), None, "the workhorse is full");
    let mut n = held_for(&outcome, "Translate the error", &reviewer);
    n.things = vec![about("tracker.example/issue/7")];
    let (n, _) = member_files(&mut w, n);
    assert!(w.item(&e).overlaps.iter().any(|o| o.other == n && o.decision == Decision::Queue), "E names N");
    // A reviewer at hand claims N, though it waits on E.
    let at_hand = w.thread_in(&project, &reviewer, "Reviewer at hand");
    w.claim(&at_hand, &n, HOUR).unwrap();
    // Room in the workhorse: E, named by the claimed N, still waits.
    run(&mut w, &p_worker);
    worker_closes(&mut w, &p_worker, &p, "Packed.");
    let ended = end(&mut w, &p_worker);
    assert!(events_of(&ended.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &e), None, "N, claimed, overlaps it");
    no_hive_turn(&ended);
    let let_go = w.ok(World::agent(&at_hand), Command::ItemRelease(ItemRelease { item: n.clone(), note: None }));
    dispatched_in(&let_go, &e);
}

/// An item whose paths touch a claimed item's, or what a running thread
/// registered it works on, waits until that ends, then starts by itself.
#[test]
fn paths_that_touch_claimed_work_or_a_running_thread_hold_an_item_back() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let mut hub = held_for(&outcome, "Rework the gateway", &workhorse);
    hub.paths = vec!["/srv/repo/crates/hub".into()];
    let (first, _) = member_files(&mut w, hub);
    let first_worker = claimer(&w, &first).expect("started");
    let mut inside = held_for(&outcome, "Review the gateway", &reviewer);
    inside.paths = vec!["/srv/repo/crates/hub/src/gateway.rs".into()];
    let (second, filed) = member_files(&mut w, inside);
    assert_eq!(claimer(&w, &second), None, "its file is inside the claimed item's folder");
    no_hive_turn(&filed);
    // A name that only starts the same is no overlap.
    let mut beside = held_for(&outcome, "Review the hubs page", &reviewer);
    beside.paths = vec!["/srv/repo/crates/hubs".into()];
    let (third, _) = member_files(&mut w, beside);
    assert!(claimer(&w, &third).is_some(), "`crates/hubs` is not inside `crates/hub`");
    let closed = worker_closes(&mut w, &first_worker, &first, "Reworked.");
    dispatched_in(&closed, &second);

    // A running thread that registered `crates/record/src/reduce` holds back an item
    // under it, until its turn ends.
    let busy = w.thread(Some(&project), "Record work");
    w.ok(
        w.member(),
        Command::ThreadRegister(ThreadRegister {
            thread: Some(busy.clone()),
            title: "Record work".into(),
            short_desc: "Changing the record's reducers.".into(),
            focus_paths: Some(vec!["pill/crates/record/src/reduce".into()]),
            lineage_note: None,
            reason: None,
            expect_revision: None,
        }),
    );
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: busy.clone(), text: "Go on".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &busy);
    let mut record = held_for(&outcome, "Review the reducers", &reviewer);
    record.paths = vec!["/srv/repo/pill/crates/record/src/reduce".into()];
    let (fourth, filed) = member_files(&mut w, record);
    assert_eq!(claimer(&w, &fourth), None, "a running thread works there");
    no_hive_turn(&filed);
    let ended = end(&mut w, &busy);
    no_hive_turn(&ended);
    dispatched_in(&ended, &fourth);
}

// ------------------------------------------------------------ never bypassed

/// Gated, opted out, held for Hive, for any role or for no one: never
/// started by the hub; Hive hears of each.
#[test]
fn gated_opted_out_and_hive_or_unheld_items_go_to_hive() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let hive = w.project_role(&project, ProjectRole::Hive);
    let mut gated = held_for(&outcome, "Send the press release", &workhorse);
    gated.gate = vec!["outside".into()];
    let mut opted_out = held_for(&outcome, "Pick the photos", &workhorse);
    opted_out.auto_dispatch = Some(false);
    let hives = held_for(&outcome, "Plan the launch", &hive);
    let mut any = item_under(&outcome, "Anyone's");
    any.holder = Some(Holder::Agent { role: None });
    let nobody = item_under(&outcome, "Nobody's");
    for file in [gated, opted_out, hives, any, nobody] {
        let title = file.title.clone();
        let (item, filed) = member_files(&mut w, file);
        assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty(), "{title}");
        assert_eq!(claimer(&w, &item), None, "{title}");
        assert!(!events_of(&filed.events, EventKind::HiveTold).is_empty(), "{title}: Hive hears of it");
    }
    assert!(!w.item(&w.store.all::<Item>().unwrap().into_iter().find(|i| i.title == "Pick the photos").unwrap().id).auto_dispatch);
}

/// An item sent back (a new round), one past its runs, or one said to be
/// stuck is never started by the hub: Hive places it.
#[test]
fn sent_back_stuck_and_past_its_limit_go_to_hive() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft the notes", &workhorse));
    let worker = claimer(&w, &item).unwrap();
    worker_closes(&mut w, &worker, &item, "Drafted.");
    let back = w.ok(w.member(), Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Too long".into() }));
    assert!(events_of(&back.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &item), None);
    assert_eq!(w.item(&item).round, 1);
    assert!(!events_of(&back.events, EventKind::HiveTold).is_empty(), "Hive hears it was sent back");
    // Another event later never starts it either.
    let (other, again) = member_files(&mut w, held_for(&outcome, "Another", &workhorse));
    dispatched_in(&again, &other);
    assert_eq!(claimer(&w, &item), None);

    let mut spent = held_for(&outcome, "No runs left", &workhorse);
    spent.max_runs = Some(0);
    let (spent, filed) = member_files(&mut w, spent);
    assert_eq!(claimer(&w, &spent), None);
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty());

    // Stuck while it waited for room: room then frees, and it stays.
    set_at_once(&mut w, &workhorse, 1);
    let (blocked, _) = member_files(&mut w, held_for(&outcome, "Blocked", &workhorse));
    assert_eq!(claimer(&w, &blocked), None, "the workhorse is full");
    w.ok(w.member(), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: blocked.clone(), reason: "Waiting on legal".into(), epoch: None }));
    let busy = claimer(&w, &other).unwrap();
    worker_closes(&mut w, &busy, &other, "Done.");
    run(&mut w, &busy);
    end(&mut w, &busy);
    assert_eq!(claimer(&w, &blocked), None, "a stuck item is Hive's");
    let _ = project;
}

/// A paused project or a paused hub starts nothing; resumed, what is ready
/// starts by itself.
#[test]
fn a_held_project_or_a_paused_hub_starts_nothing_until_resumed() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let (item, filed) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &item), None);
    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    dispatched_in(&resumed, &item);

    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let (later, filed) = member_files(&mut w, held_for(&outcome, "Later", &workhorse));
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &later), None);
    let running = w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    dispatched_in(&running, &later);
}

// ------------------------------------------------------------ one claim, no loops

/// Events that come again never start a second worker for an item: one
/// claim, one thread.
#[test]
fn repeated_triggers_never_double_claim() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    let worker = claimer(&w, &item).unwrap();
    set_at_once(&mut w, &workhorse, 3);
    set_at_once(&mut w, &workhorse, 5);
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    end(&mut w, &other);
    // Within the claim's lease.
    w.pass(10 * MINUTE);
    w.tick();
    assert_eq!(claimer(&w, &item), Some(worker.clone()));
    let in_role: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.title == "Draft" && t.role.as_ref() == Some(&workhorse))
        .collect();
    assert_eq!(in_role.len(), 1, "one worker for the item");
}

/// What a worker lets go of is never started again by the hub on its own
/// (no worker after worker on an item each gives up): `auto_dispatch` is
/// turned off and Hive hears of it. So for a lapsed lease. A project
/// stopped lets go of everything and starts it again when resumed.
#[test]
fn let_go_or_lapsed_work_goes_to_hive_never_round_again() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    let worker = claimer(&w, &item).unwrap();
    let let_go = w.ok(World::agent(&worker), Command::ItemRelease(ItemRelease { item: item.clone(), note: Some("Cannot reach the repo".into()) }));
    assert!(events_of(&let_go.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(events_of(&let_go.events, EventKind::ItemAutoDispatchOff).len(), 1);
    assert!(!w.item(&item).auto_dispatch);
    assert_eq!(claimer(&w, &item), None);
    assert!(!events_of(&let_go.events, EventKind::HiveTold).is_empty(), "Hive places it");

    let (lapses, _) = member_files(&mut w, held_for(&outcome, "Lapses", &workhorse));
    assert!(claimer(&w, &lapses).is_some());
    w.pass(2 * HOUR);
    let events = w.tick();
    assert!(events.iter().any(|e| e.kind == EventKind::ItemLeaseLapsed && e.row.id == lapses.as_str()));
    assert!(events.iter().any(|e| e.kind == EventKind::ItemAutoDispatchOff && e.row.id == lapses.as_str()));
    assert!(!events.iter().any(|e| e.kind == EventKind::ItemDispatched && e.row.id == lapses.as_str()));
    assert_eq!(claimer(&w, &lapses), None);

    let (kept, _) = member_files(&mut w, held_for(&outcome, "Kept going", &workhorse));
    assert!(claimer(&w, &kept).is_some());
    w.ok(w.member(), Command::ProjectStop(ProjectPause { project: project.clone(), reason: "Stop".into(), keep: Keep::default() }));
    assert_eq!(claimer(&w, &kept), None);
    assert!(w.item(&kept).auto_dispatch, "a stop is no worker giving up");
    let started = w.ok(w.member(), Command::ProjectStart(OnProject { project: project.clone() }));
    dispatched_in(&started, &kept);
}

/// A worker the hub started that never ran takes its role's room only
/// while it holds its claim: once the lease lapses, the next ready item
/// starts in its place.
#[test]
fn a_worker_that_never_ran_frees_its_room_when_its_lease_lapses() {
    let mut w = World::new();
    let (_, outcome, workhorse, _) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 1);
    let (first, _) = member_files(&mut w, held_for(&outcome, "First", &workhorse));
    assert!(claimer(&w, &first).is_some());
    let (second, _) = member_files(&mut w, held_for(&outcome, "Second", &workhorse));
    assert_eq!(claimer(&w, &second), None, "the started worker takes the one slot");
    w.pass(2 * HOUR);
    let events = w.tick();
    assert!(events.iter().any(|e| e.kind == EventKind::ItemLeaseLapsed && e.row.id == first.as_str()));
    assert!(events.iter().any(|e| e.kind == EventKind::ItemDispatched && e.row.id == second.as_str()), "the slot it held is free");
    assert_eq!(claimer(&w, &first), None, "the lapsed one is Hive's now");
}

// ------------------------------------------------------------ serde

/// Rows written before hub-direct dispatch read as off, so an upgrade never
/// starts the backlog: a row filed off is the same row, and is never
/// started, by a turn's end or a check-in. An item filed now is written
/// on; a playbook step left out is on; a filing left out is `None` (on).
#[test]
fn rows_from_before_read_as_off_and_new_filings_as_on() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    let row = w.item(&item);
    let json = serde_json::to_value(&row).unwrap();
    assert_eq!(json["auto_dispatch"], true, "on is written: {json}");
    assert_eq!(json["auto_dispatches"], 1);
    let mut legacy = json.clone();
    let fields = legacy.as_object_mut().unwrap();
    fields.remove("auto_dispatch");
    fields.remove("auto_dispatches");
    let read: Item = serde_json::from_value(legacy.clone()).unwrap();
    assert!(!read.auto_dispatch && read.auto_dispatches == 0, "a row from before reads as off");
    let mut written = legacy.clone();
    written.as_object_mut().unwrap().insert("auto_dispatch".into(), false.into());
    assert_eq!(serde_json::to_value(&read).unwrap(), written, "off is written, explicitly");

    // Such a row is never started.
    let mut off = held_for(&outcome, "From before", &workhorse);
    off.auto_dispatch = Some(false);
    let (old, _) = member_files(&mut w, off);
    assert_eq!(serde_json::to_value(w.item(&old)).unwrap()["auto_dispatch"], false, "off is said, not left out");
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    end(&mut w, &other);
    for _ in 0..8 {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(!events.iter().any(|e| e.kind == EventKind::ItemDispatched && e.row.id == old.as_str()));
    }
    assert_eq!(claimer(&w, &old), None);

    let step: PlaybookStep = serde_json::from_value(serde_json::json!({ "title": "Build", "closes_on": { "kind": "manual" } })).unwrap();
    assert!(step.auto_dispatch);
    assert!(serde_json::to_value(&step).unwrap().get("auto_dispatch").is_none());
    let step: PlaybookStep = serde_json::from_value(serde_json::json!({ "title": "Build", "closes_on": { "kind": "manual" }, "auto_dispatch": false })).unwrap();
    assert!(!step.auto_dispatch);
    let file: ItemFile = serde_json::from_value(serde_json::json!({ "title": "Draft" })).unwrap();
    assert_eq!(file.auto_dispatch, None);
    let role: Role = serde_json::from_value({
        let mut role = serde_json::to_value(w.store.find::<Role>(workhorse.as_str()).unwrap().unwrap()).unwrap();
        role.as_object_mut().unwrap().remove("auto_dispatch");
        role
    })
    .unwrap();
    assert!(role.auto_dispatch, "a role from before lets the hub start its items");
}

// ------------------------------------------------------------ Step 4: Hive mid-turn (P1-1)

/// The project's Hive discussion with a turn of its own running: what it
/// files or hands on mid-turn is its to place.
fn hive_turn(w: &mut World, project: &ProjectId) -> ThreadId {
    let hive = w.hive(project);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(w, &hive);
    hive
}

fn started_on(w: &mut World, by: &ThreadId, project: &ProjectId, role: &RoleId, item: &ItemId, title: &str) -> Applied {
    let mut create = new_thread(Some(project), title);
    create.role = Some(role.clone());
    create.claim_item = Some(item.clone());
    w.ok(World::agent(by), Command::ThreadCreate(create))
}

/// Hive files a ready item for a role, or hands one on to a role, and
/// starts its worker itself in the same turn: the hub never takes it first.
/// What it leaves unplaced the hub starts as its turn ends; a filing by
/// anyone else starts at once.
#[test]
fn hive_places_what_it_files_or_hands_on_mid_turn_and_the_hub_takes_the_rest() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let hive = hive_turn(&mut w, &project);
    // (a) Filed by Hive, started by Hive.
    let (filed, applied) = w.file(World::agent(&hive), held_for(&outcome, "Write the notes", &workhorse));
    let _ = applied;
    assert_eq!(claimer(&w, &filed), None, "the hub leaves Hive's own filing to it");
    let made = started_on(&mut w, &hive, &project, &workhorse, &filed, "Write the notes");
    assert_eq!(claimer(&w, &filed), Some(made_thread(&made)));
    // (b) Handed on by Hive, started by Hive.
    w.ok(
        World::agent(&hive),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: filed.clone(), holder: Holder::Agent { role: Some(reviewer.clone()) }, note: Some("Review it".into()), epoch: None, auto_dispatch: None, handoff: None, handoff_post: None }),
    );
    assert_eq!(claimer(&w, &filed), None, "the hub leaves Hive's own hand-on to it");
    let made = started_on(&mut w, &hive, &project, &reviewer, &filed, "Review the notes");
    assert_eq!(claimer(&w, &filed), Some(made_thread(&made)));
    // (c) Filed by Hive and left: started as Hive's turn ends, no check-in.
    let (left, _) = w.file(World::agent(&hive), held_for(&outcome, "Left for the hub", &workhorse));
    assert_eq!(claimer(&w, &left), None);
    let ended = end(&mut w, &hive);
    dispatched_in(&ended, &left);
    no_hive_turn(&ended);
    // (d) Filed by anyone else: started at once.
    let (theirs, applied) = member_files(&mut w, held_for(&outcome, "The member's", &workhorse));
    dispatched_in(&applied, &theirs);
}

fn made_thread(applied: &Applied) -> ThreadId {
    made(applied)
}

// ------------------------------------------------------------ parked outcomes (P1-3)

/// Work under a parked outcome, or a part of one, is never started by the
/// hub; it starts once the outcome is resumed.
#[test]
fn work_under_a_parked_outcome_waits_for_its_resume() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let part = w.part(&project, Some(&outcome), "The photos");
    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: outcome.clone(), wake: None }));
    let (direct, filed) = member_files(&mut w, held_for(&outcome, "Write the notes", &workhorse));
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty());
    let (nested, _) = member_files(&mut w, held_for(&part, "Pick the photos", &workhorse));
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    let ended = end(&mut w, &other);
    assert!(events_of(&ended.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &direct), None);
    assert_eq!(claimer(&w, &nested), None, "a part of a parked outcome is parked too");
    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    dispatched_in(&resumed, &direct);
    dispatched_in(&resumed, &nested);
}

// ------------------------------------------------------------ hand-backs (P1-4)

fn hold(w: &mut World, by: &ThreadId, item: &ItemId, role: &RoleId, note: &str) -> Applied {
    w.ok(
        World::agent(by),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder: Holder::Agent { role: Some(role.clone()) }, note: Some(note.into()), epoch: None, auto_dispatch: None, handoff: None, handoff_post: None }),
    )
}

fn told_hive(applied: &Applied, words: &str) -> bool {
    events_of(&applied.events, EventKind::HiveTold).iter().any(|e| e.detail["why"].as_str().is_some_and(|why| why.contains(words)))
}

/// A worker handing its item back to its own role turns the hub off for it
/// and tells Hive; workers handing an item back and forth stop at the hub's
/// limit; `max_runs` counts the hub's starts.
#[test]
fn hand_backs_never_go_round_and_round() {
    let mut w = World::new();
    let (_, outcome, workhorse, reviewer) = launch(&mut w);
    // (a) Back to its own role.
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    let worker = claimer(&w, &item).unwrap();
    let back = hold(&mut w, &worker, &item, &workhorse, "Someone else, please");
    assert!(events_of(&back.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(events_of(&back.events, EventKind::ItemAutoDispatchOff).len(), 1);
    assert!(told_hive(&back, "handed back to the same role"), "{:?}", events_of(&back.events, EventKind::HiveTold));
    assert!(!w.item(&item).auto_dispatch);

    // (b) Back and forth: three starts, then Hive.
    let (bounced, _) = member_files(&mut w, held_for(&outcome, "Bounced", &workhorse));
    let first = claimer(&w, &bounced).unwrap();
    let to_review = hold(&mut w, &first, &bounced, &reviewer, "Review");
    let second = dispatched_in(&to_review, &bounced);
    let to_work = hold(&mut w, &second, &bounced, &workhorse, "Fix it");
    let third = dispatched_in(&to_work, &bounced);
    assert_eq!(w.item(&bounced).auto_dispatches, 3);
    let again = hold(&mut w, &third, &bounced, &reviewer, "Review again");
    assert!(events_of(&again.events, EventKind::ItemDispatched).is_empty());
    assert!(told_hive(&again, "as often as it may"));
    assert!(!w.item(&bounced).auto_dispatch);

    // (c) `max_runs` counts the hub's starts.
    let mut capped = held_for(&outcome, "Capped", &workhorse);
    capped.max_runs = Some(2);
    let (capped, _) = member_files(&mut w, capped);
    let one = claimer(&w, &capped).unwrap();
    let two = dispatched_in(&hold(&mut w, &one, &capped, &reviewer, "Review"), &capped);
    let past = hold(&mut w, &two, &capped, &workhorse, "Fix it");
    assert!(events_of(&past.events, EventKind::ItemDispatched).is_empty());
    assert!(told_hive(&past, "as often as its step allows"));
}

// ------------------------------------------------------------ busy threads, summary (P2-1)

/// A worker idle between turns still holds what it registered: an item
/// whose paths touch it waits until it closes its own.
#[test]
fn an_idle_claimants_focus_paths_hold_an_item_back() {
    let mut w = World::new();
    let (_, outcome, workhorse, reviewer) = launch(&mut w);
    let (a, _) = member_files(&mut w, held_for(&outcome, "Rework the gateway", &workhorse));
    let idle = claimer(&w, &a).unwrap();
    w.ok(
        w.member(),
        Command::ThreadRegister(ThreadRegister { thread: Some(idle.clone()), title: "Gateway".into(), short_desc: "Reworking the gateway.".into(), focus_paths: Some(vec!["crates/hub/src/gateway.rs".into()]), lineage_note: None, reason: None, expect_revision: None }),
    );
    assert!(matches!(thread_row(&w, &idle).state, ThreadState::Asleep | ThreadState::Warm), "idle between turns");
    let mut b = held_for(&outcome, "Review the gateway", &reviewer);
    b.paths = vec!["/srv/repo/crates/hub/src/gateway.rs".into()];
    let (b, _) = member_files(&mut w, b);
    assert_eq!(claimer(&w, &b), None, "the idle claimant works there");
    let closed = worker_closes(&mut w, &idle, &a, "Reworked.");
    dispatched_in(&closed, &b);
}

/// The check-in's ready list leaves out what the hub holds back beside work
/// it overlaps: Hive is not offered it to place by hand.
#[test]
fn the_check_in_is_not_offered_what_the_hub_holds_back() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let mut a = held_for(&outcome, "Rework the gateway", &workhorse);
    a.paths = vec!["/srv/repo/crates/hub".into()];
    let (a, _) = member_files(&mut w, a);
    let worker = claimer(&w, &a).unwrap();
    let mut held = held_for(&outcome, "Held back by the hub", &reviewer);
    held.paths = vec!["/srv/repo/crates/hub/src".into()];
    let (held, _) = member_files(&mut w, held);
    assert_eq!(claimer(&w, &held), None);
    let mut hives = held_for(&outcome, "Hive's to place", &reviewer);
    hives.auto_dispatch = Some(false);
    member_files(&mut w, hives);
    let mut told = None;
    for _ in 0..24 {
        w.pass(10 * MINUTE);
        w.renew(&worker, &a, HOUR).unwrap();
        w.tick();
        let check_in = w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in;
        if let Some(check_in) = check_in {
            let text: String = thread_row(&w, &check_in).queued.iter().map(|m| m.text.clone()).collect();
            if text.contains("Ready, unclaimed") {
                told = Some(text);
                break;
            }
        }
    }
    let told = told.expect("a check-in told what is ready");
    assert!(told.contains("Hive's to place"), "{told}");
    assert!(!told.contains("Held back by the hub"), "{told}");
}

// ------------------------------------------------------------ wakes (P2-2)

/// An item a time readies is started by the hub as its wake fires: Hive is
/// not told it woke.
#[test]
fn a_wake_starts_the_item_without_telling_hive() {
    let mut w = World::new();
    let (_, outcome, workhorse, _) = launch(&mut w);
    let mut later = held_for(&outcome, "After lunch", &workhorse);
    later.waits_on = vec![NewWait { on: WaitOn::Time { at: w.now + HOUR }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (later, filed) = member_files(&mut w, later);
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty(), "it waits on the time");
    w.pass(2 * HOUR);
    let events = w.tick();
    assert!(events.iter().any(|e| e.kind == EventKind::ItemDispatched && e.row.id == later.as_str()), "started as it woke");
    assert!(!events.iter().any(|e| e.kind == EventKind::HiveTold && e.detail["why"].as_str().is_some_and(|why| why.starts_with("Woken"))));
}

// ------------------------------------------------------------ failing roles (P2-3)

/// A worker whose first turn fails keeps its room while it holds its claim:
/// the next item for the role is not started on the failure, nor on another
/// thread's turn ending.
#[test]
fn a_failing_worker_never_burns_through_the_backlog() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 1);
    let (first, _) = member_files(&mut w, held_for(&outcome, "First", &workhorse));
    let worker = claimer(&w, &first).unwrap();
    run(&mut w, &worker);
    let (next, _) = member_files(&mut w, held_for(&outcome, "Next", &workhorse));
    let turn = thread_row(&w, &worker).turn;
    let failed = w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Failed, reason: Some("the harness refused".into()) })).unwrap();
    assert!(events_of(&failed.events, EventKind::ItemDispatched).is_empty());
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    let ended = end(&mut w, &other);
    assert!(events_of(&ended.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &next), None, "the failing worker still takes the role's one slot");
}

// ------------------------------------------------------------ refusals (P2-4)

/// A claim the role refuses is undone whole, turns the hub off for the
/// item, is never tried again, and Hive is told.
#[test]
fn a_refused_claim_is_undone_turned_off_and_told_to_hive() {
    let mut w = World::new();
    let (project, outcome, _, _) = launch(&mut w);
    let scope = Scope::Project { project: project.clone() };
    let picky = w.role("Checker", |r| {
        r.scope = scope;
        r.picks_up = PicksUp { outcomes: Vec::new(), closes_on: vec![ClosesOnKind::Check] };
    });
    let (item, filed) = member_files(&mut w, held_for(&outcome, "Closes by hand", &picky));
    let in_role = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.role.as_ref() == Some(&picky)).count();
    assert_eq!(in_role, 0, "no thread is left of it");
    // Only Hive's worker, told to place it, is made: no worker of the role.
    assert!(events_of(&filed.events, EventKind::ThreadCreated).iter().all(|e| e.detail["hive"] == true), "{:?}", events_of(&filed.events, EventKind::ThreadCreated));
    assert!(events_of(&filed.events, EventKind::ItemClaimed).is_empty() && events_of(&filed.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(events_of(&filed.events, EventKind::ItemAutoDispatchOff).len(), 1);
    assert!(!w.item(&item).auto_dispatch);
    assert!(!events_of(&filed.events, EventKind::HiveTold).is_empty(), "Hive places it");
    // Never tried again.
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    let ended = end(&mut w, &other);
    assert!(events_of(&ended.events, EventKind::ItemAutoDispatchOff).is_empty() && events_of(&ended.events, EventKind::ItemDispatched).is_empty());

    // Refused on a later pass (Hive's turn's end): Hive is told why.
    let hive = hive_turn(&mut w, &project);
    let (later, _) = w.file(World::agent(&hive), held_for(&outcome, "Left by Hive", &picky));
    let ended = end(&mut w, &hive);
    assert!(events_of(&ended.events, EventKind::ItemAutoDispatchOff).iter().any(|e| e.row.id == later.as_str()));
    assert!(told_hive(&ended, "could not start"), "{:?}", events_of(&ended.events, EventKind::HiveTold));
}

// ------------------------------------------------------------ the hand-off (P2-5)

/// The first message names the board threads about the item, who reported
/// it and the note it was handed on with, also when it waited for room.
#[test]
fn the_handoff_names_board_threads_sources_and_the_hold_note() {
    let mut w = World::new();
    let (_, outcome, workhorse, reviewer) = launch(&mut w);
    set_at_once(&mut w, &reviewer, 1);
    let (busy, _) = member_files(&mut w, held_for(&outcome, "Another review", &reviewer));
    let reviewing = claimer(&w, &busy).unwrap();
    let (item, _) = member_files(&mut w, held_for(&outcome, "Build the login", &workhorse));
    let builder = claimer(&w, &item).unwrap();
    let post: Command = serde_json::from_value(serde_json::json!({
        "name": "board.post",
        "args": { "channel": "waves/active", "body": "Step 1 handoff: built on feat/login.", "labels": { "item": item.to_string() } }
    }))
    .unwrap();
    w.ok(World::agent(&builder), post);
    let held = hold(&mut w, &builder, &item, &reviewer, "Read the whole diff at 4f2c9e1.");
    assert!(events_of(&held.events, EventKind::ItemDispatched).is_empty(), "the reviewer is full");
    run(&mut w, &reviewing);
    let ended = end(&mut w, &reviewing);
    let checker = dispatched_in(&ended, &item);
    let told = handoff(&w, &checker).text;
    for words in ["Read the whole diff at 4f2c9e1.", "in waves/active", "Board threads: #", "Reported by: member"] {
        assert!(told.contains(words), "{words:?} in {told}");
    }
}

// ------------------------------------------------------------ switches (P2-7)

/// `item_hold` turns the hub off or on for an item: Hive or the member may
/// turn it on again (its count starts over), a worker only off
/// (`a_workers_auto_dispatch_is_ignored_as_it_hands_an_item_on`). A role
/// turned off leaves its items to Hive; turning it on again is the
/// member's.
#[test]
fn the_hub_is_turned_off_or_on_per_item_and_per_role() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    let worker = claimer(&w, &item).unwrap();
    let toggle = |item: &ItemId, on: bool| {
        Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder: Holder::Agent { role: Some(reviewer.clone()) }, note: None, epoch: None, auto_dispatch: Some(on), handoff: None, handoff_post: None })
    };
    let off = w.ok(World::agent(&worker), toggle(&item, false));
    assert!(events_of(&off.events, EventKind::ItemDispatched).is_empty());
    assert!(!w.item(&item).auto_dispatch);
    let on = w.ok(w.member(), toggle(&item, true));
    dispatched_in(&on, &item);
    assert_eq!(w.item(&item).auto_dispatches, 1, "its count started over");

    // A role turned off: Hive places its items.
    let hive = w.hive(&project);
    let update = |on: bool| RoleUpdate {
        stuck_if_silent: None,
        role: reviewer.clone(),
        name: None,
        model: None,
        harness: None,
        effort: None,
        fallbacks: None,
        picks_up: None,
        may_decide: None,
        may_use: None,
        drafts_outward: None,
        auto_dispatch: Some(on),
        reads_only: None,
        asks_first: None,
        at_once: None,
        compact: None,
        text: None,
        clear: Vec::new(),
        target: None,
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    };
    w.ok(World::agent(&hive), Command::RoleUpdate(update(false)));
    assert!(!w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().auto_dispatch);
    let (theirs, filed) = member_files(&mut w, held_for(&outcome, "Review it", &reviewer));
    assert!(events_of(&filed.events, EventKind::ItemDispatched).is_empty());
    assert_eq!(claimer(&w, &theirs), None);
    assert!(!events_of(&filed.events, EventKind::HiveTold).is_empty(), "Hive places it");
    // On again: the member's, asked of him.
    let asked = w.role_change_asked(&hive, update(true));
    assert_eq!(asked.state, AskState::Answered);
    assert!(!w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().auto_dispatch);
}

// ------------------------------------------------------------ Round 2: Hive's reservations (R2-P1)

fn placing(w: &World, item: &ItemId) -> Option<ThreadId> {
    w.item(item).placing
}

fn started_in(events: &[Event], item: &ItemId) -> bool {
    events.iter().any(|e| e.kind == EventKind::ItemDispatched && e.row.id == item.as_str())
}

/// What a Hive thread files, hands on or leaves mid-turn is reserved for it
/// while it runs: another thread's turn ending, a worker's filing and the
/// check-in tick start none of it (they start what is not reserved), Hive
/// starts its own, and what it leaves starts as its turn ends.
#[test]
fn what_hive_places_mid_turn_is_never_swept_by_anyone_elses_pass() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let (y, _) = member_files(&mut w, held_for(&outcome, "Y", &workhorse));
    let y_worker = claimer(&w, &y).expect("Y started earlier");
    // Its worker took its opening and is idle between turns: Hive never
    // hands on a claim whose worker's first turn is still to come.
    run(&mut w, &y_worker);
    end(&mut w, &y_worker);
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    let hive = hive_turn(&mut w, &project);
    let (x, _) = w.file(World::agent(&hive), held_for(&outcome, "X", &workhorse));
    hold(&mut w, &hive, &y, &reviewer, "Review Y");
    let (z, _) = w.file(World::agent(&hive), held_for(&outcome, "Z", &workhorse));
    for item in [&x, &y, &z] {
        assert_eq!(placing(&w, item), Some(hive.clone()), "reserved for Hive");
        assert_eq!(claimer(&w, item), None);
    }
    // While Hive still runs: another thread's turn ends (as the hub).
    let ended = end(&mut w, &other);
    for item in [&x, &y, &z] {
        assert!(!started_in(&ended.events, item));
    }
    // A worker files something of its own: that starts, Hive's do not.
    let (theirs, _) = w.file(World::agent(&other), held_for(&outcome, "W", &workhorse));
    assert!(claimer(&w, &theirs).is_some(), "W, not reserved, starts at once");
    // The tick's check-in backstop.
    w.pass(5 * MINUTE);
    let ticked = w.tick();
    for item in [&x, &y, &z] {
        assert!(!started_in(&ticked, item));
        assert_eq!(claimer(&w, item), None);
    }
    // Hive starts its own.
    let made_x = started_on(&mut w, &hive, &project, &workhorse, &x, "X");
    assert_eq!(claimer(&w, &x), Some(made_thread(&made_x)));
    assert_eq!(placing(&w, &x), None, "a claim clears the reservation");
    let made_y = started_on(&mut w, &hive, &project, &reviewer, &y, "Y");
    assert_eq!(claimer(&w, &y), Some(made_thread(&made_y)));
    // What it left starts as its turn ends.
    let ended = end(&mut w, &hive);
    dispatched_in(&ended, &z);
    assert_eq!(placing(&w, &z), None);
}

/// A reservation ends with the Hive thread's turn: an item it left that the
/// hub then held back (overlapping claimed work) starts once that work ends,
/// even while the same Hive thread runs a later turn.
#[test]
fn a_reservation_ends_with_hives_turn_and_never_blocks_its_next() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let mut blocker = held_for(&outcome, "Rework the gateway", &workhorse);
    blocker.paths = vec!["/srv/repo/crates/hub".into()];
    let (blocker, _) = member_files(&mut w, blocker);
    let worker = claimer(&w, &blocker).unwrap();
    let hive = hive_turn(&mut w, &project);
    let mut left = held_for(&outcome, "Review the gateway", &reviewer);
    left.paths = vec!["/srv/repo/crates/hub/src/gateway.rs".into()];
    let (left, _) = w.file(World::agent(&hive), left);
    assert_eq!(placing(&w, &left), Some(hive.clone()));
    let ended = end(&mut w, &hive);
    assert!(!started_in(&ended.events, &left), "held back beside the claimed gateway work");
    assert_eq!(placing(&w, &left), None, "its turn's end ends the reservation");
    // Hive's next turn runs; the gateway work closes: it starts.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Anything else?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &hive);
    let closed = worker_closes(&mut w, &worker, &blocker, "Reworked.");
    dispatched_in(&closed, &left);
}

/// An item a Hive thread's own act wakes mid-turn (an event it reports) is
/// its to place: neither started nor told as woken; what it leaves starts
/// as its turn ends.
#[test]
fn an_item_hive_wakes_mid_turn_is_its_to_place() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut later = held_for(&outcome, "After the deploy", &workhorse);
    later.waits_on = vec![NewWait { on: WaitOn::Event { pattern: "deploy.done".into() }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (later, _) = member_files(&mut w, later);
    let hive = hive_turn(&mut w, &project);
    let thing: ThingId = made(&w.ok(
        World::agent(&hive),
        Command::ThingUpsert(ThingUpsert { id: None, key: "deploys.example/launch".into(), kind: "deploy".into(), source: "ci".into(), title: None, url: None, state: None, version: None, project: None }),
    ));
    let reported = w.ok(World::agent(&hive), Command::ThingReport(ThingReport { thing, state: None, version: None, event: Some("deploy.done".into()), check: None }));
    assert!(w.item(&later).open_waits().next().is_none(), "the deploy readied it");
    assert!(!started_in(&reported.events, &later));
    assert!(!told_hive(&reported, "Woken"));
    assert_eq!(placing(&w, &later), Some(hive.clone()));
    let ended = end(&mut w, &hive);
    dispatched_in(&ended, &later);
}

fn dispatch_from(w: &mut World, by: &ThreadId, project: &ProjectId, item: &ItemId, role: &RoleId) -> BatchResult {
    let applied = w.ok(
        World::agent(by),
        Command::ItemBatch(ItemBatch {
            retention_sources: Default::default(),
            project: Some(project.clone()),
            action: BatchAction::Dispatch,
            items: vec![item.clone()],
            role: Some(role.clone()),
            lease_ms: None,
            reason: None,
            recheck_condition: None,
            auto_dispatch: None,
            note: None,
            prompt: None,
            target: None,
        }),
    );
    match applied.output {
        Output::Batched { mut results, .. } => results.remove(0),
        other => panic!("a batch gave {other:?}"),
    }
}

/// The check-in a ready item was handed to, as `HiveTold` named it.
fn told_check_in(applied: &Applied, item: &ItemId) -> Option<ThreadId> {
    events_of(&applied.events, EventKind::HiveTold)
        .into_iter()
        .find(|e| e.row.id == item.as_str() && e.detail["check_in"] == true)
        .and_then(|e| e.detail["thread"].as_str().map(|t| t.parse().unwrap()))
}

/// An item another Hive thread readies mid-turn (a merge train closing what
/// it waited on) that the hub may not start itself is placed in a check-in
/// opened for it: the reservation is that check-in's, never the closer's,
/// so the check-in's own dispatch is not refused as `placing`.
#[test]
fn an_item_hive_readies_mid_turn_for_a_check_in_is_reserved_for_that_check_in() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut first = held_for(&outcome, "Merge the wave", &workhorse);
    first.auto_dispatch = Some(false);
    let (first, _) = member_files(&mut w, first);
    let mut next = held_for(&outcome, "After the merge", &workhorse);
    next.auto_dispatch = Some(false);
    next.waits_on = vec![waits_on_item(&first)];
    let (next, _) = member_files(&mut w, next);
    assert_eq!(placing(&w, &next), None, "the premise: nobody placing it yet");
    w.pass(10 * MINUTE);
    // The merge train: a Hive thread with a turn of its own, closing the
    // item the next one waits on.
    let train = hive_turn(&mut w, &project);
    let closed = worker_closes(&mut w, &train, &first, "Merged.");
    assert!(w.item(&next).open_waits().next().is_none(), "the close readied it");
    assert!(!started_in(&closed.events, &next), "opted out: the hub never starts it");
    let check_in = told_check_in(&closed, &next).expect("a check-in told to place it");
    assert_ne!(check_in, train);
    assert!(thread_row(&w, &check_in).origin.is_hidden_hub());
    assert_eq!(placing(&w, &next), Some(check_in.clone()), "reserved for the check-in woken to place it, not the closer");
    // The check-in runs while the merge train still does, and places it.
    run(&mut w, &check_in);
    assert_eq!(thread_row(&w, &train).state, ThreadState::Running, "the premise: the closer still runs");
    // The closer is the one refused now: the hub gave it to the check-in.
    let refused = dispatch_from(&mut w, &train, &project, &next, &workhorse);
    assert!(!refused.ok, "{refused:?}");
    assert_eq!(refused.code.as_deref(), Some("placing"), "{refused:?}");
    assert_eq!(claimer(&w, &next), None);
    let result = dispatch_from(&mut w, &check_in, &project, &next, &workhorse);
    assert!(result.ok, "{result:?}");
    assert_eq!(claimer(&w, &next), result.thread);
    assert_eq!(placing(&w, &next), None, "a claim clears the reservation");
}

/// The project's live check-in (not an item's or an outcome's worker).
fn project_check_in(w: &World, project: &ProjectId) -> Option<ThreadId> {
    hive_workers(w, project).into_iter().find(|t| matches!(t.origin.hub_scope(), Some(ReactionScope::Project { .. }))).map(|t| t.id)
}

/// An item another Hive thread readies mid-turn that the hub may not start
/// itself, when no check-in can be told of it now (the Hive's room for
/// side-by-side workers full, the project's check-in running): reserved for
/// no one, never left on the closer, so the check-in that follows is shown
/// it while the closer still runs.
#[test]
fn an_item_hive_readies_mid_turn_with_no_check_in_told_is_reserved_for_no_one() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let opted_out = |title: &str| {
        let mut file = held_for(&outcome, title, &workhorse);
        file.auto_dispatch = Some(false);
        file
    };
    let (first, _) = member_files(&mut w, opted_out("Merge the wave"));
    let mut next = opted_out("After the merge");
    next.waits_on = vec![waits_on_item(&first)];
    let (next, _) = member_files(&mut w, next);
    // Each opted-out filing opens its own item's worker: the Hive's room
    // for them fills.
    for n in 1..8 {
        member_files(&mut w, opted_out(&format!("Filler {n}")));
    }
    let scoped = hive_workers(&w, &project).into_iter().filter(|t| matches!(t.origin.hub_scope(), Some(ReactionScope::Item { .. }))).count();
    assert_eq!(scoped, 8, "the premise: the room for item workers is full");
    // The project's check-in runs.
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_check_in(&w, &project).expect("the project's check-in opened");
    run(&mut w, &check_in);
    // The merge train closes what the next one waits on.
    let train = hive_turn(&mut w, &project);
    let closed = worker_closes(&mut w, &train, &first, "Merged.");
    assert!(w.item(&next).open_waits().next().is_none(), "the close readied it");
    assert!(!started_in(&closed.events, &next), "opted out: the hub never starts it");
    assert_eq!(told_check_in(&closed, &next), None, "the premise: no check-in could be told of it now");
    assert_eq!(placing(&w, &next), None, "reserved for no one, never left on the closer");
    assert!(w.store.find::<Project>(project.as_str()).unwrap().unwrap().dispatch_pending, "a check-in is to follow");
    // The project's check-in ends; past the cooldown, long before the
    // schedule's next, the one that follows for what came meanwhile is
    // shown it, while the merge train still runs.
    end(&mut w, &check_in);
    w.pass(pill_record::EVENT_COALESCE_MS);
    w.tick();
    assert_eq!(thread_row(&w, &train).state, ThreadState::Running, "the premise: the closer still runs");
    let follows = hive_workers(&w, &project)
        .into_iter()
        .find(|t| t.id != check_in && matches!(t.origin.hub_scope(), Some(ReactionScope::Project { .. })));
    let follows = follows.expect("a check-in follows");
    assert!(follows.queued.iter().any(|m| m.text.contains(PENDING)), "for what came, not the schedule's: {:?}", follows.queued);
    let shown = w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_shown;
    assert!(shown.contains(&next), "shown as ready: {shown:?}");
}

/// Several items one Hive close readies, none the hub's to start, wake one
/// check-in for them all: the worker of the outcome they share, else the
/// project's check-in. Every one of them is reserved for it, so it places
/// each while the closer still runs, and the closer's dispatch is refused.
#[test]
fn items_one_hive_close_readies_together_are_reserved_for_the_check_in_told_of_them_all() {
    for shared in [true, false] {
        let mut w = World::new();
        let (project, outcome, workhorse, _) = launch(&mut w);
        let other = if shared { outcome.clone() } else { w.outcome(&project, "The launch party") };
        let mut first = held_for(&outcome, "Merge the wave", &workhorse);
        first.auto_dispatch = Some(false);
        let (first, _) = member_files(&mut w, first);
        let next: Vec<ItemId> = [(&outcome, "After the merge"), (&other, "After it, too")]
            .into_iter()
            .map(|(under, title)| {
                let mut file = held_for(under, title, &workhorse);
                file.auto_dispatch = Some(false);
                file.waits_on = vec![waits_on_item(&first)];
                member_files(&mut w, file).0
            })
            .collect();
        w.pass(10 * MINUTE);
        let train = hive_turn(&mut w, &project);
        let closed = worker_closes(&mut w, &train, &first, "Merged.");
        let told: Vec<&Event> = events_of(&closed.events, EventKind::HiveTold)
            .into_iter()
            .filter(|e| e.detail["why"].as_str().is_some_and(|why| why.starts_with("Ready, and nobody has it")))
            .collect();
        assert_eq!(told.len(), 1, "shared {shared}: one wake for them all: {told:?}");
        let check_in: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
        assert_ne!(check_in, train);
        let scope = thread_row(&w, &check_in).origin.hub_scope().cloned();
        let expected = if shared { ReactionScope::Outcome { outcome: outcome.clone() } } else { ReactionScope::Project { project: project.clone() } };
        assert_eq!(scope, Some(expected), "shared {shared}");
        for item in &next {
            assert_eq!(placing(&w, item), Some(check_in.clone()), "shared {shared}: reserved for the check-in told of it, not the closer");
        }
        run(&mut w, &check_in);
        assert_eq!(thread_row(&w, &train).state, ThreadState::Running, "the premise: the closer still runs");
        for item in &next {
            let refused = dispatch_from(&mut w, &train, &project, item, &workhorse);
            assert_eq!((refused.ok, refused.code.as_deref()), (false, Some("placing")), "shared {shared}: {refused:?}");
            let result = dispatch_from(&mut w, &check_in, &project, item, &workhorse);
            assert!(result.ok, "shared {shared}: {result:?}");
            assert_eq!(claimer(&w, item), result.thread);
        }
    }
}

/// A project check-in a Hive thread's close opens is shown what the close
/// readied, as one a member's close opens is: what it leaves on purpose is
/// no news when an unrelated worker's turn ends, though the closer still
/// runs.
#[test]
fn a_check_in_a_hive_close_opens_is_shown_what_it_readied() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let other = w.outcome(&project, "The launch party");
    let worker = w.thread(Some(&project), "Something else");
    let mut first = held_for(&outcome, "Merge the wave", &workhorse);
    first.auto_dispatch = Some(false);
    let (first, _) = member_files(&mut w, first);
    let next: Vec<ItemId> = [&outcome, &other]
        .into_iter()
        .map(|under| {
            let mut file = held_for(under, "After the merge", &workhorse);
            file.auto_dispatch = Some(false);
            file.waits_on = vec![waits_on_item(&first)];
            member_files(&mut w, file).0
        })
        .collect();
    w.pass(10 * MINUTE);
    let train = hive_turn(&mut w, &project);
    worker_closes(&mut w, &train, &first, "Merged.");
    let check_in = project_check_in(&w, &project).expect("the project's check-in opened");
    let shown = |w: &World| w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_shown;
    for item in &next {
        assert_eq!(placing(&w, item), Some(check_in.clone()), "reserved for it");
        assert!(shown(&w).contains(item), "and shown to it: {:?}", shown(&w));
    }
    // It leaves them both, and ends its turn.
    run(&mut w, &check_in);
    end(&mut w, &check_in);
    for item in &next {
        assert_eq!((claimer(&w, item), placing(&w, item)), (None, None), "the premise: left, nobody's");
    }
    // Past the cooldown, a slot freed by an unrelated worker wakes nobody.
    w.pass(MINUTE);
    run(&mut w, &worker);
    let ended = end(&mut w, &worker);
    assert_eq!(thread_row(&w, &train).state, ThreadState::Running, "the premise: the closer still runs");
    no_hive_turn(&ended);
}

// ------------------------------------------------------------ Round 2: minors

/// A worker's `auto_dispatch: true` on an item it hands on is ignored, not
/// refused (Hill-Climb 5B): the item stays as it was (on, here, so the next
/// role is started as if it had been left out), and its count of starts is
/// never reset.
#[test]
fn a_workers_auto_dispatch_is_ignored_as_it_hands_an_item_on() {
    let hands_on = |auto_dispatch: Option<bool>| {
        let mut w = World::new();
        let (_, outcome, workhorse, reviewer) = launch(&mut w);
        let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
        let worker = claimer(&w, &item).unwrap();
        let before = w.item(&item).auto_dispatches;
        assert_eq!(before, 1, "the hub started the worker");
        let hold = Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder: Holder::Agent { role: Some(reviewer.clone()) }, note: None, epoch: None, auto_dispatch, handoff: None, handoff_post: None });
        let held = w.ok(World::agent(&worker), hold);
        let row = w.item(&item);
        assert!(row.auto_dispatches >= before, "never reset");
        (row.auto_dispatch, row.auto_dispatches, started_in(&held.events, &item), events_of(&held.events, EventKind::ItemHeld)[0].detail.get("auto_dispatch_ignored").is_some())
    };
    let (on, count, started, said) = hands_on(Some(true));
    assert!(on && said);
    assert_eq!((on, count, started, false), hands_on(None), "as if left out");
}

/// Turning an item back on is Hive's or the member's alone (a worker's is
/// ignored); turned off by hand, it says so.
#[test]
fn only_hive_or_the_member_turns_an_item_back_on_and_off_says_so() {
    let mut w = World::new();
    let (project, outcome, workhorse, reviewer) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Draft", &workhorse));
    let worker = claimer(&w, &item).unwrap();
    let toggle = |on: bool| Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder: Holder::Agent { role: Some(reviewer.clone()) }, note: None, epoch: None, auto_dispatch: Some(on), handoff: None, handoff_post: None });
    let off = w.ok(World::agent(&worker), toggle(false));
    assert_eq!(events_of(&off.events, EventKind::ItemAutoDispatchOff).len(), 1, "turned off by hand, said so");
    // A worker's `true` hands it on as if left out: still off, and said so
    // (the hold says `auto_dispatch` as it stands, never what was asked).
    let ignored = w.ok(World::agent(&worker), toggle(true));
    assert!(!w.item(&item).auto_dispatch, "a worker never turns it on");
    let held = events_of(&ignored.events, EventKind::ItemHeld)[0].detail.clone();
    assert_eq!((held["auto_dispatch_ignored"].clone(), held["auto_dispatch"].clone()), (serde_json::json!(true), serde_json::json!(false)));
    let hive = w.hive(&project);
    let on = w.ok(World::agent(&hive), toggle(true));
    assert!(events_of(&on.events, EventKind::ItemHeld)[0].detail.get("auto_dispatch_ignored").is_none(), "Hive's is heard");
    assert!(w.item(&item).auto_dispatch, "Hive turns it back on");
    let _ = on;
}

/// A role turned back on starts what is ready for it at once.
#[test]
fn a_role_turned_back_on_starts_its_ready_items() {
    let mut w = World::new();
    let (project, outcome, _, reviewer) = launch(&mut w);
    let update = |on: bool| RoleUpdate {
        stuck_if_silent: None,
        role: reviewer.clone(),
        name: None,
        model: None,
        harness: None,
        effort: None,
        fallbacks: None,
        picks_up: None,
        may_decide: None,
        may_use: None,
        drafts_outward: None,
        auto_dispatch: Some(on),
        reads_only: None,
        asks_first: None,
        at_once: None,
        compact: None,
        text: None,
        clear: Vec::new(),
        target: None,
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    };
    w.ok(w.member(), Command::RoleUpdate(update(false)));
    let (item, _) = member_files(&mut w, held_for(&outcome, "Review it", &reviewer));
    assert_eq!(claimer(&w, &item), None);
    let on = w.ok(w.member(), Command::RoleUpdate(update(true)));
    dispatched_in(&on, &item);
    let _ = project;
}

/// The hand-off names a board thread by its root and, when newer, the
/// latest post labelled with the item.
#[test]
fn the_handoff_names_the_latest_labelled_post_of_a_board_thread() {
    let mut w = World::new();
    let (_, outcome, workhorse, reviewer) = launch(&mut w);
    let (item, _) = member_files(&mut w, held_for(&outcome, "Build the login", &workhorse));
    let builder = claimer(&w, &item).unwrap();
    let root: Command = serde_json::from_value(serde_json::json!({ "name": "board.post", "args": { "channel": "waves/active", "body": "Wave root." } })).unwrap();
    let root = w.ok(World::agent(&builder), root);
    let seq = match &root.output {
        Output::Board { board } => board.seq.expect("a seq"),
        other => panic!("{other:?}"),
    };
    let reply: Command = serde_json::from_value(serde_json::json!({
        "name": "board.post",
        "args": { "thread": seq, "body": "Step 1 handoff.", "labels": { "item": item.to_string() } }
    }))
    .unwrap();
    w.ok(World::agent(&builder), reply);
    let held = hold(&mut w, &builder, &item, &reviewer, "Review it");
    let checker = dispatched_in(&held, &item);
    let told = handoff(&w, &checker).text;
    assert!(told.contains(&format!("#{seq} in waves/active (latest #")), "{told}");
}

// ------------------------------------------------------------ HM-3 polish (#5081 n1–n3)

/// n1: a Hive thread's turn ending while its project is paused still ends
/// its reservations at once, not at a later turn end in the project once
/// it is active again; resumed, the project starts what it left.
#[test]
fn a_hive_turn_ending_in_a_paused_project_ends_its_reservations() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let hive = hive_turn(&mut w, &project);
    let (left, _) = w.file(World::agent(&hive), held_for(&outcome, "Left mid-turn", &workhorse));
    assert_eq!(placing(&w, &left), Some(hive.clone()));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let ended = end(&mut w, &hive);
    assert!(!started_in(&ended.events, &left), "a paused project starts nothing");
    assert_eq!(placing(&w, &left), None, "its turn's end ends the reservation, paused or not");
    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    dispatched_in(&resumed, &left);
}

/// n2: an outcome a Hive thread resumes mid-turn reserves for it what is
/// under its parts at any depth too, not only what is filed straight under
/// it: another thread's turn ending starts none of it; what Hive leaves
/// starts as its turn ends.
#[test]
fn an_outcome_hive_resumes_mid_turn_reserves_its_parts_too() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let part = w.part(&project, Some(&outcome), "The photos");
    let deeper = w.part(&project, Some(&part), "The cover shot");
    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: outcome.clone(), wake: None }));
    let (direct, _) = member_files(&mut w, held_for(&outcome, "Write the notes", &workhorse));
    let (nested, _) = member_files(&mut w, held_for(&part, "Pick the photos", &workhorse));
    let (deepest, _) = member_files(&mut w, held_for(&deeper, "Frame the cover", &workhorse));
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    let hive = hive_turn(&mut w, &project);
    let resumed = w.ok(World::agent(&hive), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    for item in [&direct, &nested, &deepest] {
        assert!(!started_in(&resumed.events, item));
        assert_eq!(placing(&w, item), Some(hive.clone()), "reserved for Hive at any depth");
    }
    let ended = end(&mut w, &other);
    for item in [&direct, &nested, &deepest] {
        assert!(!started_in(&ended.events, item), "another thread's turn end sweeps none of it");
        assert_eq!(claimer(&w, item), None);
    }
    let ended = end(&mut w, &hive);
    for item in [&direct, &nested, &deepest] {
        dispatched_in(&ended, item);
    }
}

/// n2: an item a Hive thread moves mid-turn (out of a parked outcome into
/// an open one) is its to place: another thread's turn ending does not
/// start it; it starts as Hive's turn ends.
#[test]
fn an_item_hive_moves_mid_turn_is_its_to_place() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let parked = w.outcome(&project, "Later");
    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: parked.clone(), wake: None }));
    let (moved, _) = member_files(&mut w, held_for(&parked, "Draft the notes", &workhorse));
    assert_eq!(claimer(&w, &moved), None, "parked");
    let other = w.thread(Some(&project), "Something else");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Go".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &other);
    let hive = hive_turn(&mut w, &project);
    let applied = w.ok(World::agent(&hive), Command::ItemMove(ItemMove { item: moved.clone(), outcome: Some(outcome.clone()), project: None, rank: None }));
    assert!(!started_in(&applied.events, &moved));
    assert_eq!(placing(&w, &moved), Some(hive.clone()), "a move mid-turn reserves it");
    let ended = end(&mut w, &other);
    assert!(!started_in(&ended.events, &moved), "another thread's turn end leaves it to Hive");
    assert_eq!(claimer(&w, &moved), None);
    let ended = end(&mut w, &hive);
    dispatched_in(&ended, &moved);
}

/// An item moved out of the project its Hive thread reserved it in drops
/// that reservation: that thread's turn end never finds it there, and its
/// later turns never hold it back.
#[test]
fn an_item_moved_to_another_project_drops_its_reservation() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let hive = hive_turn(&mut w, &project);
    let (x, _) = w.file(World::agent(&hive), held_for(&outcome, "X", &workhorse));
    assert_eq!(placing(&w, &x), Some(hive.clone()));
    let elsewhere = w.project("Autumn launch");
    w.ok(w.member(), Command::ItemMove(ItemMove { item: x.clone(), outcome: None, project: Some(elsewhere), rank: None }));
    assert_eq!(placing(&w, &x), None);
}

/// n3: another worker's turn ending does not wake a check-in for an item
/// a Hive thread is placing mid-turn: it is no more Hive's news than one
/// the hub holds back.
#[test]
fn a_slot_freed_never_wakes_hive_for_what_it_is_placing() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Worker");
    let hive = hive_turn(&mut w, &project);
    let (x, _) = w.file(World::agent(&hive), held_for(&outcome, "X", &workhorse));
    assert_eq!(placing(&w, &x), Some(hive.clone()));
    run(&mut w, &worker);
    let ended = end(&mut w, &worker);
    assert!(!started_in(&ended.events, &x));
    assert!(!told_hive(&ended, "Room in"), "{:?}", events_of(&ended.events, EventKind::HiveTold));
    no_hive_turn(&ended);
    // Its turn ends: the hub starts it, still with no check-in.
    let ended = end(&mut w, &hive);
    dispatched_in(&ended, &x);
    no_hive_turn(&ended);
}

/// n3: more room in a role does not wake a check-in for an item held for
/// it that a Hive thread is placing mid-turn.
#[test]
fn more_room_never_wakes_hive_for_what_it_is_placing() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 1);
    let (first, _) = member_files(&mut w, held_for(&outcome, "First", &workhorse));
    assert!(claimer(&w, &first).is_some(), "the role's one slot");
    let hive = hive_turn(&mut w, &project);
    let (x, _) = w.file(World::agent(&hive), held_for(&outcome, "X", &workhorse));
    assert_eq!(placing(&w, &x), Some(hive.clone()));
    let raised = set_at_once(&mut w, &workhorse, 2);
    assert!(!started_in(&raised.events, &x));
    assert!(!told_hive(&raised, "More room"), "{:?}", events_of(&raised.events, EventKind::HiveTold));
    no_hive_turn(&raised);
}

/// HM-3 (Wave 4): an item the hub started a worker on is refused to any
/// other claimant as a claim conflict naming the worker as `auto`: idle
/// before its turn, `running` once it runs. The worker claiming it again
/// keeps it, its claim the same.
#[test]
fn claiming_a_dispatched_workers_item_says_it_was_started_by_the_hub() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, filed) = member_files(&mut w, held_for(&outcome, "Write the release text", &workhorse));
    let worker = dispatched_in(&filed, &item);
    let held = w.item(&item).claim.expect("the worker holds it");
    let other = w.thread(Some(&project), "Another writer");
    let claim = |w: &mut World, by: &ThreadId| w.send(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
    let state_of = |refused: &Rejected| match refused {
        Rejected::ClaimConflict { holder, holder_state, dispatched, lease_until, retry: false, .. } => {
            assert_eq!((holder, *dispatched, *lease_until), (&worker, ClaimDispatch::Auto, held.lease_until), "{refused:?}");
            holder_state.to_string()
        }
        other => panic!("not a claim conflict: {other:?}"),
    };
    assert_eq!(state_of(&claim(&mut w, &other).unwrap_err()), "idle");
    run(&mut w, &worker);
    assert_eq!(state_of(&claim(&mut w, &other).unwrap_err()), "running");
    // A Hive dispatching it again by `claim_item` is told the same.
    let mut again = new_thread(Some(&project), "Write it again");
    again.claim_item = Some(item.clone());
    let refused = w.send(w.member(), Command::ThreadCreate(again)).unwrap_err();
    assert_eq!(state_of(&refused), "running");
    // The worker itself claiming again: done, the same claim.
    claim(&mut w, &worker).unwrap();
    let now = w.item(&item).claim.expect("still the worker's");
    assert_eq!((now.thread, now.epoch), (worker, held.epoch));
}

/// HM-3 (Wave 4, M2): a worker the hub started for one item that claims
/// another by hand holds that other item `manual`: `auto` is only for the
/// item the hub started it on.
#[test]
fn a_dispatched_worker_holds_an_item_it_claimed_by_hand_as_manual() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (first, filed) = member_files(&mut w, held_for(&outcome, "Write the release text", &workhorse));
    let worker = dispatched_in(&filed, &first);
    let mut second = held_for(&outcome, "Write the launch post", &workhorse);
    second.auto_dispatch = Some(false);
    let (second, _) = member_files(&mut w, second);
    assert!(w.item(&second).claim.is_none(), "left for a claim by hand");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: second.clone(), thread: None, lease: HOUR }));
    let other = w.thread(Some(&project), "Another writer");
    let dispatched_of = |w: &mut World, item: &ItemId| {
        match w.send(World::agent(&other), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR })).unwrap_err() {
            Rejected::ClaimConflict { holder, dispatched, .. } => {
                assert_eq!(holder, worker);
                dispatched
            }
            refused => panic!("not a claim conflict: {refused:?}"),
        }
    };
    assert_eq!(dispatched_of(&mut w, &first), ClaimDispatch::Auto, "the item the hub started it on");
    assert_eq!(dispatched_of(&mut w, &second), ClaimDispatch::Manual, "an item it claimed by hand");
}
