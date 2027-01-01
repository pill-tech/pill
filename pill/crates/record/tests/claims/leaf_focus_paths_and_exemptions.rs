//! Focus paths say what a thread changes, narrowly, and only work that
//! changes something holds other work back by paths:
//!
//! 1. `thread.register` and `thread.create` refuse a broad focus path (a
//!    repo, crate or app root, an absolute folder, `.`, `..`, a wildcard),
//!    saying why and what would do; files, deep leaf folders and `[]` pass.
//! 2. A project thread's automatic registration takes its task's paths
//!    that pass, dropping repo-root mounts and keeping leaf files.
//! 3. A read-only role's threads, and their helpers, hold nothing back by
//!    their focus paths or their claimed items' scope, in the check-in's
//!    digest and the hub's own dispatch; nor is an item held for one held
//!    back by paths.
//! 4. `CheckInPolicy::path_conflict_exempt_roles` (checked: roles there
//!    are, of the project or the workspace, each once) does the same for
//!    the roles it names, both ways, while named overlaps and lane limits
//!    still hold. An exempt lead's claims hold work back by paths only
//!    while a writing helper is at work under it (running, queued, or
//!    holding work or a turn waiting between turns, or something under
//!    way that wakes it: a job, a wake, a blocking ask, a peer or helper
//!    wait, a live board schedule or a board watch of its own): one idle
//!    frees them at once, without being archived (`waves/active #42904`,
//!    `#45746`).
//! 5. A claim whose thread is archived or gone, and an idle thread with no
//!    claim, hold nothing back; an idle thread holding a claim still does.
//! 6. Broad focus paths kept from before the check are ignored.
//! 7. A thread whose latest registration says it finished holds nothing
//!    back by the paths it kept, woken or claiming, and the hub's summary
//!    keeps it finished; registering again as under way re-arms them. A
//!    path under way is said with what holds it: `thread` or `claimed`
//!    (the item, never its claim thread) (`bugs/triage #33783`).
//!
//! `itm_01M9XC1256Z2HSB6NNHXADWR0E` (`waves/active #18160`).
//!
//! Run with `cargo test -p pill-record --test claims leaf_focus_paths_and_exemptions::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_proto::reads::ThreadsIndexArgs;
use pill_record::{SqliteStore, EVENT_COALESCE_MS, FAILED, FOLDED};
use serde_json::{json, Value};
use std::path::PathBuf;

const LEASE: Millis = 6 * HOUR;
const RUNNER: &str = "crates/hub/src/runner.rs";
const GATEWAY: &str = "crates/hub/src/gateway.rs";
const TOOLS: &str = "/srv/repo/crates/hub/src/tools.rs";
const HANDBOOK: &str = "/srv/repo/docs/handbook/guide.md";
/// The hub crate's files these tests work beside, as an item's `touches`
/// name them (a broad `crates/hub/` is refused): meeting every one of
/// [`RUNNER`], [`GATEWAY`] and [`TOOLS`].
const HUB_FILES: &[&str] = &[RUNNER, GATEWAY, "crates/hub/src/tools.rs"];

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A world kept in a file, so a test may write a row as an older record
/// keeps it.
fn file_world(tag: &str) -> (World, PathBuf) {
    let (store, path) = file_store(tag);
    (World::with(store), path)
}

fn file_store(tag: &str) -> (SqliteStore, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-leaf-focus-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (SqliteStore::open(&path).unwrap(), path)
}

/// Every overlap queues the new item behind the one it overlaps: a decided
/// overlap, so the items name each other.
struct Queues;

impl pill_record::FileDecider for Queues {
    fn decide(&self, _new: &pill_record::Candidate<'_>, _existing: &Item, _thing: &Thing, _rules: &[Rule]) -> pill_record::Verdict {
        pill_record::Verdict { decision: Decision::Queue, rule: None, note: Some("one at a time".into()) }
    }
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn reg(w: &World, thread: &ThreadId) -> ThreadRegistration {
    w.store.registration(thread).unwrap().expect("registered")
}

fn register(thread: &ThreadId, paths: &[&str]) -> Command {
    Command::ThreadRegister(ThreadRegister {
        thread: Some(thread.clone()),
        title: "At work".into(),
        short_desc: "Working on what its paths say.".into(),
        focus_paths: Some(paths.iter().map(|p| p.to_string()).collect()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    })
}

/// `thread` registers `paths`, as itself.
fn focus(w: &mut World, thread: &ThreadId, paths: &[&str]) {
    w.ok(World::agent(thread), register(thread, paths));
    assert_eq!(reg(w, thread).focus_paths, paths, "the premise: {thread} registered its paths");
}

/// `thread`'s turn wanted: running, or waiting for room (under way either way).
fn start(w: &mut World, thread: &ThreadId) {
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output;
    assert!(matches!(wanted, Output::Started | Output::Queued { .. }), "{wanted:?}");
    assert!(matches!(thread_row(w, thread).state, ThreadState::Running | ThreadState::Queued), "the premise: under way");
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: LEASE }));
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(by.clone()), "the premise: claimed");
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(json!({ "role": role, "at_once": at_once })).unwrap()));
}

/// What a probe works on.
#[derive(Default, Clone, Copy)]
struct Probe<'a> {
    paths: &'a [&'a str],
    touches: &'a [&'a str],
    lanes: &'a [&'a str],
}

fn touching<'a>(touches: &'a [&'a str]) -> Probe<'a> {
    Probe { touches, ..Probe::default() }
}

fn pathed<'a>(paths: &'a [&'a str]) -> Probe<'a> {
    Probe { paths, ..Probe::default() }
}

/// An item held for `role`, on `scope`, never started by the hub: Hive's
/// to place, so it stays ready and the digest says what holds it back.
fn probe(w: &mut World, outcome: &OutcomeId, role: &RoleId, title: &str, scope: Probe<'_>) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file.paths = scope.paths.iter().map(|p| p.to_string()).collect();
    file.touches = scope.touches.iter().map(|t| t.to_string()).collect();
    file.lanes = scope.lanes.iter().map(|l| l.to_string()).collect();
    w.file(w.member(), file).0
}

/// What holds a ready item of `project` back, as the check-in's digest says,
/// read past the startup grace of the items' own Hive workers (filing one
/// opened or told one, `hub::Placers::being_placed`), so what is ready is Hive's.
fn conflict(w: &World, project: &ProjectId, item: &ItemId) -> Option<String> {
    let (digest, text) = w.store.check_in_digest(project, w.now + EVENT_COALESCE_MS, None, Some(&pill_record::ReadGate::open())).unwrap();
    digest.ready.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not ready in {text}")).conflict.clone()
}

/// A path under way a seen thread's focus paths hold.
fn by_thread(thread: &ThreadId, path: &str) -> String {
    format!("thread `{thread}` touches `{path}` under way")
}

/// A path under way a claimed item's scope holds: named by the item, never
/// its claim thread.
fn by_item(item: &ItemId, path: &str) -> String {
    format!("claimed `{item}` touches `{path}` under way")
}

/// The item `thread` holds a claim on.
fn claim_of(w: &World, thread: &ThreadId) -> ItemId {
    w.store.all::<Item>().unwrap().into_iter().find(|i| i.claim.as_ref().is_some_and(|c| c.thread == *thread)).expect("the premise: it claims one").id
}

/// An item held for `role` the hub starts itself, touching `scope`:
/// whether it was started as it was filed.
fn hub_starts(w: &mut World, outcome: &OutcomeId, role: &RoleId, scope: &str) -> bool {
    hub_filed(w, outcome, role, scope).1
}

/// [`hub_starts`], and the item filed.
fn hub_filed(w: &mut World, outcome: &OutcomeId, role: &RoleId, scope: &str) -> (ItemId, bool) {
    let mut file = item_under(outcome, &format!("Started by the hub: {scope}"));
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.touches = vec![scope.to_owned()];
    let (item, _) = w.file(w.member(), file);
    let row = w.item(&item);
    assert!(row.auto_dispatch, "the premise: the hub's to start");
    let started = row.claim.is_some();
    (item, started)
}

fn set_policy(w: &mut World, project: &ProjectId, args: Value) -> Result<Applied, Rejected> {
    let mut args = args;
    args["project"] = json!(project);
    w.send(w.member(), command("project.set_check_in_policy", args))
}

fn exempt_roles(w: &World, project: &ProjectId) -> Vec<RoleId> {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_policy.path_conflict_exempt_roles
}

fn invalid_saying(refused: &Rejected, words: &[&str]) {
    match refused {
        Rejected::Invalid { reason } => {
            for said in words {
                assert!(reason.contains(said), "`{said}` not in: {reason}");
            }
        }
        other => panic!("refused as {other:?}, not invalid"),
    }
}

// ------------------------------------------------ (1) register and create

#[test]
fn a_broad_focus_path_is_refused_saying_what_would_do() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Worker");
    for (broad, why) in [
        ("/Volumes/External/pill", "absolute folder"),
        ("/Users/alice/work/repo", "absolute folder"),
        ("~/code/app", "absolute folder"),
        ("pill/crates/hub", "3 levels"),
        ("crates", "1 level"),
        ("pill/crates/hub/src", "source root"),
        (".", "root, dot or home"),
        ("/", "root, dot or home"),
        ("crates/hub/**", "wildcard"),
        ("../elsewhere/src/main.rs", "climbs out"),
        (".git", "version-control"),
    ] {
        let refused = w.refused(World::agent(&worker), register(&worker, &["src/main.rs", broad]));
        invalid_saying(&refused, &[broad, why, "focus_paths: []", "crates/hub/src/runner"]);
    }
    assert!(w.store.registration(&worker).unwrap().is_none_or(|r| r.focus_paths.is_empty()), "nothing of a refused registration is kept");

    let fine = ["pill/crates/hub/src/runner", "pill/Cargo.toml", "Makefile", ".gitattributes", "/Volumes/External/pill/pill/crates/record/src/check_in.rs"];
    focus(&mut w, &worker, &fine);
    focus(&mut w, &worker, &[]);
}

#[test]
fn a_thread_made_with_a_broad_focus_path_is_not_made() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let made_with = |paths: &[&str]| {
        let mut create = new_thread(Some(&launch), "Runner work");
        create.role = Some(workhorse.clone());
        create.short_desc = Some("Reworking the runner.".into());
        create.focus_paths = paths.iter().map(|p| p.to_string()).collect();
        Command::ThreadCreate(create)
    };
    let before = w.store.all::<Thread>().unwrap().len();
    let refused = w.refused(World::agent(&hive), made_with(&["crates/hub/src"]));
    invalid_saying(&refused, &["crates/hub/src", "3 levels"]);
    let refused = w.refused(World::agent(&hive), made_with(&["pill/crates/hub/src"]));
    invalid_saying(&refused, &["pill/crates/hub/src", "source root"]);
    let refused = w.refused(World::agent(&hive), made_with(&["/srv/repo"]));
    invalid_saying(&refused, &["/srv/repo", "absolute folder"]);
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before, "a refused thread was made");

    let thread: ThreadId = made(&w.ok(World::agent(&hive), made_with(&["crates/hub/src/runner"])));
    assert_eq!(reg(&w, &thread).focus_paths, ["crates/hub/src/runner"]);
}

// ----------------------------------------------- (2) automatic registration

