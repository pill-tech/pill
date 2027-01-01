//! A thread's blind retry of `item.file` is the item it filed, not a second
//! one.
//!
//! A thread whose `item.file` timed out while the record kept the item, and
//! that files the very same item again within two minutes, gets that item
//! back: no second item, no second `ItemFiled` or `OutcomePlanChanged`,
//! nothing told, woken or started again. So too once the hub has started a
//! worker on it or could not, once Hive has started one on it with
//! `item.batch`, once one filed for nobody is claimed, and when it was filed
//! claimed in a lane its own claim fills. Anything else is a new item:
//! anything about it different, another thread's, the member's or a
//! routine's, one naming things, a retry after the window, or one after the
//! first was closed, dropped, handed on or let go of. An id a caller chose is
//! taken or refused as ever, and a playbook's steps are never taken for each
//! other.
//!
//! Which index each read goes through is checked beside the reads
//! (`reduce::item`'s own tests).
//!
//! Run with `cargo test -p pill-record --test items item_file_retry_dedup::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

const WINDOW: Millis = 120_000;

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn filed(applied: &Applied) -> ItemId {
    match &applied.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    }
}

fn items(w: &World) -> usize {
    w.store.all::<Item>().unwrap().len()
}

fn threads(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A filing the record takes as a retry: the item filed first, as a new
/// filing says it, and not one row or event more.
fn same_again(w: &mut World, by: &ThreadId, file: ItemFile, first: &ItemId) {
    let before = (items(w), threads(w), w.store.all::<Wake>().unwrap().len(), w.item(first));
    let again = w.ok(World::agent(by), Command::ItemFile(file));
    assert_eq!(again.output, Output::Filed { item: first.clone(), how: FiledAs::New, existing: None, undecided: Vec::new() });
    assert!(again.events.is_empty(), "nothing filed, told, woken or started again: {:?}", again.events);
    assert_eq!((items(w), threads(w), w.store.all::<Wake>().unwrap().len(), w.item(first)), before, "nothing written");
}

/// A filing that makes an item of its own.
fn anew(w: &mut World, by: Actor, file: ItemFile, first: &ItemId) -> ItemId {
    let before = items(w);
    let applied = w.ok(by, Command::ItemFile(file));
    let item = filed(&applied);
    assert_ne!(&item, first, "a new item");
    assert_eq!(events_of(&applied.events, EventKind::ItemFiled).len(), 1, "{:?}", applied.events);
    assert_eq!(items(w), before + 1);
    item
}

struct Desk {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    kit: ThreadId,
}

/// A project with an outcome and a worker, which files.
fn desk() -> Desk {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let kit = w.thread(Some(&project), "Write the kit");
    Desk { w, project, outcome, workhorse, kit }
}

/// The hub holds nothing of it: filed for no one, it starts no worker.
fn quotes(d: &Desk) -> ItemFile {
    ItemFile { body: "Every quote in the kit.".into(), ..item_under(&d.outcome, "Check the quotes") }
}

/// Case 1: The same thread's exact retry within the window, up to its very
/// edge, is the item it filed; naming itself as its source is the same.
#[test]
fn a_threads_exact_retry_within_the_window_is_the_item_it_filed() {
    let mut d = desk();
    let file = quotes(&d);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    same_again(&mut d.w, &d.kit, file.clone(), &first);
    d.w.pass(35_000);
    same_again(&mut d.w, &d.kit, file.clone(), &first);
    let named = ItemFile { source: Some(SourceOf::Thread { thread: d.kit.clone() }), project: Some(d.project.clone()), ..file.clone() };
    same_again(&mut d.w, &d.kit, named, &first);
    d.w.pass(WINDOW - 35_000);
    same_again(&mut d.w, &d.kit, file, &first);
}

/// Case 2: Past the window, or with the clock gone back, it is a new item.
#[test]
fn a_retry_past_the_window_or_before_the_first_is_new() {
    for by in [WINDOW + 1, -1] {
        let mut d = desk();
        let file = quotes(&d);
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        d.w.pass(by);
        anew(&mut d.w, World::agent(&d.kit), file, &first);
    }
}

/// Case 3: Another thread's same filing is its own; so are the member's and
/// a routine's, even said to come from the thread. Nor is one a thread
/// passes on from elsewhere ever a retry.
#[test]
fn another_callers_same_filing_is_its_own() {
    let mut d = desk();
    let file = quotes(&d);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    let captions = d.w.thread(Some(&d.project), "Write the captions");
    let theirs = anew(&mut d.w, World::agent(&captions), file.clone(), &first);
    same_again(&mut d.w, &captions, file.clone(), &theirs);

    let from_kit = ItemFile { source: Some(SourceOf::Thread { thread: d.kit.clone() }), ..file.clone() };
    let create = command("routine.create", json!({ "scope": { "kind": "project", "project": d.project }, "name": "Proofs", "when": { "kind": "manual" }, "does": { "kind": "check", "name": "proofs" } }));
    let routine: RoutineId = made(&d.w.ok(d.w.member(), create));
    d.w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    for by in [d.w.member(), Actor::Routine { routine }] {
        let one = anew(&mut d.w, by.clone(), from_kit.clone(), &first);
        anew(&mut d.w, by, from_kit.clone(), &one);
    }

    let passed_on = ItemFile { source: Some(SourceOf::Item { item: first.clone() }), ..file };
    let one = anew(&mut d.w, World::agent(&d.kit), passed_on.clone(), &first);
    anew(&mut d.w, World::agent(&d.kit), passed_on, &one);
}

/// Case 4: An id chosen is taken or refused as before: a thread chooses
/// none, retry or not, and the member's is refused once it is there.
#[test]
fn a_chosen_id_is_never_a_retry() {
    let mut d = desk();
    let file = quotes(&d);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    let chosen = ItemFile { id: Some(first.clone()), ..file.clone() };
    let refused = d.w.refused(World::agent(&d.kit), Command::ItemFile(chosen.clone()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let member = d.w.member();
    let refused = d.w.refused(member.clone(), Command::ItemFile(chosen));
    assert!(matches!(refused, Rejected::Exists { .. }), "{refused:?}");
    let own: ItemId = "itm_01JD0000000000000000000001".parse().unwrap();
    let given = ItemFile { id: Some(own.clone()), ..file };
    assert_eq!(filed(&d.w.ok(member.clone(), Command::ItemFile(given.clone()))), own);
    assert!(matches!(d.w.refused(member, Command::ItemFile(given)), Rejected::Exists { .. }));
}

/// Case 5: A filing that names things is weighed against the open work on
/// them, as before, retry or not; and one naming none never repeats one
/// that did.
#[test]
fn a_filing_naming_things_is_never_a_retry() {
    let mut d = desk();
    let plain = quotes(&d);
    let named = ItemFile { things: vec![about("press-kit")], ..plain };
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(named.clone())));
    // The same ask about the same thing joins it, and says so.
    let joined = d.w.ok(World::agent(&d.kit), Command::ItemFile(named));
    assert!(matches!(&joined.output, Output::Filed { item, how: FiledAs::Merged, .. } if *item == first), "{:?}", joined.output);
    assert_eq!(events_of(&joined.events, EventKind::ItemJoined).len(), 1);

    // Only the thing tells the two apart, whichever is filed first.
    let mut d = desk();
    let plain = quotes(&d);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(ItemFile { things: vec![about("press-kit")], ..plain.clone() })));
    assert_eq!(d.w.item(&first).sources.len(), 1);
    anew(&mut d.w, World::agent(&d.kit), plain, &first);

    let mut d = desk();
    let plain = quotes(&d);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(plain.clone())));
    anew(&mut d.w, World::agent(&d.kit), ItemFile { things: vec![about("press-kit")], ..plain }, &first);
}