#[test]
fn an_automatic_registration_drops_repo_root_mounts_and_keeps_leaf_files() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let paths: Vec<String> =
        ["/srv/repo", "/Volumes/External/pill", "/srv/repo/src/main.rs", "/srv/repo/crates/hub/src/runner.rs", "/srv/repo/crates/hub/src"].map(String::from).to_vec();
    let mut create = new_thread(Some(&launch), "Hive");
    create.paths = paths.clone();
    let hive: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let mut create = new_thread(Some(&launch), "Gateway work");
    create.role = Some(w.project_role(&launch, ProjectRole::Workhorse));
    create.paths = paths.clone();
    let worker: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    w.ok(World::agent(&hive), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Restrict the gateway pick".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(reg(&w, &worker).focus_paths, ["/srv/repo/src/main.rs", "/srv/repo/crates/hub/src/runner.rs"], "only the leaf files");
    assert_eq!(thread_row(&w, &worker).paths.len(), paths.len(), "its task's paths themselves untouched");
}

// --------------------------------------------------- (3) read-only roles

/// A project with a read-only reviewer at work: a reviewer thread running,
/// registered on [`RUNNER`] and holding a reviewed item on [`TOOLS`], and
/// its helper (in a writing role) running, registered on [`GATEWAY`].
struct ReadOnly {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    reviewer: RoleId,
}

fn read_only_at_work() -> ReadOnly {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let scope = Scope::Project { project: project.clone() };
    let reviewer = w.role("Reviewer", |r| {
        r.scope = scope;
        r.reads_only = true;
    });
    let review = w.thread_in(&project, &reviewer, "Review the runner");
    focus(&mut w, &review, &[RUNNER]);
    let reviewed = probe(&mut w, &outcome, &reviewer, "Review the tools", pathed(&[TOOLS]));
    claim(&mut w, &review, &reviewed);
    start(&mut w, &review);
    let mut create = new_thread(Some(&project), "Reviewer's helper");
    create.parent = Some(ThreadParent { thread: review.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_ne!(thread_row(&w, &helper).role.as_ref(), Some(&reviewer), "the premise: read-only only through the reviewer it helps");
    focus(&mut w, &helper, &[GATEWAY]);
    start(&mut w, &helper);
    ReadOnly { w, project, outcome, workhorse, reviewer }
}

#[test]
fn a_read_only_roles_threads_and_helpers_hold_nothing_back_by_paths() {
    let ReadOnly { mut w, project, outcome, workhorse, reviewer: _ } = read_only_at_work();
    let under_runner = probe(&mut w, &outcome, &workhorse, "Beside the review", touching(HUB_FILES));
    let under_tools = probe(&mut w, &outcome, &workhorse, "Beside the reviewed item", pathed(&["/srv/repo/crates/hub/src"]));
    let on_gateway = probe(&mut w, &outcome, &workhorse, "Beside the helper", touching(&[GATEWAY]));
    for item in [&under_runner, &under_tools, &on_gateway] {
        assert_eq!(conflict(&w, &project, item), None, "{item}: held back by read-only work");
    }
    assert!(hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub held back work beside read-only work");

    // A writing thread on the same file still holds work back, and an item
    // held for the read-only role still is not.
    let ReadOnly { mut w, project, outcome, workhorse, reviewer } = read_only_at_work();
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);
    let held = probe(&mut w, &outcome, &workhorse, "Beside the writer", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &held).as_deref(), Some(by_thread(&writer, RUNNER).as_str()));
    assert!(!hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub started work beside a writer");
    let review_more = probe(&mut w, &outcome, &reviewer, "Review beside the writer", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &review_more), None, "an item for a read-only role is never held back by paths");
}

// ------------------------------------------------- (4) the project's policy

#[test]
fn the_policy_takes_only_roles_there_are_of_the_project_or_the_workspace_each_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Taxes");
    let theirs = w.project_role(&other, ProjectRole::Workhorse);
    let scope = Scope::Project { project: launch.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    let ops = w.role("Ops", |_| {});
    let nobody: RoleId = "rol_00000000000000000000000000".parse().unwrap();

    let refused = set_policy(&mut w, &launch, json!({ "path_conflict_exempt_roles": [docs, nobody] })).unwrap_err();
    invalid_saying(&refused, &["path_conflict_exempt_roles", "no role", nobody.as_str()]);
    let refused = set_policy(&mut w, &launch, json!({ "path_conflict_exempt_roles": [theirs] })).unwrap_err();
    invalid_saying(&refused, &["path_conflict_exempt_roles", "another project's", theirs.as_str()]);
    assert!(exempt_roles(&w, &launch).is_empty(), "nothing of a refused policy is kept");

    let set = set_policy(&mut w, &launch, json!({ "path_conflict_exempt_roles": [docs, ops, docs] })).unwrap();
    assert_eq!(exempt_roles(&w, &launch), [docs.clone(), ops.clone()], "each once, in the order given");
    let said = events_of(&set.events, EventKind::ProjectCheckInPolicySet);
    assert_eq!(said[0].detail["changed"], json!(["path_conflict_exempt_roles"]), "{:?}", said[0].detail);
    // Another field leaves it as it is; `[]` clears it.
    set_policy(&mut w, &launch, json!({ "nudge_idle_mins": 10 })).unwrap();
    assert_eq!(exempt_roles(&w, &launch), [docs.clone(), ops.clone()]);
    set_policy(&mut w, &launch, json!({ "path_conflict_exempt_roles": [] })).unwrap();
    assert!(exempt_roles(&w, &launch).is_empty());
    // A Hive's worker may not set it.
    let worker = w.thread(Some(&launch), "Worker");
    let args = json!({ "project": launch, "path_conflict_exempt_roles": [docs] });
    assert!(w.send(World::agent(&worker), command("project.set_check_in_policy", args)).is_err());
}

#[test]
fn a_policy_exempt_role_holds_nothing_back_by_paths_both_ways_while_names_and_lanes_still_hold() {
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_decider(Box::new(Queues)));
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_policy(&mut w, &project, json!({ "lane_limits": { "hot": 1 }, "path_conflict_exempt_roles": [docs] })).unwrap();

    // Filed first: the docs item, filed after it about the same thing,
    // queues behind it, and the two name each other.
    let mut file = item_under(&outcome, "Names the docs item");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.things = vec![about("tracker.example/issue/7")];
    let (named, _) = w.file(w.member(), file);
    let mut file = item_under(&outcome, "Write the handbook");
    file.holder = Some(Holder::Agent { role: Some(docs.clone()) });
    file.auto_dispatch = Some(false);
    file.paths = vec![HANDBOOK.into()];
    file.touches = vec![TOOLS.into()];
    file.lanes = vec!["hot".into()];
    file.things = vec![about("tracker.example/issue/7")];
    let (handbook, _) = w.file(w.member(), file);
    assert!(w.item(&handbook).overlaps.iter().any(|o| o.other == named), "the premise: a decided overlap");
    let writer = w.thread_in(&project, &docs, "Handbook");
    claim(&mut w, &writer, &handbook);
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);

    // A writing worker's claimed item, idle.
    let record = "/srv/repo/crates/record/src/hub.rs";
    let busy = probe(&mut w, &outcome, &workhorse, "Rework the record", pathed(&[record]));
    let worker = w.thread_in(&project, &workhorse, "Record");
    claim(&mut w, &worker, &busy);

    let beside_focus = probe(&mut w, &outcome, &workhorse, "Beside the docs thread", touching(HUB_FILES));
    let beside_scope = probe(&mut w, &outcome, &workhorse, "Beside the handbook", pathed(&["/srv/repo/docs"]));
    let in_lane = probe(&mut w, &outcome, &workhorse, "In the hot lane", Probe { lanes: &["hot"], ..Probe::default() });
    let docs_beside = probe(&mut w, &outcome, &docs, "Docs beside the record", pathed(&["/srv/repo/crates/record/src"]));
    let work_beside = probe(&mut w, &outcome, &workhorse, "Work beside the record", pathed(&["/srv/repo/crates/record/src"]));
    assert_eq!(conflict(&w, &project, &beside_focus), None);
    assert_eq!(conflict(&w, &project, &beside_scope), None);
    assert_eq!(conflict(&w, &project, &docs_beside), None, "an item for an exempt role is never held back by paths");
    assert_eq!(conflict(&w, &project, &work_beside).as_deref(), Some(by_item(&busy, record).as_str()), "a writer's claim still holds");
    assert_eq!(conflict(&w, &project, &named).as_deref(), Some(format!("overlaps claimed `{handbook}`").as_str()));
    assert_eq!(conflict(&w, &project, &in_lane).as_deref(), Some("lane `hot` full 1/1"));

    // A batch dispatch weighs it the same.
    let hive = w.hive(&project);
    let results = match w.ok(World::agent(&hive), command("item.batch", json!({ "project": project, "action": "dispatch", "items": [beside_focus, named, in_lane, work_beside], "role": workhorse }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    };
    let result = |item: &ItemId| results.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}")).clone();
    assert!(result(&beside_focus).ok, "{results:?}");
    assert_eq!(result(&named).code.as_deref(), Some("overlap_conflict"), "{results:?}");
    assert_eq!(result(&in_lane).code.as_deref(), Some("lane_wip_full"), "{results:?}");
    assert_eq!(result(&work_beside).code.as_deref(), Some("path_overlap"), "{results:?}");

    // Cleared, the docs thread's paths hold work back again.
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [] })).unwrap();
    let held = probe(&mut w, &outcome, &workhorse, "Beside the runner", touching(&[RUNNER]));
    assert!(conflict(&w, &project, &held).is_some_and(|c| c.contains("under way")), "{:?}", conflict(&w, &project, &held));
}

#[test]
fn the_hub_starts_work_beside_a_policy_exempt_role() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let ops = w.role("Ops", |_| {});
    let hive = w.hive(&project);
    let mut create = new_thread(Some(&project), "Watch the runner");
    create.role = Some(ops.clone());
    let watcher: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    focus(&mut w, &watcher, &[RUNNER]);
    start(&mut w, &watcher);
    let mut file = item_under(&outcome, "Started by the hub beside the watcher");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.touches = HUB_FILES.iter().map(|t| t.to_string()).collect();
    let (deferred, _) = w.file(w.member(), file);
    assert!(w.item(&deferred).claim.is_none(), "the premise: the watcher's paths held it back before");
    // Setting the policy starts what waited.
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [ops] })).unwrap();
    assert!(w.item(&deferred).claim.is_some(), "a workspace role the policy names holds nothing back");
}

// ------------------------------------- (5) archived, gone and idle threads

/// `thread` archived as an older record may keep it: its claims kept.
fn archived_keeping_claims(w: &World, path: &PathBuf, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let written = raw.execute("UPDATE r_thread SET state = 'archived', body = json_set(body, '$.state', 'archived') WHERE id = ?1", [thread.as_str()]).unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(thread_row(w, thread).state, ThreadState::Archived, "the premise: archived");
}

/// A thread that is gone, its claim and registry row left as an older
/// record keeps them.
fn forget(w: &World, path: &PathBuf, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_thread WHERE id = ?", [thread.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: gone");
}