/// Case 6: Anything about it different is a new item.
#[test]
fn a_filing_different_in_anything_is_new() {
    type Change = Box<dyn Fn(&mut Desk, &mut ItemFile)>;
    let changes: Vec<(&str, Change)> = vec![
        ("title", Box::new(|_, f| f.title = "Check the photos".into())),
        ("body", Box::new(|_, f| f.body = "Every quote but the CEO's.".into())),
        ("outcome", Box::new(|d, f| f.outcome = Some(d.w.outcome(&d.project, "The launch night")))),
        ("no outcome", Box::new(|d, f| (f.outcome, f.project) = (None, Some(d.project.clone())))),
        ("holder", Box::new(|d, f| f.holder = Some(Holder::Member { member: d.w.owner.clone() }))),
        ("auto_dispatch", Box::new(|_, f| f.auto_dispatch = Some(false))),
        ("lanes", Box::new(|_, f| f.lanes = vec!["hot".into()])),
        ("touches", Box::new(|_, f| f.touches = vec!["kit/quotes.md".into()])),
        ("waits_on", Box::new(|d, f| f.waits_on = vec![NewWait { on: WaitOn::Time { at: d.w.now + DAY }, stuck_after: None, when: None, on_skip: Default::default() }])),
        ("closes_on", Box::new(|_, f| f.closes_on = ClosesOn::Check { name: "proofs".into(), version: None })),
        ("gate", Box::new(|_, f| f.gate = vec![default_gates()[0].name.clone()])),
        ("max_runs", Box::new(|_, f| f.max_runs = Some(3))),
        ("place", Box::new(|d, f| f.place = Some(d.w.place("The studio machine", 2)))),
        ("paths", Box::new(|_, f| f.paths = vec!["/srv/press-kit".into()])),
        ("target", Box::new(|d, f| {
            let member = d.w.member();
            d.w.ok(member, Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
            f.target = Some(ExecTarget::SandboxAuto);
        })),
        ("repo", Box::new(|d, f| {
            let member = d.w.member();
            let forge = command("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo-team", "sign_in": { "kind": "app", "secret_ref": "git:octo-team@github.com" } }));
            let account: GitAccountId = made(&d.w.ok(member.clone(), forge));
            d.w.ok(member, command("project.set_repos", json!({ "project": d.project, "repos": [{ "repo": "acme/press-kit", "git_account": account }] })));
            f.repo = Some("acme/press-kit".into());
        })),
        ("rank", Box::new(|_, f| f.rank = Some(Rank::after(&Rank::after(&Rank::after(&Rank::first())))))),
        ("retention_sources", Box::new(|_, f| f.retention_sources = vec![RetentionSource { integration_id: "gmail".into(), profile_id: None, at: START }])),
        ("claim", Box::new(|_, f| f.claim = Some(NewClaim { thread: None, lease: HOUR }))),
    ];
    for (what, change) in changes {
        let mut d = desk();
        let file = quotes(&d);
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        let mut other = file.clone();
        change(&mut d, &mut other);
        assert_ne!(other, file, "the premise: another {what}");
        let second = anew(&mut d.w, World::agent(&d.kit), other.clone(), &first);
        // Each one's own retry is that one; but a filing that gives no rank
        // says nothing of it, so it is the newest alike in all else.
        same_again(&mut d.w, &d.kit, other, &second);
        same_again(&mut d.w, &d.kit, file, if what == "rank" { &second } else { &first });
    }
}