#[test]
fn archived_gone_and_idle_unclaimed_threads_hold_nothing_back_while_an_idle_claimant_does() {
    let (mut w, path) = file_world("archived-gone-idle");
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let claimant = |w: &mut World, name: &str| {
        let item = probe(w, &outcome, &workhorse, &format!("Rework {name}"), pathed(&[&format!("/srv/repo/crates/{name}/src/lib.rs")]));
        let thread = w.thread_in(&project, &workhorse, name);
        claim(w, &thread, &item);
        focus(w, &thread, &[&format!("crates/{name}/src/main.rs")]);
        (thread, item)
    };
    let (archived, archived_item) = claimant(&mut w, "alpha");
    let (gone, gone_item) = claimant(&mut w, "beta");
    let (idle, idle_item) = claimant(&mut w, "delta");
    let unclaimed = w.thread_in(&project, &workhorse, "gamma");
    focus(&mut w, &unclaimed, &["crates/gamma/src/main.rs"]);
    archived_keeping_claims(&w, &path, &archived);
    forget(&w, &path, &gone);
    assert_eq!(w.item(&archived_item).claim.map(|c| c.thread), Some(archived.clone()), "the premise: its claim kept");
    assert_eq!(w.item(&gone_item).claim.map(|c| c.thread), Some(gone.clone()), "the premise: its claim kept");
    assert!(!matches!(thread_row(&w, &idle).state, ThreadState::Running | ThreadState::Queued), "the premise: idle");

    for name in ["alpha", "beta", "gamma"] {
        let focused = probe(&mut w, &outcome, &workhorse, &format!("Beside {name}'s thread"), touching(&[&format!("crates/{name}/src/main.rs")]));
        let scoped = probe(&mut w, &outcome, &workhorse, &format!("Beside {name}'s item"), pathed(&[&format!("/srv/repo/crates/{name}/src")]));
        assert_eq!(conflict(&w, &project, &focused), None, "{name}: held back by its thread's paths");
        assert_eq!(conflict(&w, &project, &scoped), None, "{name}: held back by its claimed item");
    }
    let focused = probe(&mut w, &outcome, &workhorse, "Beside the idle claimant", touching(&["crates/delta/src/main.rs"]));
    assert_eq!(conflict(&w, &project, &focused).as_deref(), Some(by_thread(&idle, "crates/delta/src/main.rs").as_str()), "an idle claimant still holds its leaf");
    let scoped = probe(&mut w, &outcome, &workhorse, "Beside the idle claimant's item", pathed(&["/srv/repo/crates/delta/src"]));
    assert_eq!(conflict(&w, &project, &scoped).as_deref(), Some(by_item(&idle_item, "/srv/repo/crates/delta/src/lib.rs").as_str()));
    assert!(hub_starts(&mut w, &outcome, &workhorse, "crates/alpha/src/lib.rs"), "the hub held back work beside an archived thread's claim");
    assert!(!hub_starts(&mut w, &outcome, &workhorse, "crates/delta/src/lib.rs"), "the hub started work beside an idle claimant");
}

// ------------------------------------------- (6) paths kept from before

#[test]
fn broad_focus_paths_kept_from_before_the_check_hold_nothing_back() {
    let (mut w, path) = file_world("kept-before");
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let old = w.thread_in(&project, &workhorse, "Old registration");
    focus(&mut w, &old, &["crates/echo/src/main.rs"]);
    let kept = ["crates/hub", "/Volumes/External/pill", ".", "crates/echo/src/main.rs"];
    let raw = rusqlite::Connection::open(&path).unwrap();
    let json = serde_json::to_string(&kept).unwrap();
    assert_eq!(raw.execute("UPDATE thread_registry SET focus_paths_json = ?1 WHERE thread_id = ?2", [json.as_str(), old.as_str()]).unwrap(), 1);
    drop(raw);
    assert_eq!(reg(&w, &old).focus_paths, kept, "read as kept, never refused");
    start(&mut w, &old);

    let hub = probe(&mut w, &outcome, &workhorse, "Under the old crate path", touching(&[RUNNER]));
    let volume = probe(&mut w, &outcome, &workhorse, "Under the old mount", pathed(&["/Volumes/External/pill/docs/index.md"]));
    assert_eq!(conflict(&w, &project, &hub), None, "a kept crate path holds nothing back");
    assert_eq!(conflict(&w, &project, &volume), None, "a kept mount holds nothing back");
    let echo = probe(&mut w, &outcome, &workhorse, "Beside the leaf", touching(&["crates/echo/src/main.rs"]));
    assert_eq!(conflict(&w, &project, &echo).as_deref(), Some(by_thread(&old, "crates/echo/src/main.rs").as_str()), "a kept leaf still holds");
    assert!(hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub held back work on a kept crate path");
}

// ------------------------------------------- (7) Step 4 fix round (#18840)

/// Hive dispatches `items` to `role` by hand (`item.batch`).
fn dispatch(w: &mut World, project: &ProjectId, items: &[&ItemId], role: &RoleId) -> Vec<BatchResult> {
    let hive = w.hive(project);
    match w.ok(World::agent(&hive), command("item.batch", json!({ "project": project, "action": "dispatch", "items": items, "role": role }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    }
}

/// A project with a workhorse (room for 8) and a role its policy exempts.
fn with_docs() -> (World, ProjectId, OutcomeId, RoleId, RoleId) {
    with_docs_in(World::new())
}

/// [`with_docs`], in the world given.
fn with_docs_in(mut w: World) -> (World, ProjectId, OutcomeId, RoleId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_at_once(&mut w, &docs, 8);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [docs] })).unwrap();
    (w, project, outcome, workhorse, docs)
}

/// P1-1: the hub's summary of a discussion (no title) keeps the paths
/// kept, as they are, even ones the check would refuse now.
#[test]
fn a_hub_summary_keeps_focus_paths_kept_from_before_as_they_are() {
    let (mut w, path) = file_world("summary-kept");
    let project = w.project("Spring launch");
    let talk = w.discussion(&project, "Launch talk");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "Draft the launch post".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let kept = ["/Volumes/External/pill-videos", "crates/hub"];
    let raw = rusqlite::Connection::open(&path).unwrap();
    let json = serde_json::to_string(&kept).unwrap();
    assert_eq!(raw.execute("UPDATE thread_registry SET focus_paths_json = ?1 WHERE thread_id = ?2", [json.as_str(), talk.as_str()]).unwrap(), 1);
    drop(raw);
    let summary = Command::ThreadRegister(ThreadRegister {
        thread: Some(talk.clone()),
        title: String::new(),
        short_desc: "Drafting the post and the FAQ".into(),
        focus_paths: Some(Vec::new()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    });
    w.hub(summary).expect("the hub's summary is never refused for paths it did not send");
    let now = reg(&w, &talk);
    assert_eq!(now.current_desc, "Drafting the post and the FAQ");
    assert_eq!(now.focus_paths, kept, "kept as they were, unchecked");

    // HM-11b follow-up: so does the thread's own update that leaves them
    // out; naming them again is checked, and refused.
    let own = |desc: &str, focus_paths: Option<Vec<String>>| {
        Command::ThreadRegister(ThreadRegister { thread: Some(talk.clone()), title: String::new(), short_desc: desc.into(), focus_paths, lineage_note: None, reason: None, expect_revision: None })
    };
    w.ok(World::agent(&talk), own("Now the pricing page", None));
    let now = reg(&w, &talk);
    assert_eq!((now.current_desc.as_str(), now.focus_paths.as_slice()), ("Now the pricing page", kept.map(String::from).as_slice()));
    let refused = w.refused(World::agent(&talk), own("Now the FAQ", Some(kept.map(String::from).to_vec())));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
}

/// P2-1: an item's paths are weighed by the role a dispatch hands it to,
/// not the one it was held for.
#[test]
fn a_dispatch_weighs_paths_by_the_role_it_hands_the_item_to() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);
    // Held for docs (exempt), handed to the workhorse: its paths count.
    let to_writer = probe(&mut w, &outcome, &docs, "Docs work handed to a writer", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &to_writer), None, "the premise: held for an exempt role");
    let results = dispatch(&mut w, &project, &[&to_writer], &workhorse);
    assert_eq!(results[0].code.as_deref(), Some("path_overlap"), "{results:?}");
    assert!(results[0].error.as_deref().is_some_and(|e| e.contains(RUNNER)), "{results:?}");
    assert!(w.item(&to_writer).claim.is_none());
    // Held for the workhorse, handed to docs: its paths do not.
    let to_docs = probe(&mut w, &outcome, &workhorse, "Writer work handed to docs", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &to_docs).as_deref(), Some(by_thread(&writer, RUNNER).as_str()), "the premise: held for a writer");
    let results = dispatch(&mut w, &project, &[&to_docs], &docs);
    assert!(results[0].ok, "{results:?}");
    assert_eq!(w.item(&to_docs).holder, Holder::Agent { role: Some(docs.clone()) });
}

/// An item held for Hive, whose role the policy exempts, is Hive's to hand
/// to a worker: the digest weighs its paths as that dispatch would, so one
/// it would refuse is never counted placeable. One held for another exempt
/// role is that role's to do, and one that touches nothing under way stays
/// placeable. Nothing Hive's own threads touch holds work back all the same.
#[test]
fn an_item_held_for_an_exempt_hive_is_weighed_as_its_workers() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    set_policy(
        &mut w,
        &project,
        json!({ "path_conflict_exempt_roles": [docs, hive_role] }),
    )
    .unwrap();
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER, HANDBOOK]);
    start(&mut w, &writer);
    let met = probe(
        &mut w,
        &outcome,
        &hive_role,
        "Meets the runner",
        touching(&[RUNNER]),
    );
    let by_path = probe(
        &mut w,
        &outcome,
        &hive_role,
        "Its paths meet the handbook",
        pathed(&[HANDBOOK]),
    );
    let clear = probe(
        &mut w,
        &outcome,
        &hive_role,
        "Meets nothing",
        touching(&[GATEWAY]),
    );
    let bare = probe(
        &mut w,
        &outcome,
        &hive_role,
        "Says no paths",
        Probe::default(),
    );
    let for_docs = probe(
        &mut w,
        &outcome,
        &docs,
        "Docs beside the runner",
        touching(&[RUNNER]),
    );
    for (item, path) in [(&met, RUNNER), (&by_path, HANDBOOK)] {
        assert_eq!(
            conflict(&w, &project, item).as_deref(),
            Some(by_thread(&writer, path).as_str()),
            "{}",
            w.item(item).title
        );
    }
    for item in [&clear, &bare, &for_docs] {
        assert_eq!(conflict(&w, &project, item), None, "{}", w.item(item).title);
    }
    let (digest, text) = w
        .store
        .check_in_digest(
            &project,
            w.now + EVENT_COALESCE_MS,
            None,
            Some(&pill_record::ReadGate::open()),
        )
        .unwrap();
    assert_eq!(
        (digest.ready_count, digest.ready_actionable_count),
        (5, 3),
        "{text}"
    );
    assert!(
        digest.ready[3..]
            .iter()
            .all(|r| r.item == met || r.item == by_path),
        "after the placeable: {text}"
    );
    assert!(
        digest.roles.iter().all(|r| r.role != hive_role),
        "Hive's own role has no room to fill: {text}"
    );
    let room = digest.roles.iter().find(|r| r.role == docs).unwrap();
    assert_eq!(
        (room.ready, room.actionable),
        (1, 1),
        "another exempt role's item stays its own to place: {text}"
    );

    // As the dispatch says.
    let results = dispatch(&mut w, &project, &[&met, &by_path, &clear], &workhorse);
    let codes: Vec<Option<&str>> = results.iter().map(|r| r.code.as_deref()).collect();
    assert_eq!(
        codes,
        [Some("path_overlap"), Some("path_overlap"), None],
        "{results:?}"
    );

    // Hive's own claim and paths still hold nothing back.
    let hive = w.hive(&project);
    let hives = probe(
        &mut w,
        &outcome,
        &hive_role,
        "Merge the tools",
        touching(&["crates/hub/src/tools.rs"]),
    );
    claim(&mut w, &hive, &hives);
    let beside = probe(
        &mut w,
        &outcome,
        &workhorse,
        "Beside Hive's claim",
        touching(&["crates/hub/src/tools.rs"]),
    );
    assert_eq!(conflict(&w, &project, &beside), None);
}