/// Case 6, its waits: as many of them, told apart by each thing one says:
/// what it is on, what its close must carry, what a skip of it does, and
/// when it is stuck. Taken for a retry, a task would be lost.
#[test]
fn a_filing_whose_waits_differ_in_anything_is_new() {
    type Change = fn(&mut NewWait, &ItemId);
    let changes: [(&str, Change); 4] = [
        ("on", |wait, other| wait.on = WaitOn::Item { item: other.clone() }),
        ("when", |wait, _| wait.when = Some(WaitCondition { result_in: vec!["approve".into()], ..Default::default() })),
        ("on_skip", |wait, _| wait.on_skip = OnSkip::CascadeSkip),
        ("stuck_after", |wait, _| wait.stuck_after = Some(START + 3 * DAY)),
    ];
    for (what, change) in changes {
        let mut d = desk();
        let [shoot, edit, print] = ["Shoot the cover", "Edit the cover", "Print the cover"].map(|title| {
            let file = item_under(&d.outcome, title);
            filed(&d.w.ok(d.w.member(), Command::ItemFile(file)))
        });
        let on = |item: &ItemId| NewWait { on: WaitOn::Item { item: item.clone() }, stuck_after: Some(START + 2 * DAY), when: None, on_skip: OnSkip::Satisfy };
        let file = ItemFile { waits_on: vec![on(&shoot), on(&edit)], ..quotes(&d) };
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        // The first wait alike, the second not.
        let mut other = file.clone();
        change(&mut other.waits_on[1], &print);
        assert_ne!(other, file, "the premise: another {what}");
        let second = anew(&mut d.w, World::agent(&d.kit), other.clone(), &first);
        assert_eq!(d.w.item(&second).waits_on.len(), d.w.item(&first).waits_on.len(), "{what}");
        same_again(&mut d.w, &d.kit, other, &second);
        same_again(&mut d.w, &d.kit, file, &first);
    }
}

fn routine(d: &mut Desk) -> RoutineId {
    let create = command("routine.create", json!({ "scope": { "kind": "project", "project": d.project }, "name": "Morning post", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Post the summary." } }));
    made(&d.w.ok(d.w.member(), create))
}

/// Puts the thread on a turn of a routine's run.
fn routines_turn(d: &mut Desk, thread: &ThreadId) -> RoutineId {
    let post = routine(d);
    d.w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), "Post the summary.".into(), Actor::Routine { routine: post.clone() }, Vec::new(), None))).unwrap();
    d.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    // Taken by that turn: left queued, it would head the next one too.
    for message in thread_row(&d.w, thread).queued {
        d.w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    assert_eq!(thread_row(&d.w, thread).turn_routine, Some(post.clone()), "the premise: the run's turn");
    post
}

/// Case 6, its routine: the same filing on a routine's run's turn is that
/// run's, never a retry of the one made on a clean turn.
#[test]
fn a_filing_on_a_routines_turn_is_new() {
    let mut d = desk();
    let file = quotes(&d);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    let kit = d.kit.clone();
    let post = routines_turn(&mut d, &kit);
    let runs = anew(&mut d.w, World::agent(&d.kit), file.clone(), &first);
    assert_eq!((d.w.item(&first).from_routine, d.w.item(&runs).from_routine), (None, Some(post)));
    same_again(&mut d.w, &d.kit, file, &runs);
}

/// Case 7: The hub started a worker on it between the two: the retry is
/// that item, and starts no second worker.
#[test]
fn a_retry_after_the_hub_started_a_worker_starts_no_second() {
    let mut d = desk();
    let file = ItemFile { holder: Some(Holder::Agent { role: Some(d.workhorse.clone()) }), ..quotes(&d) };
    let applied = d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone()));
    let first = filed(&applied);
    assert_eq!(events_of(&applied.events, EventKind::ItemDispatched).len(), 1, "the premise: the hub starts it: {:?}", applied.events);
    let worker = d.w.item(&first).claim.expect("the premise: its worker holds it").thread;
    assert_ne!(worker, d.kit);
    d.w.pass(35_000);
    same_again(&mut d.w, &d.kit, file, &first);
}