/// What a worker hands back to Hive with a note ("needs a review") stays
/// placeable beside work on the same file, whether paths hold Hive's own
/// role back or not: a role they never hold back starts on it. The digest
/// still says what a writer would wait for. What is Hive's to hand to a
/// writer waits, whoever else noted it, and a full lane holds back a
/// hand-back too.
#[test]
fn a_workers_hand_back_to_hive_stays_placeable_beside_work_on_its_file() {
    for hive_exempt in [true, false] {
        let (mut w, project, outcome, workhorse, docs) = with_docs();
        let hive_role = w.project_role(&project, ProjectRole::Hive);
        let exempt = if hive_exempt {
            vec![&docs, &hive_role]
        } else {
            vec![&docs]
        };
        set_policy(
            &mut w,
            &project,
            json!({ "path_conflict_exempt_roles": exempt, "lane_limits": { "hot": 1 } }),
        )
        .unwrap();
        let hive = w.hive(&project);
        let built = probe(&mut w, &outcome, &workhorse, "Built", touching(&[RUNNER]));
        let in_lane = probe(
            &mut w,
            &outcome,
            &workhorse,
            "Built in a lane",
            Probe {
                lanes: &["hot"],
                ..touching(&[RUNNER])
            },
        );
        let to_hive = |item: &ItemId, note: &str| {
            command(
                "item.hold",
                json!({ "item": item, "holder": { "kind": "agent", "role": hive_role }, "note": note }),
            )
        };
        for item in [&built, &in_lane] {
            let worker = w.thread_in(&project, &workhorse, "Its worker");
            claim(&mut w, &worker, item);
            w.ok(
                World::agent(&worker),
                to_hive(item, "Step 1 done, needs a review"),
            );
        }
        let to_write = probe(
            &mut w,
            &outcome,
            &hive_role,
            "To write",
            touching(&[RUNNER]),
        );
        let noted = probe(
            &mut w,
            &outcome,
            &hive_role,
            "Noted by Hive",
            touching(&[RUNNER]),
        );
        w.ok(World::agent(&hive), to_hive(&noted, "after the release"));
        let lane = probe(
            &mut w,
            &outcome,
            &workhorse,
            "Fills the lane",
            Probe {
                lanes: &["hot"],
                ..Probe::default()
            },
        );
        let writer = w.thread_in(&project, &workhorse, "Rework the runner");
        claim(&mut w, &writer, &lane);
        focus(&mut w, &writer, &[RUNNER]);
        start(&mut w, &writer);

        let asked = pill_proto::reads::CheckInStateArgs {
            actionable_only: true,
            ..Default::default()
        };
        let read = |w: &World, asked: &pill_proto::reads::CheckInStateArgs| {
            w.store
                .check_in_digest_filtered(
                    &project,
                    w.now + EVENT_COALESCE_MS,
                    None,
                    Some(&pill_record::ReadGate::open()),
                    None,
                    None,
                    asked,
                    true,
                )
                .unwrap()
        };
        let (digest, text) = read(&w, &Default::default());
        let row = |item: &ItemId| {
            digest
                .ready
                .iter()
                .find(|r| r.item == *item)
                .unwrap_or_else(|| panic!("{item} not ready in {text}"))
        };
        let runner = by_thread(&writer, RUNNER);
        let says = |item: &ItemId| {
            (
                row(item).actionable(),
                row(item).conflict.as_deref(),
                row(item).worker_conflict.as_deref(),
            )
        };
        assert_eq!(says(&built), (true, None, Some(runner.as_str())), "{text}");
        assert_eq!(
            says(&to_write),
            (false, Some(runner.as_str()), None),
            "{text}"
        );
        assert_eq!(says(&noted), (false, Some(runner.as_str()), None), "{text}");
        assert_eq!(
            says(&in_lane),
            (false, Some("lane `hot` full 1/1"), None),
            "{text}"
        );
        assert_eq!(digest.ready[0].item, built, "ahead of what waits: {text}");
        assert_eq!(
            (digest.ready_actionable_count, digest.ready_conflicted_count),
            (1, 3),
            "{text}"
        );
        assert!(
            text.contains(&format!("; a writer waits: {runner}")),
            "{text}"
        );
        let (placeable, _) = read(&w, &asked);
        assert_eq!(
            placeable.ready.iter().map(|r| &r.item).collect::<Vec<_>>(),
            [&built]
        );

        let results = dispatch(&mut w, &project, &[&built], &docs);
        assert!(results[0].ok, "as the digest says: {results:?}");
    }
}

/// Only the project's own work handed back stays placeable beside work on
/// its file. A note from a thread of Home's did none of it: what comes next
/// is a writer's, so the conflict is said as Hive's own item's is, and as a
/// dispatch to a writer is refused. A reviewer's hand-back counts as a
/// worker's: an approval goes on to an audit or the merge.
#[test]
fn an_outsiders_note_on_an_item_for_hive_never_hides_its_conflict() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [docs, hive_role] })).unwrap();
    let to_hive = |item: &ItemId, note: &str| {
        command("item.hold", json!({ "item": item, "holder": { "kind": "agent", "role": hive_role }, "note": note }))
    };
    let home: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "At Home"))));
    let homes = probe(&mut w, &outcome, &hive_role, "Noted from Home", touching(&[RUNNER]));
    w.ok(World::agent(&home), to_hive(&homes, "the member wants it by Friday"));
    let approved = probe(&mut w, &outcome, &docs, "Reviewed", touching(&[RUNNER]));
    let reviewer = w.thread_in(&project, &docs, "Its reviewer");
    claim(&mut w, &reviewer, &approved);
    w.ok(World::agent(&reviewer), to_hive(&approved, "Approved: ready to merge"));
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);

    let (digest, text) = w.store.check_in_digest(&project, w.now + EVENT_COALESCE_MS, None, Some(&pill_record::ReadGate::open())).unwrap();
    let says = |item: &ItemId| {
        let row = digest.ready.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not ready in {text}"));
        (row.actionable(), row.conflict.clone(), row.worker_conflict.clone())
    };
    let runner = by_thread(&writer, RUNNER);
    assert_eq!(says(&homes), (false, Some(runner.clone()), None), "{text}");
    assert_eq!(says(&approved), (true, None, Some(runner)), "{text}");
    assert_eq!((digest.ready_actionable_count, digest.ready_conflicted_count), (1, 1), "a writer's wait is no conflict: {text}");

    let results = dispatch(&mut w, &project, &[&homes], &workhorse);
    assert_eq!(results[0].code.as_deref(), Some("path_overlap"), "as the digest says: {results:?}");
}

/// Whoever did the work hands it back as the project's own, wherever its
/// thread is: one of Home's that picked the item up and hands on the claim
/// it held, and a helper outside projects at work under a thread in this
/// one. The same thread of Home's noting an item it held no claim on is an
/// outsider still.
#[test]
fn work_done_from_outside_the_project_is_handed_back_as_its_own() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [docs, hive_role] })).unwrap();
    let to_hive = |item: &ItemId, note: &str| {
        command("item.hold", json!({ "item": item, "holder": { "kind": "agent", "role": hive_role }, "note": note }))
    };
    let anyones = |w: &mut World, title: &str| {
        let mut file = item_under(&outcome, title);
        file.holder = Some(Holder::Agent { role: None });
        file.auto_dispatch = Some(false);
        file.touches = vec![RUNNER.to_owned()];
        w.file(w.member(), file).0
    };
    let done = "Step 1 done, needs a review";
    let home: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "At Home"))));
    let picked_up = anyones(&mut w, "Done from Home");
    claim(&mut w, &home, &picked_up);
    w.ok(World::agent(&home), to_hive(&picked_up, done));
    let noted = anyones(&mut w, "Noted from Home");
    w.ok(World::agent(&home), to_hive(&noted, "the member wants it by Friday"));

    let lead = w.thread_in(&project, &workhorse, "The lead");
    let mut create = new_thread(None, "A helper outside projects");
    create.parent = Some(ThreadParent { thread: lead, parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_eq!(thread_row(&w, &helper).project, None, "the premise");
    let helped = anyones(&mut w, "Done by a helper");
    w.ok(World::agent(&helper), to_hive(&helped, done));

    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);
    let (digest, text) = w.store.check_in_digest(&project, w.now + EVENT_COALESCE_MS, None, Some(&pill_record::ReadGate::open())).unwrap();
    let says = |item: &ItemId| {
        let row = digest.ready.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not ready in {text}"));
        (row.actionable(), row.conflict.clone(), row.worker_conflict.clone())
    };
    let runner = by_thread(&writer, RUNNER);
    assert_eq!(says(&picked_up), (true, None, Some(runner.clone())), "the claim it handed on was its own: {text}");
    assert_eq!(says(&helped), (true, None, Some(runner.clone())), "its work is the project's: {text}");
    assert_eq!(says(&noted), (false, Some(runner), None), "it did none of it: {text}");
}

/// P2-2: read-only holds down a helper chain; a policy exemption is the
/// thread's own role's, never taken by a helper it starts.
#[test]
fn a_helper_takes_read_only_from_its_parent_but_never_a_policy_exemption() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let lead = w.thread_in(&project, &docs, "Docs lead");
    focus(&mut w, &lead, &[RUNNER]);
    start(&mut w, &lead);
    let mut create = new_thread(Some(&project), "Docs lead's helper");
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_ne!(thread_row(&w, &helper).role.as_ref(), Some(&docs), "the premise: a writing role of its own");
    focus(&mut w, &helper, &[GATEWAY]);
    start(&mut w, &helper);
    let beside_lead = probe(&mut w, &outcome, &workhorse, "Beside the lead", touching(&[RUNNER]));
    let beside_helper = probe(&mut w, &outcome, &workhorse, "Beside the helper", touching(&[GATEWAY]));
    assert_eq!(conflict(&w, &project, &beside_lead), None, "the exempt role's own thread holds nothing back");
    assert_eq!(conflict(&w, &project, &beside_helper).as_deref(), Some(by_thread(&helper, GATEWAY).as_str()), "its helper may write: it still holds");
    // The same helper under a read-only parent holds nothing back
    // (`a_read_only_roles_threads_and_helpers_hold_nothing_back_by_paths`).
}