/// Case 7, its start refused: the hub could not start a worker on it, so
/// turned `auto_dispatch` off as it was filed. The retry, which still asks
/// for a start, is that item; one filed never to be started is another.
#[test]
fn a_retry_after_the_hub_could_not_start_it_is_the_same_item() {
    let mut d = desk();
    let scope = Scope::Project { project: d.project.clone() };
    let picky = d.w.role("Checker", |r| {
        r.scope = scope;
        r.picks_up = PicksUp { outcomes: Vec::new(), closes_on: vec![ClosesOnKind::Check] };
    });
    let file = ItemFile { holder: Some(Holder::Agent { role: Some(picky) }), ..quotes(&d) };
    let applied = d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone()));
    let first = filed(&applied);
    assert_eq!(events_of(&applied.events, EventKind::ItemAutoDispatchOff).len(), 1, "the premise: refused as it was filed: {:?}", applied.events);
    assert!(!d.w.item(&first).auto_dispatch);
    d.w.pass(35_000);
    same_again(&mut d.w, &d.kit, file.clone(), &first);
    let said = ItemFile { auto_dispatch: Some(true), ..file.clone() };
    same_again(&mut d.w, &d.kit, said, &first);

    let never = ItemFile { auto_dispatch: Some(false), ..file.clone() };
    let second = anew(&mut d.w, World::agent(&d.kit), never.clone(), &first);
    assert!(!d.w.item(&second).auto_dispatch, "the rows say the same of both");
    same_again(&mut d.w, &d.kit, never, &second);
    same_again(&mut d.w, &d.kit, file, &first);
}

/// Case 7, filed for nobody: claimed since, by another thread or its own,
/// its row says it is held for agents. The retry is that item; the same
/// filed for agents is another.
#[test]
fn a_retry_after_an_item_for_nobody_was_claimed_is_the_same_item() {
    for own in [false, true] {
        let mut d = desk();
        let file = quotes(&d);
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        assert_eq!(d.w.item(&first).holder, Holder::None, "the premise");
        let by = if own { d.kit.clone() } else { d.w.thread(Some(&d.project), "Write the captions") };
        d.w.claim(&by, &first, HOUR).unwrap();
        assert_eq!(d.w.item(&first).holder, Holder::Agent { role: None }, "the premise: the claim makes it the agents'");
        d.w.pass(35_000);
        same_again(&mut d.w, &d.kit, file.clone(), &first);

        let agents = ItemFile { holder: Some(Holder::Agent { role: None }), auto_dispatch: Some(true), ..file.clone() };
        let second = anew(&mut d.w, World::agent(&d.kit), agents, &first);
        assert_eq!(d.w.item(&second).holder, d.w.item(&first).holder, "the rows say the same of both");
        same_again(&mut d.w, &d.kit, file, &first);
    }
}

fn batch(d: &Desk, action: BatchAction, item: &ItemId, role: &RoleId) -> Command {
    command("item.batch", json!({ "project": d.project, "action": action, "items": [item], "role": role }))
}

/// Starts a worker on the item in the role with `item.batch`, and gives back
/// what the start said.
fn batch_start(d: &mut Desk, by: Actor, item: &ItemId, role: &RoleId) -> Applied {
    let start = batch(d, BatchAction::Dispatch, item, role);
    let started = d.w.ok(by, start);
    assert!(matches!(&started.output, Output::Batched { succeeded: 1, .. }), "the premise: it starts: {:?}", started.output);
    assert!(d.w.item(item).claim.is_some(), "the premise: its worker holds it");
    started
}

/// Case 7, started by Hive with `item.batch`, filed for nobody or for any
/// agent: the start hands it to the role it starts, and the retry is still
/// that item, with no second worker. So too from a routine's turn, as a
/// check-in's is, which makes the item that run's. The same filed for that
/// role is another.
#[test]
fn a_retry_after_hive_batch_started_it_is_the_same_item() {
    for holder in [None, Some(Holder::Agent { role: None })] {
        for check_in in [false, true] {
            let mut d = desk();
            let hive = d.w.hive(&d.project);
            let file = ItemFile { holder: holder.clone(), ..quotes(&d) };
            let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
            assert!(d.w.item(&first).claim.is_none(), "the premise: not the hub's to start");
            let run = check_in.then(|| routines_turn(&mut d, &hive));
            let role = d.workhorse.clone();
            let started = batch_start(&mut d, World::agent(&hive), &first, &role);
            assert_eq!(events_of(&started.events, EventKind::ItemHeld).len(), 1, "the premise: handed to the role: {:?}", started.events);
            assert_eq!(d.w.item(&first).from_routine, run, "the premise: whoever started it");
            d.w.pass(35_000);
            same_again(&mut d.w, &d.kit, file.clone(), &first);

            let for_role = ItemFile { holder: Some(Holder::Agent { role: Some(role) }), ..file.clone() };
            anew(&mut d.w, World::agent(&d.kit), for_role, &first);
            same_again(&mut d.w, &d.kit, file, &first);
        }
    }
}

/// Case 7, filed for a role and started in it by a routine's turn: nothing
/// is handed on, but the item is that run's now. The retry is that item.
#[test]
fn a_retry_after_a_routines_turn_batch_started_it_in_its_role_is_the_same_item() {
    let mut d = desk();
    let hive = d.w.hive(&d.project);
    let file = ItemFile { holder: Some(Holder::Agent { role: Some(d.workhorse.clone()) }), auto_dispatch: Some(false), ..quotes(&d) };
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    let run = routines_turn(&mut d, &hive);
    let role = d.workhorse.clone();
    let started = batch_start(&mut d, World::agent(&hive), &first, &role);
    assert!(events_of(&started.events, EventKind::ItemHeld).is_empty(), "the premise: handed to no one: {:?}", started.events);
    assert_eq!(d.w.item(&first).from_routine, Some(run), "the premise: the run's now");
    d.w.pass(35_000);
    same_again(&mut d.w, &d.kit, file, &first);
}