/// M4: the policy takes at most 64 roles; an item held for any role is
/// weighed as a writer's.
#[test]
fn the_policy_takes_at_most_64_roles_and_an_item_for_any_role_is_weighed() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let roles: Vec<RoleId> = (0..65)
        .map(|n| {
            let scope = Scope::Project { project: project.clone() };
            w.role(&format!("Role {n}"), |r| r.scope = scope)
        })
        .collect();
    let refused = set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": roles })).unwrap_err();
    invalid_saying(&refused, &["path_conflict_exempt_roles", "at most 64"]);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": roles[..64] })).unwrap();
    assert_eq!(exempt_roles(&w, &project).len(), 64);
    // Repeats past 64 are one role each: 64 distinct and a repeat pass.
    let mut repeated = roles[..64].to_vec();
    repeated.push(roles[0].clone());
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": repeated })).unwrap();
    assert_eq!(exempt_roles(&w, &project).len(), 64);

    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);
    let mut file = item_under(&outcome, "For any role");
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    file.touches = HUB_FILES.iter().map(|t| t.to_string()).collect();
    let (any, _) = w.file(w.member(), file);
    assert_eq!(conflict(&w, &project, &any).as_deref(), Some(by_thread(&writer, RUNNER).as_str()), "held for no role in particular: weighed");
}

/// M5: a removed role leaves every policy that exempted it: its project's,
/// or every project's for a workspace role.
#[test]
fn a_removed_role_leaves_every_policy_that_exempted_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let taxes = w.project("Taxes");
    let scope = Scope::Project { project: launch.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    let ops = w.role("Ops", |_| {});
    set_policy(&mut w, &launch, json!({ "path_conflict_exempt_roles": [docs, ops] })).unwrap();
    set_policy(&mut w, &taxes, json!({ "path_conflict_exempt_roles": [ops] })).unwrap();
    let removed = w.ok(w.member(), Command::RoleRemove(OnRole { role: docs.clone() }));
    assert_eq!(exempt_roles(&w, &launch), vec![ops.clone()]);
    let said = events_of(&removed.events, EventKind::ProjectCheckInPolicySet);
    assert_eq!(said.len(), 1, "the policy's change is said");
    assert_eq!(said[0].detail["changed"], json!(["path_conflict_exempt_roles"]));
    w.ok(w.member(), Command::RoleRemove(OnRole { role: ops.clone() }));
    assert!(exempt_roles(&w, &launch).is_empty());
    assert!(exempt_roles(&w, &taxes).is_empty(), "a workspace role leaves every project's");
}

/// M6: the hub's built-in jobs' roles start no project work: never exempt.
#[test]
fn a_built_in_role_is_never_exempted() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let job = w.store.all::<Role>().unwrap().into_iter().find(|r| r.built_in.is_some()).expect("the workspace has its system roles").id;
    let refused = set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [job] })).unwrap_err();
    invalid_saying(&refused, &["path_conflict_exempt_roles", "built-in", job.as_str()]);
    assert!(exempt_roles(&w, &project).is_empty());
}

// --------------------------------------- (8) Step 4b fix round (#18995)

/// A helper under `parent`: the member's (a writing role of its own), or,
/// in `role`, started by `parent` itself.
fn helper_under(w: &mut World, project: &ProjectId, parent: &ThreadId, role: Option<&RoleId>, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let made_by = match role {
        Some(role) => {
            create.role = Some(role.clone());
            World::agent(parent)
        }
        None => w.member(),
    };
    let helper: ThreadId = made(&w.ok(made_by, Command::ThreadCreate(create)));
    let row = thread_row(w, &helper);
    match role {
        Some(role) => assert_eq!(row.role.as_ref(), Some(role), "the premise: in {role}"),
        None => assert!(row.role.is_some(), "the premise: a role of its own"),
    }
    assert_ne!(row.state, ThreadState::Archived);
    helper
}

/// A policy-exempt lead holding an item that touches [`RUNNER`].
fn exempt_lead_claiming_the_runner() -> (World, ProjectId, OutcomeId, RoleId, RoleId, ThreadId) {
    exempt_lead_claiming_the_runner_in(World::new())
}

/// [`exempt_lead_claiming_the_runner`], in the world given.
fn exempt_lead_claiming_the_runner_in(w: World) -> (World, ProjectId, OutcomeId, RoleId, RoleId, ThreadId) {
    let (mut w, project, outcome, workhorse, docs) = with_docs_in(w);
    let lead = w.thread_in(&project, &docs, "Docs lead");
    let runner = probe(&mut w, &outcome, &docs, "Document the runner", touching(&[RUNNER]));
    claim(&mut w, &lead, &runner);
    (w, project, outcome, workhorse, docs, lead)
}

/// `thread` idle between turns: warm or asleep, holding no background
/// work, and no turn waiting for it (nothing queued but what a failed turn
/// put back).
fn idle(w: &World, thread: &ThreadId) {
    let row = thread_row(w, thread);
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: idle between turns, not {:?}", row.state);
    assert!(!row.holds_work, "the premise: no background work held");
    assert!(row.queued.iter().all(|m| m.id.starts_with(FAILED)), "the premise: no turn waiting: {:?}", row.queued);
}

/// `thread`'s running turn ends well, nothing left for it to take: idle.
fn finish(w: &mut World, thread: &ThreadId) {
    let row = thread_row(w, thread);
    assert_eq!(row.state, ThreadState::Running, "the premise: a turn to end");
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: row.turn, how: HowEnded::Completed, reason: None })).unwrap();
    idle(w, thread);
    assert_ne!(thread_row(w, thread).state, ThreadState::Archived, "the premise: not archived");
}

/// The member writes to `thread`: a message waiting for a turn to take it.
fn told(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = thread_row(w, thread);
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: still between turns, not {:?}", row.state);
    assert!(row.queued.iter().any(|m| !m.id.starts_with(FAILED)), "the premise: a message waiting: {:?}", row.queued);
}

/// Whether `thread`'s harness holds background work, as its node says.
fn holds_work(w: &mut World, thread: &ThreadId, holds: bool) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: holds, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    assert_eq!(thread_row(w, thread).holds_work, holds, "the premise: background work held or not");
}

/// `thread` put in `state` as the record keeps it, nothing else changed.
fn put_state(path: &PathBuf, w: &World, thread: &ThreadId, state: &str, is: ThreadState) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let written = raw.execute("UPDATE r_thread SET state = ?1, body = json_set(body, '$.state', ?1) WHERE id = ?2", [state, thread.as_str()]).unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(thread_row(w, thread).state, is, "the premise: {state}");
}

/// `thread` raises a blocking ask: it takes no turn until it is answered.
/// The ask.
fn blocking_ask(w: &mut World, thread: &ThreadId) -> AskId {
    w.ok(
        World::agent(thread),
        command(
            "ask.raise",
            json!({
                "title": "Which branch to document",
                "context": "The runner's docs can follow either branch and the choice decides which ships first.",
                "blocking": true,
                "parts": [{ "kind": "choice", "question": "Which?", "options": [
                    { "id": "a", "label": "A", "consequence": "Documents A." },
                    { "id": "b", "label": "B", "consequence": "Documents B." }
                ] }]
            }),
        ),
    );
    let ask = w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.thread.as_ref() == Some(thread) && ask.state == AskState::Open && ask.blocking);
    ask.expect("the premise: its own blocking ask open").id
}

/// `thread`'s turn taken (or the one the hub already started for it, as
/// for a helper's answer) and ended well, everything waiting in its queue
/// taken by it: idle after.
fn turn_done(w: &mut World, thread: &ThreadId) {
    if thread_row(w, thread).state != ThreadState::Running {
        let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert_eq!(wanted.output, Output::Started, "{:?}", wanted.output);
    }
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    finish(w, thread);
}

/// The workspace's sandbox for heavy jobs.
fn heavy_provider(w: &mut World) {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }),
    );
}

/// `thread` starts a job in a sandbox, its end told to it: queued.
fn job_of(w: &mut World, thread: &ThreadId) -> JobId {
    let start = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let job: JobId = made(&w.ok(World::agent(thread), start));
    let state = w.store.find::<Job>(job.as_str()).unwrap().unwrap().state;
    assert!(matches!(state, JobState::Queued | JobState::Running), "the premise: the job under way, {state:?}");
    job
}

/// P2-A 1, 4 (#42904): a policy-exempt lead's claims stay weighed while a
/// writing helper is at work under it, however deep: running, queued, or
/// idle between turns holding background work or with a turn waiting for
/// it (not held behind a blocking ask of its own). One idle, its turn done
/// and nothing waiting, holds nothing, and is still looked under.
#[test]
fn a_policy_exempt_leads_claims_hold_while_a_writing_helper_works_under_it() {
    // The lead's claim (or one claimed beside it) holds the runner, named
    // by the item, never by its claim thread.
    let held = |item: &ItemId| by_item(item, RUNNER);
    let (mut w, project, outcome, workhorse, docs, lead) = exempt_lead_claiming_the_runner();
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: an exempt lead alone holds nothing back");
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    assert_ne!(thread_row(&w, &writer).role.as_ref(), Some(&docs));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "an idle writing helper writes nothing now");
    start(&mut w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "its writing helper at work on what it claimed");
    assert!(!hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub starts nothing beside a helper at work");

    // Two links down, through an idle exempt helper.
    let (mut w, project, outcome, workhorse, docs, lead) = exempt_lead_claiming_the_runner();
    let middle = helper_under(&mut w, &project, &lead, Some(&docs), "An exempt helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: an exempt helper writes nothing");
    let below = helper_under(&mut w, &project, &middle, None, "A writing helper, two down");
    idle(&w, &below);
    assert_eq!(conflict(&w, &project, &beside), None, "an idle writer two links down writes nothing now");
    start(&mut w, &below);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a writer at work two links down still works under it");

    // Two links down, through an idle writing helper: looked under.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let resting = helper_under(&mut w, &project, &lead, None, "An idle writing helper");
    let below = helper_under(&mut w, &project, &resting, None, "A writing helper under it");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: both idle, nothing written");
    start(&mut w, &below);
    idle(&w, &resting);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a writer at work under an idle one still holds the lead's claim");

    // Queued, and idle with background work held or a turn waiting.
    let (w, path) = file_world("active-writing-helper");
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner_in(w);
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: idle, nothing written");
    put_state(&path, &w, &writer, "queued", ThreadState::Queued);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a queued writing helper is at work");
    for (state, is) in [("warm", ThreadState::Warm), ("asleep", ThreadState::Asleep)] {
        put_state(&path, &w, &writer, state, is);
        idle(&w, &writer);
        assert_eq!(conflict(&w, &project, &beside), None, "{state}, its turn done: nothing written");
        holds_work(&mut w, &writer, true);
        assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "{state}, holding background work: at work");
        holds_work(&mut w, &writer, false);
        assert_eq!(conflict(&w, &project, &beside), None, "{state}, its background work done: nothing written");
        told(&mut w, &writer, "Document the runner's lease");
        assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "{state}, a turn waiting for it: at work");
        for message in thread_row(&w, &writer).queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: writer.clone(), message: message.id }));
        }
        assert_eq!(thread_row(&w, &writer).state, is, "the premise: still {state}");
        idle(&w, &writer);
        assert_eq!(conflict(&w, &project, &beside), None, "{state}, nothing waiting again: nothing written");
    }
}

/// P2-A 2 (#42904): once its writing helper's turn is done with nothing
/// to bring it back (idle, not archived), or it is archived, parked, or
/// holds only a message a failed turn put back, or when the helper is
/// exempt itself, the lead's claims hold nothing back by paths again; its
/// lanes and named overlaps still hold.
#[test]
fn a_policy_exempt_leads_claims_hold_nothing_back_once_its_helpers_write_nothing() {
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    start(&mut w, &writer);
    assert!(conflict(&w, &project, &beside).is_some(), "the premise: held while it writes");
    finish(&mut w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "its turn done, an idle helper writes nothing");
    assert!(hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub starts it too");

    // Archived.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    start(&mut w, &writer);
    assert!(conflict(&w, &project, &beside).is_some(), "the premise: held while it writes");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: writer.clone() }));
    assert_eq!(thread_row(&w, &writer).state, ThreadState::Archived);
    assert_eq!(conflict(&w, &project, &beside), None, "an archived helper writes nothing");
    assert!(hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub starts it too");

    // Only a message a failed turn put back.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    told(&mut w, &writer, "Document the runner");
    assert!(conflict(&w, &project, &beside).is_some(), "the premise: held while a turn waits for it");
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: writer.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(wanted.output, Output::Started, "{:?}", wanted.output);
    for message in thread_row(&w, &writer).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: writer.clone(), message: message.id })).unwrap();
    }
    let turn = thread_row(&w, &writer).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: writer.clone(), turn, how: HowEnded::Failed, reason: Some("the harness refused".into()) })).unwrap();
    // The runner puts the message its failed turn took back at the head.
    let member = w.member();
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(writer.clone(), "Document the runner".into(), member, Vec::new(), None) })).unwrap();
    idle(&w, &writer);
    assert!(!thread_row(&w, &writer).queued.is_empty(), "the premise: its message put back after the failed turn");
    assert_eq!(conflict(&w, &project, &beside), None, "a message put back after a failed turn starts no turn of itself");

    // Parked, even holding a turn's message.
    let (w, path) = file_world("parked-writing-helper");
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner_in(w);
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    told(&mut w, &writer, "Document the runner");
    assert!(conflict(&w, &project, &beside).is_some(), "the premise: held while a turn waits for it");
    put_state(&path, &w, &writer, "parked", ThreadState::Parked);
    assert_eq!(conflict(&w, &project, &beside), None, "a parked helper writes nothing");

    // An exempt helper.
    let (mut w, project, outcome, workhorse, docs, lead) = exempt_lead_claiming_the_runner();
    let helper = helper_under(&mut w, &project, &lead, Some(&docs), "An exempt helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    // At work: an idle one would hold nothing back whatever its role.
    start(&mut w, &helper);
    assert_eq!(conflict(&w, &project, &beside), None, "an exempt helper writes nothing");

    // Its lanes and named overlaps still hold, its writing helper idle.
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_decider(Box::new(Queues)));
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_at_once(&mut w, &docs, 8);
    set_policy(&mut w, &project, json!({ "lane_limits": { "hot": 1 }, "path_conflict_exempt_roles": [docs] })).unwrap();
    let mut file = item_under(&outcome, "Names the docs item");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.things = vec![about("tracker.example/issue/9")];
    let (named, _) = w.file(w.member(), file);
    let mut file = item_under(&outcome, "Document the runner");
    file.holder = Some(Holder::Agent { role: Some(docs.clone()) });
    file.auto_dispatch = Some(false);
    file.touches = vec![RUNNER.into()];
    file.lanes = vec!["hot".into()];
    file.things = vec![about("tracker.example/issue/9")];
    let (runner, _) = w.file(w.member(), file);
    assert!(w.item(&runner).overlaps.iter().any(|o| o.other == named), "the premise: a decided overlap");
    let lead = w.thread_in(&project, &docs, "Docs lead");
    claim(&mut w, &lead, &runner);
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    start(&mut w, &writer);
    finish(&mut w, &writer);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    let in_lane = probe(&mut w, &outcome, &workhorse, "In the hot lane", Probe { lanes: &["hot"], ..Probe::default() });
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: its helper idle, its paths hold nothing back");
    assert_eq!(conflict(&w, &project, &named).as_deref(), Some(format!("overlaps claimed `{runner}`").as_str()), "a named overlap still holds");
    assert_eq!(conflict(&w, &project, &in_lane).as_deref(), Some("lane `hot` full 1/1"), "its lane still counts it");
}

/// Step 4 (#42904 P1-1, P2-1): a writing helper idle between turns that
/// something under way will bring back by itself still holds the lead's
/// claim, and the hub starts nothing beside it: a job of its own (and the
/// turn its end brings), a wait on its own helper, a pending wake, a
/// blocking ask of its own, or a message folded back (one put back after
/// a failed turn aside). Each gone, the claim holds nothing back again.
#[test]
fn a_writing_helper_something_under_way_brings_back_holds_the_leads_claim() {
    // The lead's claim (or one claimed beside it) holds the runner, named
    // by the item, never by its claim thread.
    let held = |item: &ItemId| by_item(item, RUNNER);

    // A job of its own, started in its turn, as the job rule says.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    heavy_provider(&mut w);
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    start(&mut w, &writer);
    let job = job_of(&mut w, &writer);
    finish(&mut w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "its job under way brings it back: at work");
    let (held_back, started) = hub_filed(&mut w, &outcome, &workhorse, RUNNER);
    assert!(!started, "the hub starts nothing beside a helper whose job runs");
    w.hub(Command::HubJobState(JobStateSet { job, state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    let row = thread_row(&w, &writer);
    assert!(row.queued.iter().any(|m| !m.id.starts_with(FAILED)), "the premise: its job's end waits for a turn: {:?}", row.queued);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "its job's end waiting for a turn: at work");
    assert!(w.item(&held_back).claim.is_none(), "still held back while its job's end waits");
    turn_done(&mut w, &writer);
    // Released at that turn's end: the hub starts what it held back there
    // and then. That worker's claim touches the same leaf as the lead's,
    // so close it: `beside` then meets nothing, the lead's claim included.
    let worker = w.item(&held_back).claim.expect("the job's end taken, its turn done: the hub starts what it held back").thread;
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&held_back).as_str()), "the premise: beside meets the worker's claim");
    w.ok(World::agent(&worker), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: held_back.clone(), proof: ProofOf::Manual { note: "done".into() }, version: None, epoch: None, result: None, tags: Vec::new() }));
    assert_eq!(conflict(&w, &project, &beside), None, "the lead's claim holds nothing back");

    // A wait on its own helper, one that only reads.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let scope = Scope::Project { project: project.clone() };
    let reviewer = w.role("Reviewer", |r| {
        r.scope = scope;
        r.reads_only = true;
    });
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let reading = helper_under(&mut w, &project, &writer, Some(&reviewer), "Its reading helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: both idle, nothing written");
    w.ok(World::agent(&writer), Command::ThreadSend(ThreadText { thread: reading.clone(), text: "Review the runner".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = thread_row(&w, &writer);
    assert!(row.waits_on_helpers.contains(&reading), "the premise: it waits on its helper: {:?}", row.waits_on_helpers);
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep) && row.queued.is_empty() && !row.holds_work, "the premise: otherwise idle");
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "waiting on its helper, it comes back by itself: at work");
    turn_done(&mut w, &reading);
    // Its helper's answer wakes it at once (`resume_parent`): a turn for it,
    // started, its wait on that helper over.
    let back = thread_row(&w, &writer);
    assert_eq!(back.state, ThreadState::Running, "its helper's answer starts its turn: {:?}, queued {:?}", back.state, back.queued);
    assert!(back.waits_on_helpers.is_empty(), "the premise: its wait on that helper over: {:?}", back.waits_on_helpers);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "its helper's answer runs: at work");
    turn_done(&mut w, &writer);
    let row = thread_row(&w, &writer);
    assert!(row.waits_on_helpers.is_empty() && !row.helper_wait_indefinite, "the premise: its wait over: {:?}", row.waits_on_helpers);
    assert_eq!(conflict(&w, &project, &beside), None, "its wait over, its turn done: nothing written");

    // A pending wake.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    idle(&w, &writer);
    let wake: WakeId = made(&w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: writer.clone() }, due_at: Some(w.now + 6 * HOUR), event: None })));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a wake will bring it back: at work");
    w.ok(w.member(), Command::WakeCancel(OnWake { wake }));
    assert_eq!(conflict(&w, &project, &beside), None, "its wake cancelled: nothing written");

    // A blocking ask of its own (P2-1): it writes again once answered.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    let ask = blocking_ask(&mut w, &writer);
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "blocked on its own ask, it writes again once answered: at work");
    assert!(!hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub starts nothing beside it");
    w.ok(World::agent(&writer), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
    assert_ne!(w.ask(&ask).state, AskState::Open, "the premise: withdrawn");
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "its ask withdrawn, nothing else under way: nothing written");

    // A message folded back counts; one put back after a failed turn not.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    let member = w.member();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(writer.clone(), "Also the lease".into(), member.clone(), Vec::new(), None))).unwrap();
    let queued = thread_row(&w, &writer).queued;
    assert!(queued.len() == 1 && queued[0].id.starts_with(FOLDED), "the premise: folded back: {queued:?}");
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a message folded back waits for a turn: at work");
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: writer.clone(), message: queued[0].id.clone() }));
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: nothing waiting again");
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(writer.clone(), "Also the lease".into(), member, Vec::new(), None) })).unwrap();
    let queued = thread_row(&w, &writer).queued;
    assert!(queued.len() == 1 && queued[0].id.starts_with(FAILED), "the premise: put back after a failed turn: {queued:?}");
    assert_eq!(conflict(&w, &project, &beside), None, "a message put back after a failed turn starts no turn of itself");
}

/// The board command's row: the schedule or watch it made.
fn board_row<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Board { board } => board.row.as_deref().expect("a row made").parse().expect("the id is of the kind asked for"),
        other => panic!("not a board result: {other:?}"),
    }
}

/// The hub starts nothing beside the lead's claim: an item it would start
/// itself, touching [`RUNNER`], is left unclaimed; dropped after, so it
/// starts nothing once the claim is free again either.
fn starts_nothing_beside(w: &mut World, outcome: &OutcomeId, workhorse: &RoleId, why: &str) {
    let (item, started) = hub_filed(w, outcome, workhorse, RUNNER);
    assert!(!started, "the hub starts nothing beside it: {why}");
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item, note: "Only a probe".into() }));
}