/// Case 7, the other way: filed on a routine's turn and started by the
/// member, the item is no run's now. The same filed on that turn is still
/// it; filed on a clean one, it is another.
#[test]
fn a_runs_filing_the_member_started_is_still_that_runs() {
    let mut d = desk();
    let file = quotes(&d);
    let kit = d.kit.clone();
    let run = routines_turn(&mut d, &kit);
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    assert_eq!(d.w.item(&first).from_routine, Some(run), "the premise: the run's");
    let (member, role) = (d.w.member(), d.workhorse.clone());
    batch_start(&mut d, member, &first, &role);
    assert_eq!(d.w.item(&first).from_routine, None, "the premise: the member's now");
    same_again(&mut d.w, &d.kit, file.clone(), &first);

    // The thread keeps the run's mark until its next turn starts.
    d.w.hub(Command::HubTurnEnded(OnThread { thread: d.kit.clone() })).unwrap();
    d.w.ok(d.w.member(), command("thread.send", json!({ "thread": d.kit, "text": "Keep going" })));
    d.w.hub(Command::HubTurnWanted(TurnWanted { thread: d.kit.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(thread_row(&d.w, &d.kit).turn_routine, None, "the premise: the member's turn now");
    anew(&mut d.w, World::agent(&d.kit), file, &first);
}

/// Case 9, with `item.batch`: held for a role by it, started after such a
/// hold, or filed for one role and started in another, the item was handed
/// on. The same filing is a new one.
#[test]
fn a_filing_after_a_batch_handed_the_first_on_is_new() {
    for what in ["held", "held, then started", "started in another role"] {
        let mut d = desk();
        let scope = Scope::Project { project: d.project.clone() };
        let checker = d.w.role("Checker", |r| r.scope = scope);
        let (member, workhorse) = (d.w.member(), d.workhorse.clone());
        let holder = if what == "started in another role" { Holder::Agent { role: Some(workhorse.clone()) } } else { Holder::Agent { role: None } };
        let file = ItemFile { holder: Some(holder), auto_dispatch: Some(false), ..quotes(&d) };
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        if what != "started in another role" {
            let hold = batch(&d, BatchAction::Hold, &first, &workhorse);
            let held = d.w.ok(member.clone(), hold);
            assert!(matches!(&held.output, Output::Batched { succeeded: 1, .. }), "the premise: {what}: {:?}", held.output);
        }
        if what != "held" {
            batch_start(&mut d, member, &first, &checker);
        }
        anew(&mut d.w, World::agent(&d.kit), file, &first);
    }
}

/// Case 8: Filed claimed in a lane one claim fills: the retry is that item,
/// never held back by its own claim. Another item is, as before; and once
/// the claim is let go of, the same filing is a new one.
#[test]
fn a_filing_claimed_in_a_full_lane_is_not_held_back_by_itself() {
    let mut d = desk();
    let member = d.w.member();
    d.w.ok(member, command("project.set_check_in_policy", json!({ "project": d.project, "lane_limits": { "hot": 1 } })));
    let file = ItemFile { lanes: vec!["hot".into()], claim: Some(NewClaim { thread: None, lease: HOUR }), ..quotes(&d) };
    let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    assert_eq!(d.w.item(&first).claim.map(|c| c.thread), Some(d.kit.clone()));
    d.w.pass(35_000);
    same_again(&mut d.w, &d.kit, file.clone(), &first);
    // One that asks for another lease is that item too, its lease as it was.
    let longer = ItemFile { claim: Some(NewClaim { thread: None, lease: 2 * HOUR }), ..file.clone() };
    same_again(&mut d.w, &d.kit, longer, &first);
    let other = ItemFile { title: "Check the photos".into(), ..file.clone() };
    let refused = d.w.refused(World::agent(&d.kit), Command::ItemFile(other));
    assert!(matches!(&refused, Rejected::Conflict { .. }) && refused.to_string().contains("lane `hot` full 1/1"), "{refused}");

    d.w.ok(World::agent(&d.kit), Command::ItemRelease(ItemRelease { item: first.clone(), note: None }));
    anew(&mut d.w, World::agent(&d.kit), file, &first);
}

/// Case 8, the other way: filed claimed, it is never an item alike in all
/// else that the thread does not hold: one nobody has, or another's.
#[test]
fn a_filing_claimed_is_never_an_item_the_thread_does_not_hold() {
    for taken in [false, true] {
        let mut d = desk();
        let file = ItemFile { holder: Some(Holder::Agent { role: None }), ..quotes(&d) };
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        if taken {
            let captions = d.w.thread(Some(&d.project), "Write the captions");
            d.w.claim(&captions, &first, HOUR).unwrap();
        }
        let claimed = ItemFile { claim: Some(NewClaim { thread: None, lease: HOUR }), ..file };
        let second = anew(&mut d.w, World::agent(&d.kit), claimed.clone(), &first);
        assert_eq!(d.w.item(&second).claim.map(|c| c.thread), Some(d.kit.clone()));
        same_again(&mut d.w, &d.kit, claimed, &second);
    }
}

/// Case 9: Closed, dropped, handed back, handed on or held with a note
/// since, the first is not what is filed now.
#[test]
fn a_filing_after_the_first_was_worked_through_is_new() {
    type End = fn(&mut Desk, &ItemId);
    let ends: [(&str, End); 5] = [
        ("closed", |d, item| {
            let close = ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "All checked.".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
            d.w.ok(d.w.member(), Command::ItemClose(close));
        }),
        ("dropped", |d, item| {
            d.w.ok(d.w.member(), command("item.drop", json!({ "item": item, "note": "No quotes left." })));
        }),
        ("handed back", |d, item| {
            // Held for agents again, and still not the hub's to start, as it
            // was filed: only its past claim tells.
            let kit = d.kit.clone();
            d.w.claim(&kit, item, HOUR).unwrap();
            d.w.ok(World::agent(&kit), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
        }),
        ("handed on with no note", |d, item| {
            // Its `item.filed` still says agents: only that it was handed on
            // since tells.
            d.w.ok(d.w.member(), command("item.hold", json!({ "item": item, "holder": { "kind": "member", "member": d.w.owner } })));
        }),
        ("held with a note", |d, item| {
            d.w.ok(d.w.member(), command("item.hold", json!({ "item": item, "holder": { "kind": "agent" }, "note": "After the shoot." })));
        }),
    ];
    for (what, end) in ends {
        let mut d = desk();
        let file = ItemFile { holder: Some(Holder::Agent { role: None }), auto_dispatch: Some(false), ..quotes(&d) };
        let first = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
        let as_filed = d.w.item(&first);
        end(&mut d, &first);
        assert_ne!(d.w.item(&first), as_filed, "the premise: {what}");
        anew(&mut d.w, World::agent(&d.kit), file, &first);
    }
}

/// Case 10: So is an item a thread owes, under no outcome, and one unfiled
/// in its project; the two, and one under an outcome, are never each other.
#[test]
fn owed_and_unfiled_items_are_taken_alike() {
    let mut d = desk();
    let bare = ItemFile { outcome: None, project: Some(d.project.clone()), ..quotes(&d) };
    let owed = ItemFile { thread: Some(d.kit.clone()), ..bare.clone() };
    let file = quotes(&d);
    let under = filed(&d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone())));
    let of_kit = anew(&mut d.w, World::agent(&d.kit), owed.clone(), &under);
    let unfiled = anew(&mut d.w, World::agent(&d.kit), bare.clone(), &of_kit);
    assert_eq!((d.w.item(&of_kit).thread, d.w.item(&unfiled).thread), (Some(d.kit.clone()), None));
    d.w.pass(35_000);
    same_again(&mut d.w, &d.kit, owed, &of_kit);
    same_again(&mut d.w, &d.kit, bare, &unfiled);
    same_again(&mut d.w, &d.kit, file, &under);

    // Owed by a thread outside every project.
    let home = d.w.thread(None, "Home");
    let owed = ItemFile { thread: Some(home.clone()), outcome: None, project: None, ..quotes(&d) };
    let first = filed(&d.w.ok(World::agent(&home), Command::ItemFile(owed.clone())));
    same_again(&mut d.w, &home, owed, &first);
}

/// Case 11: A playbook's steps alike in one round, and its next round, are
/// each items of their own. An item a thread adds to that plan is told in
/// the outcome's history once, and its retry not again.
#[test]
fn a_playbooks_steps_are_never_each_other_and_a_retry_changes_no_plan() {
    let mut d = desk();
    let step = json!({ "title": "Check it", "closes_on": { "kind": "manual" }, "waits_on": [] });
    let book: PlaybookId = made(&d.w.ok(d.w.member(), command("playbook.create", json!({ "scope": { "kind": "project", "project": d.project }, "name": "A check", "guidance": "Twice.", "steps": [step, step] }))));
    let hive = d.w.hive(&d.project);
    let round = |repeat: bool| Command::PlaybookFile(PlaybookFile { playbook: book.clone(), outcome: d.outcome.clone(), title: String::new(), repeat });
    let (first, second) = (round(false), round(true));
    d.w.ok(World::agent(&hive), first);
    assert_eq!(items(&d.w), 2, "both steps");
    d.w.ok(World::agent(&hive), second);
    assert_eq!(items(&d.w), 4, "and both again");

    let file = quotes(&d);
    let added = d.w.ok(World::agent(&d.kit), Command::ItemFile(file.clone()));
    assert_eq!(events_of(&added.events, EventKind::OutcomePlanChanged).len(), 1, "the premise: the plan's history says so");
    same_again(&mut d.w, &d.kit, file, &filed(&added));
}