/// `#45746` (#42904 Review 2 P2-A, M2): an otherwise idle writing helper
/// still holds the lead's claim, and the hub starts nothing beside it,
/// while what will wake it by itself to write again is under way: a live
/// board schedule of its own, a board watch of its own (on any project's
/// board, kept by a helper moved Home too), a question of its own open at
/// a peer, a wait on a peer's answer, or a wait on its helpers with no
/// end. Each gone, the claim holds nothing back again.
#[test]
fn a_writing_helper_a_schedule_watch_or_wait_brings_back_holds_the_leads_claim() {
    // The lead's claim (or one claimed beside it) holds the runner, named
    // by the item, never by its claim thread.
    let held = |item: &ItemId| by_item(item, RUNNER);

    // A live board schedule of its own: each send wakes it.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: idle, nothing written");
    let schedule: BoardScheduleId = board_row(&w.ok(
        World::agent(&writer),
        Command::BoardSchedule(BoardScheduleArgs { channel: Some("dev/hub".into()), body: "Check the runner docs".into(), in_secs: Some(30 * 24 * 3600), ..BoardScheduleArgs::default() }),
    ));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a live schedule of its own will wake it: at work");
    starts_nothing_beside(&mut w, &outcome, &workhorse, "its schedule is live");
    w.ok(World::agent(&writer), Command::BoardScheduleCancel(OnBoardSchedule { schedule }));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "its schedule cancelled, nothing else under way: nothing written");

    // A board watch of its own: a match wakes it.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: idle, nothing written");
    let watch: BoardWatchId = board_row(&w.ok(World::agent(&writer), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() })));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a watch of its own will wake it: at work");
    starts_nothing_beside(&mut w, &outcome, &workhorse, "its watch is active");
    w.ok(World::agent(&writer), Command::BoardUnwatch(OnBoardWatch { watch }));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "its watch removed, nothing else under way: nothing written");

    // A writing helper moved Home, keeping the watch it set on the
    // project's board: found by its thread, never by a project, so it
    // still holds the lead's claim. (Only the owner's own threads outside
    // projects may set a watch on a project's board from Home.)
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    let watch: BoardWatchId = board_row(&w.ok(World::agent(&writer), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() })));
    move_thread(&mut w, &writer, None, &lead);
    let kept = w.store.find::<pill_proto::board::BoardWatch>(watch.as_str()).unwrap().expect("the premise: its watch kept through the move");
    assert!(kept.thread == writer && kept.project == project, "the premise: a Home helper's watch on the project's board: {kept:?}");
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a Home helper's watch on the project's board will wake it: at work");
    w.ok(w.member(), Command::BoardUnwatch(OnBoardWatch { watch }));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "its watch removed: nothing written");

    // A question of its own still open at a peer: asked in its turn, the
    // turn ended before the answer came; the answer brings it back.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let peer = w.thread_in(&project, &workhorse, "A peer");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    start(&mut w, &writer);
    assert_eq!(thread_row(&w, &writer).state, ThreadState::Running, "the premise: its turn runs");
    let asked = w.ok(World::agent(&writer), Command::ThreadAskPeer(ThreadAskPeer { thread: peer.clone(), text: "Which lease does the runner keep?".into(), blocking: true, wait: None }));
    let question = match &asked.output {
        Output::PeerAsked { question } => question.clone(),
        other => panic!("not asked: {other:?}"),
    };
    assert!(thread_row(&w, &writer).waiting_on.as_ref().is_some_and(|wait| wait.question == question), "the premise: its turn waits on the answer");
    finish(&mut w, &writer);
    assert!(thread_row(&w, &writer).waiting_on.is_none(), "the premise: its turn's end let the wait go");
    assert!(thread_row(&w, &peer).peer_questions.iter().any(|q| q.id == question && q.from == writer), "the premise: its question still open at the peer");
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "a question of its own open at a peer, its answer brings it back: at work");
    starts_nothing_beside(&mut w, &outcome, &workhorse, "its question is open at a peer");
    w.ok(World::agent(&peer), Command::ThreadAnswerPeer(ThreadAnswerPeer { question: question.clone(), text: "The six-hour one.".into() }));
    assert!(thread_row(&w, &peer).peer_questions.iter().all(|q| q.id != question), "the premise: answered, the question is closed");
    let back = thread_row(&w, &writer);
    assert!(back.state == ThreadState::Running || back.queued.iter().any(|m| !m.id.starts_with(FAILED)), "the premise: the answer brings it back: {:?}, queued {:?}", back.state, back.queued);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "the answer waits for its turn or runs: at work");
    turn_done(&mut w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "answered, its turn done: nothing written");

    // A wait on a peer kept between turns. A turn's end lets its wait go,
    // so this is a record from before (a turn end the hub lost), written
    // so with no question open anywhere: the wait alone holds the claim.
    let (w, path) = file_world("peer-waiting-writing-helper");
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner_in(w);
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let peer = w.thread_in(&project, &workhorse, "A peer");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: idle, nothing written");
    let kept = PeerWait { question: "01JD0000000000000000000000".into(), thread: peer.clone(), until: w.now + 6 * HOUR };
    let wait_on = |raw: &rusqlite::Connection, wait: Option<&PeerWait>| {
        let written = match wait {
            Some(wait) => raw.execute("UPDATE r_thread SET body = json_set(body, '$.waiting_on', json(?1)) WHERE id = ?2", [serde_json::to_string(wait).unwrap().as_str(), writer.as_str()]),
            None => raw.execute("UPDATE r_thread SET body = json_remove(body, '$.waiting_on') WHERE id = ?1", [writer.as_str()]),
        };
        assert_eq!(written.unwrap(), 1);
    };
    let raw = rusqlite::Connection::open(&path).unwrap();
    wait_on(&raw, Some(&kept));
    assert!(thread_row(&w, &writer).waiting_on.is_some(), "the premise: it waits on a peer between turns");
    assert!(thread_row(&w, &peer).peer_questions.is_empty(), "the premise: no question open at the peer");
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "waiting on a peer, it comes back by itself: at work");
    wait_on(&raw, None);
    drop(raw);
    assert!(thread_row(&w, &writer).waiting_on.is_none(), "the premise: its wait gone");
    assert_eq!(conflict(&w, &project, &beside), None, "its wait gone: nothing written");

    // A wait on its helpers with no end: parked on them until cleared.
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "the premise: idle, nothing written");
    w.ok(World::agent(&writer), command("thread.wait_helpers", json!({ "indefinite": true })));
    let row = thread_row(&w, &writer);
    assert!(row.waits_on_helpers.is_empty() && row.helper_wait_indefinite, "the premise: a wait with no end, on no helper yet: {:?}", row.waits_on_helpers);
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(held(&claim_of(&w, &lead)).as_str()), "waiting on its helpers with no end: at work");
    starts_nothing_beside(&mut w, &outcome, &workhorse, "it waits on its helpers with no end");
    w.ok(World::agent(&writer), command("thread.wait_helpers", json!({ "clear": true })));
    let row = thread_row(&w, &writer);
    assert!(row.waits_on_helpers.is_empty() && !row.helper_wait_indefinite, "the premise: its wait cleared");
    idle(&w, &writer);
    assert_eq!(conflict(&w, &project, &beside), None, "its wait cleared, nothing else under way: nothing written");
}

/// P2-A 3: a claimed item is weighed by the thread holding it: one held
/// for an exempt role but claimed by a writer still holds work back.
#[test]
fn a_claim_is_weighed_by_its_thread_never_the_role_it_is_held_for() {
    let (mut w, path) = file_world("claim-thread-decides");
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [docs] })).unwrap();
    let item = probe(&mut w, &outcome, &workhorse, "Rework the runner", touching(&[RUNNER]));
    let writer = w.thread_in(&project, &workhorse, "Runner");
    claim(&mut w, &writer, &item);
    // Held for docs since, as an older record or a hand-over may leave it.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let written = raw
        .execute("UPDATE r_item SET holder_ref = ?1, body = json_set(body, '$.holder.role', ?1) WHERE id = ?2", [docs.as_str(), item.as_str()])
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(w.item(&item).holder, Holder::Agent { role: Some(docs.clone()) }, "the premise: held for an exempt role");
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(writer.clone()), "the premise: claimed by a writer");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the writer's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(by_item(&item, RUNNER).as_str()), "the writer holding it decides");
}

// --------------------------------------- (9) Step 4c fix round (#19258)

/// `project` put behind a sealed wall, with a place of its own to run on
/// (and one for open work beside it).
fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }));
    let place = w.place("The vault machine", 16);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![vault] }, ..Reach::nowhere() }),
            force: true,
            inherit: false,
        }),
    );
    w.place("The office machine", 16);
}

/// The member moves `thread` to `project` (or Home), its helper link kept.
fn move_thread(w: &mut World, thread: &ThreadId, project: Option<&ProjectId>, parent: &ThreadId) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() }));
    let row = thread_row(w, thread);
    assert_eq!(row.project.as_ref(), project, "the premise: moved");
    assert_eq!(row.parent.as_ref().map(|p| (&p.thread, p.parent_as)), Some((parent, ParentAs::Helper)), "the premise: still its helper");
    assert_ne!(row.state, ThreadState::Archived, "the premise: not archived");
}

/// Minor 1: a writing helper behind a sealed wall, under a seen exempt
/// lead, says nothing: the lead's claim stays exempt.
#[test]
fn a_writing_helper_behind_a_sealed_wall_never_holds_the_leads_claim() {
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let sealed = w.project("Client A");
    seal(&mut w, &sealed);
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    holds_work(&mut w, &writer, true);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert!(conflict(&w, &project, &beside).is_some(), "the premise: held while a seen helper writes");
    move_thread(&mut w, &writer, Some(&sealed), &lead);
    assert!(thread_row(&w, &writer).holds_work, "the premise: still at work behind the wall");
    assert_eq!(conflict(&w, &project, &beside), None, "a helper behind a sealed wall is not seen");
}

/// Minor 2: a writing helper moved Home, still seen, keeps the lead's
/// claim weighed: helpers are found in any project or none.
#[test]
fn a_writing_helper_at_home_still_holds_the_leads_claim() {
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let writer = helper_under(&mut w, &project, &lead, None, "A writing helper");
    holds_work(&mut w, &writer, true);
    move_thread(&mut w, &writer, None, &lead);
    assert!(thread_row(&w, &writer).holds_work, "the premise: still at work at Home");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(by_item(&claim_of(&w, &lead), RUNNER).as_str()), "a Home helper writes under it too");
}

/// Read-only pruning: below a read-only helper every helper only reads,
/// so the lead's claim stays exempt.
#[test]
fn helpers_below_a_read_only_helper_never_hold_the_leads_claim() {
    let (mut w, project, outcome, workhorse, _, lead) = exempt_lead_claiming_the_runner();
    let scope = Scope::Project { project: project.clone() };
    let reviewer = w.role("Reviewer", |r| {
        r.scope = scope;
        r.reads_only = true;
    });
    let reading = helper_under(&mut w, &project, &lead, Some(&reviewer), "A reading helper");
    let below = helper_under(&mut w, &project, &reading, None, "A helper below it");
    assert_ne!(thread_row(&w, &below).role.as_ref(), Some(&reviewer), "the premise: a role of its own, reading only through its parent");
    start(&mut w, &below);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the lead's claim", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "below a read-only helper nothing writes");
}

// ------------------- (10) a finished thread's paths and who holds a path (#33783)

/// `thread` says it finished, with `paths` (the same fields it registered).
fn say_finished(w: &mut World, thread: &ThreadId, paths: &[&str]) {
    let mut command = register(thread, paths);
    if let Command::ThreadRegister(a) = &mut command {
        a.reason = Some(RegReason::Finish);
    }
    w.ok(World::agent(thread), command);
    assert_eq!(latest_reason(w, thread), Some(RegReason::Finish), "the premise: finished");
}

fn latest_reason(w: &World, thread: &ThreadId) -> Option<RegReason> {
    w.store.registration_summary(thread).unwrap().latest_reason
}

/// The threads `threads_index` finds by `paths`, as the member asks.
fn found_by_paths(w: &World, paths: &[&str]) -> Vec<ThreadId> {
    let args: ThreadsIndexArgs = serde_json::from_value(json!({ "paths": paths, "all_projects": true, "status": "all" })).unwrap();
    w.store.threads_index(&w.member(), &args, w.now).unwrap().threads.into_iter().map(|t| t.thread).collect()
}

/// A project whose workhorse `writer` registered [`RUNNER`], said it
/// finished, then was woken again (running or queued) and, idle in
/// between, claimed an item of no scope of its own.
fn finished_then_woken() -> (World, ProjectId, OutcomeId, RoleId, ThreadId) {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    say_finished(&mut w, &writer, &[RUNNER]);
    let next = probe(&mut w, &outcome, &workhorse, "Next, no paths of its own", Probe::default());
    claim(&mut w, &writer, &next);
    start(&mut w, &writer);
    assert_eq!(reg(&w, &writer).focus_paths, [RUNNER], "the premise: its paths kept");
    (w, project, outcome, workhorse, writer)
}

/// A thread that said it finished holds nothing back by the paths it kept,
/// woken again or claiming: not in the digest, a dispatch or the hub's own
/// start. `threads_index` still finds it by them.
#[test]
fn a_finished_thread_woken_again_holds_nothing_back_by_its_kept_paths() {
    let (mut w, project, outcome, workhorse, writer) = finished_then_woken();
    assert_eq!(found_by_paths(&w, &[RUNNER]), vec![writer.clone()], "the index still finds it by its paths");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the finished runner", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "a finished thread's paths held it back");
    let results = dispatch(&mut w, &project, &[&beside], &workhorse);
    assert!(results[0].ok, "{results:?}");
    assert_eq!(latest_reason(&w, &writer), Some(RegReason::Finish));
    // The hub's own start, in a world of its own (the dispatch above
    // claimed the runner).
    let (mut w, _, outcome, workhorse, _) = finished_then_woken();
    assert!(hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub held work back beside a finished thread");
}

/// The hub's summary of a finished thread (`discussion_refresh`: no title,
/// its paths copied, `reason: update`) keeps it finished: its paths hold
/// nothing back after it.
#[test]
fn a_hub_summary_of_a_finished_thread_keeps_it_finished() {
    let (mut w, project, outcome, workhorse, writer) = finished_then_woken();
    let at = reg(&w, &writer).revision_count;
    let summary = Command::ThreadRegister(ThreadRegister {
        thread: Some(writer.clone()),
        title: String::new(),
        short_desc: "The hub's summary, kept current.".into(),
        focus_paths: None,
        lineage_note: None,
        reason: Some(RegReason::Update),
        expect_revision: Some(at),
    });
    let written = w.hub(summary).expect("the hub's summary");
    assert!(matches!(written.output, Output::Registered { changed: true, .. }), "{:?}", written.output);
    let now = reg(&w, &writer);
    assert_eq!((now.current_desc.as_str(), now.focus_paths.as_slice()), ("The hub's summary, kept current.", [RUNNER.to_owned()].as_slice()));
    assert_eq!(latest_reason(&w, &writer), Some(RegReason::Finish), "the summary reopened it");
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the summarised runner", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside), None, "a summary re-armed a finished thread's paths");
    assert!(hub_starts(&mut w, &outcome, &workhorse, RUNNER));
}

/// A finished thread registering again as under way with its paths given,
/// even with every field the same, is a revision of its own: its paths hold
/// work back again, named by the thread. With them left out, the same title
/// and description only confirm it: finished still, holding nothing back,
/// and told how to hold its paths again.
#[test]
fn a_finished_thread_registering_again_holds_work_back_named_by_it() {
    let (mut w, project, outcome, workhorse, writer) = finished_then_woken();
    let at = reg(&w, &writer).revision_count;
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the reopened runner", touching(HUB_FILES));
    for reason in [None, Some(RegReason::Update)] {
        let mut left_out = register(&writer, &[]);
        if let Command::ThreadRegister(a) = &mut left_out {
            a.focus_paths = None;
            a.reason = reason;
        }
        let said = w.ok(World::agent(&writer), left_out);
        assert_eq!(said.output, Output::Registered { thread: writer.clone(), seq: at, changed: false, note: Some("still finished: pass focus_paths to hold them again".into()) }, "{reason:?}: its paths left out");
        assert_eq!(latest_reason(&w, &writer), Some(RegReason::Finish), "{reason:?}");
        assert_eq!(conflict(&w, &project, &beside), None, "{reason:?}: a confirmation re-armed its paths");
    }
    let again = w.ok(World::agent(&writer), register(&writer, &[RUNNER]));
    assert_eq!(again.output, Output::Registered { thread: writer.clone(), seq: at + 1, changed: true, note: None }, "the same fields reopen it");
    assert_eq!(latest_reason(&w, &writer), Some(RegReason::Update));
    let words = by_thread(&writer, RUNNER);
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(words.as_str()));
    let results = dispatch(&mut w, &project, &[&beside], &workhorse);
    assert_eq!((results[0].code.as_deref(), results[0].error.as_deref()), (Some("path_overlap"), Some(words.as_str())), "{results:?}");
    assert!(!hub_starts(&mut w, &outcome, &workhorse, RUNNER), "the hub started work beside a reopened thread");
    // Said again, it is only a confirmation.
    let confirmed = w.ok(World::agent(&writer), register(&writer, &[RUNNER]));
    assert_eq!(confirmed.output, Output::Registered { thread: writer.clone(), seq: at + 1, changed: false, note: None });
}

/// A claimed item's scope is named by the item, never its claim thread:
/// one the project's work sees, or one across a sealed wall it never
/// names.
#[test]
fn a_claimed_items_scope_is_named_by_the_item_never_its_claim_thread() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    // Held for no role in particular, claimed by a workspace role's
    // thread, so the member may move it out later.
    let mut file = item_under(&outcome, "Rework the runner");
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    file.touches = vec![RUNNER.into()];
    let (item, _) = w.file(w.member(), file);
    let mover = w.role("Mover", |_| {});
    let worker = w.thread_in(&project, &mover, "Runner");
    claim(&mut w, &worker, &item);
    // Its thread registered the same path: the claimed item is weighed
    // first, and named.
    focus(&mut w, &worker, &[RUNNER]);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the claimed runner", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(by_item(&item, RUNNER).as_str()));

    // Its claim thread moved behind a sealed wall: ungoverned, it is never
    // named, while the item still holds by its own scope.
    let sealed = w.project("Client A");
    seal(&mut w, &sealed);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: worker.clone(), project: Some(sealed.clone()) }));
    assert_eq!(thread_row(&w, &worker).project.as_ref(), Some(&sealed), "the premise: moved behind the wall");
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(worker.clone()), "the premise: its claim kept");
    let said = conflict(&w, &project, &beside);
    assert_eq!(said.as_deref(), Some(by_item(&item, RUNNER).as_str()));
    let results = dispatch(&mut w, &project, &[&beside], &workhorse);
    assert_eq!(results[0].error.as_deref(), Some(by_item(&item, RUNNER).as_str()), "{results:?}");
    assert!(!serde_json::to_string(&results).unwrap().contains(worker.as_str()), "the claim thread across the wall was named: {results:?}");
}

/// What holds `item` back, read for a caller that sees only the threads
/// `sees` lets through (`project.check_in_state`), past the startup grace
/// as [`conflict`] reads it.
fn conflict_for(w: &World, project: &ProjectId, item: &ItemId, sees: &dyn Fn(&ThreadId) -> bool) -> Option<String> {
    let (digest, text) = w.store.check_in_digest(project, w.now + EVENT_COALESCE_MS, Some(sees), Some(&pill_record::ReadGate::open())).unwrap();
    digest.ready.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not ready in {text}")).conflict.clone()
}

/// Review 1 PoC A (#33783 Step 4, P2-1): the hourly check-in answered as
/// `registry::reminder` asks ("re-confirm it with the same fields",
/// `reason: hourly_refresh`, as `hub/tests/registry_nudge.rs` answers it)
/// by a finished thread woken again is only a confirmation: it stays
/// finished, and its kept paths hold nothing back.
#[test]
fn an_hourly_reconfirm_keeps_a_finished_thread_finished() {
    let (mut w, project, outcome, workhorse, writer) = finished_then_woken();
    let at = reg(&w, &writer).revision_count;
    let mut hourly = register(&writer, &[RUNNER]);
    if let Command::ThreadRegister(a) = &mut hourly {
        a.reason = Some(RegReason::HourlyRefresh);
    }
    let said = w.ok(World::agent(&writer), hourly).output;
    let latest = latest_reason(&w, &writer);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the re-confirmed runner", touching(HUB_FILES));
    let held = conflict(&w, &project, &beside);
    let results = dispatch(&mut w, &project, &[&beside], &workhorse);
    let report = format!("answer {said:?}; latest reason {latest:?}; digest conflict {held:?}; dispatch {:?}", results.first().map(|r| (r.ok, r.code.clone(), r.error.clone())));
    assert_eq!(said, Output::Registered { thread: writer.clone(), seq: at, changed: false, note: None }, "{report}");
    assert_eq!(latest, Some(RegReason::Finish), "{report}");
    assert_eq!(held, None, "{report}");
    assert!(results[0].ok, "{report}");
}

/// Review 1 PoC B (#33783 Step 4, P2-2): read for a caller that does not
/// see the thread whose focus paths hold a ready item back
/// (`project.check_in_state`'s `sees`), the item has no `conflict`
/// (`hub::Busy::seen_by`): that thread is never named. One that sees it is
/// told who.
#[test]
fn a_callers_digest_never_names_a_holder_thread_it_does_not_see() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    let writer = w.thread_in(&project, &workhorse, "Rework the runner");
    focus(&mut w, &writer, &[RUNNER]);
    start(&mut w, &writer);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the writer", touching(HUB_FILES));
    let not_writer = |thread: &ThreadId| thread != &writer;
    let said = conflict_for(&w, &project, &beside, &not_writer);
    assert_eq!(said, None, "told of a thread the caller does not see");
    let everyone = |_: &ThreadId| true;
    assert_eq!(conflict_for(&w, &project, &beside, &everyone).as_deref(), Some(by_thread(&writer, RUNNER).as_str()), "a caller that sees it is told who");
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(by_thread(&writer, RUNNER).as_str()), "the project's own read is told who");
}

/// P2-2's companion: read for a caller that does not see the thread that
/// owes a claimed item (`check_in::BehindSight::sees`), a ready item that
/// item's scope holds back has no `conflict`: that item is never named. One
/// that sees it is told which item.
#[test]
fn a_callers_digest_never_names_a_holder_item_it_does_not_see() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    set_at_once(&mut w, &workhorse, 8);
    // Owed by a thread of the project (under no outcome), claimed by a
    // worker that registered no paths of its own.
    let owner = w.thread_in(&project, &workhorse, "Plan the runner work");
    let mut file = item_under(&outcome, "Rework the runner");
    file.outcome = None;
    file.thread = Some(owner.clone());
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.touches = vec![RUNNER.into()];
    let (blocker, _) = w.file(w.member(), file);
    assert_eq!(w.item(&blocker).thread.as_ref(), Some(&owner), "the premise: owed by its thread");
    let worker = w.thread_in(&project, &workhorse, "Runner");
    claim(&mut w, &worker, &blocker);
    let beside = probe(&mut w, &outcome, &workhorse, "Beside the claimed runner", touching(HUB_FILES));
    assert_eq!(conflict(&w, &project, &beside).as_deref(), Some(by_item(&blocker, RUNNER).as_str()), "the premise: the project's own read names it");
    let not_owner = |thread: &ThreadId| thread != &owner;
    let said = conflict_for(&w, &project, &beside, &not_owner);
    assert_eq!(said, None, "told of an item the caller does not see");
    let everyone = |_: &ThreadId| true;
    assert_eq!(conflict_for(&w, &project, &beside, &everyone).as_deref(), Some(by_item(&blocker, RUNNER).as_str()), "a caller that sees it is told which");
}
