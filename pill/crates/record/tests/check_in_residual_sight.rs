//! What a project's check-in digest still told past its reader's sight,
//! closed: what a ready item conflicts with, its routines due and failing,
//! the turns failed since the last check-in, and what settled under an
//! outcome ready to close.
//!
//! - Read for a caller (`project.check_in_state`), a ready item's
//!   `conflict`, the counts it goes into, each role's placeable work and
//!   the lanes' loads are backed only by work under way the caller sees
//!   too (`hub::Busy::seen_by`). What the hub starts is weighed by the
//!   project's work's sight alone, whoever reads. A claimed item the
//!   caller sees, held by a thread it does not, reads the same whatever
//!   that thread is doing.
//! - A routine is named only where the project's work sees it (none of the
//!   assistant's, none whose last run went to, that was proposed in, or
//!   whose task is owed by a thread held from it or across a sealed wall)
//!   and, read for a caller, where the caller sees those threads too.
//! - An overdue board schedule is due only in a channel the reader's gate
//!   allows, set by a thread the digest sees.
//! - A failed turn is counted only of a thread the digest sees.
//! - An outcome is ready to close by the settled items the digest sees,
//!   and never while anything, seen or not, is owed under it. A role's
//!   active threads and free slots are its whole room, whoever reads.
//!
//! `itm_01M9Z6J7CZAB0A6F671PRDFA4K` (`#17365` M2, `#18396` N1 and N2),
//! `waves/active #66249`.
//!
//! Run with `cargo test -p pill-record --test check_in_residual_sight`.

mod common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, RecordStore, SqliteStore, DISPATCH_COOLDOWN_MS};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const LEASE: Millis = 50 * HOUR;
const HOT: &str = "hot";
const SECRET_PATH: &str = "/srv/repo/clients/nightjar-vault/ledger.rs";
const SECRET_TOUCH: &str = "work/crates/shared/mods/v2/secret_vault/mod.rs";
const SECRET_FOCUS: &str = "work/crates/shared/mods/focus/nightjar_focus.rs";

type Caller<'a> = Option<&'a dyn Fn(&ThreadId) -> bool>;
/// Whether a read of routines tells the caller of one.
type Tells<'a> = &'a dyn Fn(&Routine) -> bool;

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project with a sealed one beside it, kept in a file so a test may
/// write a row as an older record keeps it.
struct Desk {
    w: World,
    db: PathBuf,
    launch: ProjectId,
    outcome: OutcomeId,
    role: RoleId,
    vault: ProjectId,
    _scratch: Scratch,
}

fn desk(tag: &str) -> Desk {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pill-check-in-residual-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir.clone());
    let db = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&db).unwrap());
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let role = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    let vault = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    Desk { w, db, launch, outcome, role, vault, _scratch: scratch }
}

impl Desk {
    /// `sql` run on the record's own file, writing one row.
    fn raw(&self, sql: &str, args: &[&str]) {
        let raw = rusqlite::Connection::open(&self.db).unwrap();
        assert_eq!(raw.execute(sql, rusqlite::params_from_iter(args)).unwrap(), 1, "{sql}");
    }

    /// `id`'s row in `table` with `value` at `$.key`, as an older record
    /// may keep it.
    fn set(&self, table: &str, id: &str, key: &str, value: Value) {
        self.raw(&format!("UPDATE {table} SET body = json_set(body, '$.{key}', json(?1)) WHERE id = ?2"), &[&value.to_string(), id]);
    }

    /// An item under the press kit held for the workhorse, never started
    /// by the hub, as `shape` leaves it; past the grace in which the worker
    /// Hive was opened with for it places it (`Placers::being_placed`), so
    /// a digest read from here names it.
    fn ready(&mut self, title: &str, shape: impl FnOnce(&mut ItemFile)) -> ItemId {
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(self.role.clone()) });
        file.auto_dispatch = Some(false);
        shape(&mut file);
        let item = self.w.file(self.w.member(), file).0;
        self.w.pass(DISPATCH_COOLDOWN_MS);
        item
    }

    /// An item `owner` owes, in its project, under no outcome.
    fn owed_by(&mut self, owner: &ThreadId, title: &str, shape: impl FnOnce(&mut ItemFile)) -> ItemId {
        let owner = owner.clone();
        let item = self.ready(title, |file| {
            file.outcome = None;
            file.thread = Some(owner.clone());
            file.holder = Some(Holder::Agent { role: None });
            shape(file);
        });
        assert_eq!(self.w.item(&item).thread.as_ref(), Some(&owner), "the premise: {title} is owed by its thread");
        item
    }

    fn claim(&mut self, by: &ThreadId, item: &ItemId) {
        self.w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: LEASE }));
    }

    fn move_to(&mut self, thread: &ThreadId, project: &ProjectId) {
        self.w.ok(self.w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) }));
    }

    /// A helper of the launch, and its lead.
    fn helper(&mut self, title: &str) -> (ThreadId, ThreadId) {
        let lead = self.w.discussion(&self.launch, "Lead");
        let mut create = new_thread(Some(&self.launch), title);
        create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
        let helper = made(&self.w.ok(World::agent(&lead), Command::ThreadCreate(create)));
        (helper, lead)
    }

    fn start(&mut self, thread: &ThreadId) {
        let started = self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert_eq!(started.output, Output::Started, "the premise: running");
    }

    /// A turn of `thread` that fails.
    fn fail(&mut self, thread: &ThreadId) {
        self.start(thread);
        let turn = self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn;
        self.w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some("the provider is down".into()) })).unwrap();
    }

    /// The digest as `caller` reads it; each section read alone says the
    /// same ([`sections_agree`]), so none tells what the whole keeps back.
    fn read(&self, caller: Caller<'_>) -> (CheckInDigest, String) {
        let read = self.w.store.check_in_digest(&self.launch, self.w.now, caller, Some(&pill_record::ReadGate::open())).unwrap();
        sections_agree(&self.w, &self.launch, caller, &Default::default(), &read.0);
        read
    }
}

/// Everything a digest says: its words and its row.
fn said(digest: &CheckInDigest, text: &str) -> String {
    format!("{text}\n{}", serde_json::to_string(digest).unwrap())
}

fn everyone(_: &ThreadId) -> bool {
    true
}

// ------------------------------------------------- 1. what is under way

/// One ready item meeting a hidden thread's work each way: by a named
/// overlap, a path, a touch, a lane, and a running thread's focus path.
struct Met {
    d: Desk,
    hidden: ThreadId,
    /// The claimed item the hidden thread owes.
    secret: ItemId,
    /// Each ready item, with what holds it back where the work is seen.
    probes: Vec<(ItemId, String)>,
}

fn met(tag: &str) -> Met {
    let mut d = desk(tag);
    d.w.ok(d.w.member(), command("project.set_check_in_policy", json!({ "project": d.launch, "lane_limits": { HOT: 1 } })));
    let hidden = d.w.discussion(&d.launch, "Nightjar desk");
    let secret = d.owed_by(&hidden, "Rebuild the nightjar ledger", |file| {
        file.paths = vec![SECRET_PATH.into()];
        file.touches = vec![SECRET_TOUCH.into()];
        file.lanes = vec![HOT.into()];
    });
    d.claim(&hidden, &secret);
    d.w.ok(
        World::agent(&hidden),
        Command::ThreadRegister(ThreadRegister {
            thread: None,
            title: "At work".into(),
            short_desc: "Working on what its paths say.".into(),
            focus_paths: Some(vec![SECRET_FOCUS.into()]),
            lineage_note: None,
            reason: None,
            expect_revision: None,
        }),
    );
    let named = d.ready("Named beside it", |_| {});
    // As a decided overlap keeps it: named, and not to run side by side.
    d.set("r_item", named.as_str(), "overlaps", json!([{ "other": secret, "thing": "thg_01JD0000000000000000000001", "decision": "merge", "at": d.w.now }]));
    let path = d.ready("Meets its path", |file| file.paths = vec!["/srv/repo/clients".into()]);
    let touch = d.ready("Meets its touch", |file| file.touches = vec!["work/crates/shared/mods/v2".into()]);
    let lane = d.ready("Shares its lane", |file| file.lanes = vec![HOT.into()]);
    let focus = d.ready("Meets its focus", |file| file.touches = vec!["work/crates/shared/mods/focus".into()]);
    let probes = vec![
        (named, format!("overlaps claimed `{secret}`")),
        (path, format!("claimed `{secret}` touches `{SECRET_PATH}` under way")),
        (touch, format!("claimed `{secret}` touches `{SECRET_TOUCH}` under way")),
        (lane, format!("lane `{HOT}` full 1/1")),
        (focus, format!("thread `{hidden}` touches `{SECRET_FOCUS}` under way")),
    ];
    Met { d, hidden, secret, probes }
}

fn conflicts(digest: &CheckInDigest, probes: &[(ItemId, String)], text: &str) -> Vec<Option<String>> {
    probes.iter().map(|(id, _)| digest.ready.iter().find(|r| r.item == *id).unwrap_or_else(|| panic!("{id} is not ready: {text}")).conflict.clone()).collect()
}

fn hot(digest: &CheckInDigest) -> (u32, u32) {
    digest.lanes.iter().find(|l| l.lane == HOT).map(|l| (l.used, l.limit)).expect("the limited lane is said")
}

fn placeable(digest: &CheckInDigest, role: &RoleId) -> (u32, u32) {
    digest.roles.iter().find(|r| r.role == *role).map(|r| (r.ready, r.actionable)).expect("the role's room")
}

/// A ready item's conflict, every count it goes into, the role's placeable
/// work and the lane's load are backed only by what the reader sees under
/// way: read for the work, or for a caller seeing the hidden thread, each
/// conflict is said; for one that does not see it, none is, nothing of the
/// hidden work is told anywhere, and the counts agree with the rows.
#[test]
fn a_ready_items_conflict_is_backed_only_by_what_the_caller_sees() {
    let Met { d, hidden, secret, probes } = met("conflict");
    let want: Vec<Option<String>> = probes.iter().map(|(_, why)| Some(why.clone())).collect();
    for (caller, who) in [(None, "the work"), (Some(&everyone as &dyn Fn(&ThreadId) -> bool), "a caller seeing every thread")] {
        let (digest, text) = d.read(caller);
        assert_eq!(conflicts(&digest, &probes, &text), want, "{who}: {text}");
        assert_eq!((digest.ready_count, digest.ready_conflicted_count, digest.ready_actionable_count), (5, 5, 0), "{who}: {text}");
        assert_eq!(placeable(&digest, &d.role), (5, 0), "{who}: {text}");
        assert_eq!(hot(&digest), (1, 1), "{who}: {text}");
    }

    let blind = |t: &ThreadId| *t != hidden;
    let (digest, text) = d.read(Some(&blind));
    assert_eq!(conflicts(&digest, &probes, &text), vec![None; 5], "{text}");
    assert_eq!((digest.ready_count, digest.ready_conflicted_count, digest.ready_actionable_count), (5, 0, 5), "{text}");
    assert_eq!(placeable(&digest, &d.role), (5, 5), "{text}");
    assert_eq!(hot(&digest), (0, 1), "{text}");
    let all = said(&digest, &text);
    for word in [secret.as_str(), hidden.as_str(), "nightjar", "secret_vault", "ledger.rs"] {
        assert!(!all.contains(word), "`{word}` is told: {all}");
    }
}

/// What the caller sees under way still holds a ready item back, beside
/// hidden work that does not: only the seen conflict is said and counted.
#[test]
fn a_conflict_with_work_the_caller_sees_is_still_said() {
    let Met { mut d, hidden, probes, .. } = met("seen-conflict");
    let shown = d.w.discussion(&d.launch, "Print run");
    let own = d.owed_by(&shown, "Lay out the handbook", |file| file.touches = vec!["work/crates/shared/mods/handbook/guide.rs".into()]);
    d.claim(&shown, &own);
    let beside = d.ready("Edit the handbook", |file| file.touches = vec!["work/crates/shared/mods/handbook".into()]);

    let blind = |t: &ThreadId| *t != hidden;
    let (digest, text) = d.read(Some(&blind));
    let row = digest.ready.iter().find(|r| r.item == beside).unwrap_or_else(|| panic!("ready: {text}"));
    assert_eq!(row.conflict.as_deref(), Some(format!("claimed `{own}` touches `work/crates/shared/mods/handbook/guide.rs` under way").as_str()), "{text}");
    assert_eq!(conflicts(&digest, &probes, &text), vec![None; 5], "{text}");
    assert_eq!((digest.ready_conflicted_count, digest.ready_actionable_count), (1, 5), "{text}");
    assert_eq!(placeable(&digest, &d.role), (6, 5), "{text}");
}

/// What the thread holding a claimed item is, as its row says it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Holding {
    Idle,
    Running,
    Archived,
    Gone,
    ReadsOnly,
    Exempt,
}

const HOLDINGS: [Holding; 6] = [Holding::Idle, Holding::Running, Holding::Archived, Holding::Gone, Holding::ReadsOnly, Holding::Exempt];

/// The project's own item, owed by no thread, claimed by `hidden`; and a
/// ready item meeting its touch, one meeting `hidden`'s focus path and one
/// in its lane.
struct Shared {
    d: Desk,
    hidden: ThreadId,
    item: ItemId,
    probes: [(ItemId, String); 3],
}

fn shared(holding: Holding) -> Shared {
    let mut d = desk("claim-thread");
    let scope = Scope::Project { project: d.launch.clone() };
    let docs = d.w.role("Docs", |r| r.scope = scope.clone());
    let reader = d.w.role("Reader", |r| {
        r.scope = scope;
        r.reads_only = true;
    });
    d.w.ok(d.w.member(), command("project.set_check_in_policy", json!({ "project": d.launch, "lane_limits": { HOT: 1 }, "path_conflict_exempt_roles": [docs] })));
    let hidden = d.w.discussion(&d.launch, "Nightjar desk");
    let item = d.ready("Set the type", |file| {
        file.holder = Some(Holder::Agent { role: None });
        file.touches = vec!["work/crates/shared/mods/type/mod.rs".into()];
        file.lanes = vec![HOT.into()];
    });
    d.claim(&hidden, &item);
    let register = json!({ "title": "At work", "short_desc": "Working on what its paths say.", "focus_paths": [SECRET_FOCUS] });
    d.w.ok(World::agent(&hidden), command("thread.register", register));
    let by_scope = d.ready("Meets its touch", |file| file.touches = vec!["work/crates/shared/mods/type".into()]);
    let by_focus = d.ready("Meets its focus", |file| file.touches = vec!["work/crates/shared/mods/focus".into()]);
    let by_lane = d.ready("Shares its lane", |file| file.lanes = vec![HOT.into()]);
    match holding {
        Holding::Idle => {}
        Holding::Running => d.start(&hidden),
        Holding::Archived => d.set("r_thread", hidden.as_str(), "state", json!("archived")),
        Holding::Gone => d.raw("DELETE FROM r_thread WHERE id = ?1", &[hidden.as_str()]),
        Holding::ReadsOnly => d.set("r_thread", hidden.as_str(), "role", json!(reader)),
        Holding::Exempt => d.set("r_thread", hidden.as_str(), "role", json!(docs)),
    }
    assert_eq!(d.w.item(&item).claim.map(|c| c.thread), Some(hidden.clone()), "the premise: claimed still");
    let none = String::new();
    Shared { d, hidden, item, probes: [(by_scope, none.clone()), (by_focus, none.clone()), (by_lane, none)] }
}

/// A claimed item the caller sees, held by a thread it does not, is told
/// one way whatever that thread is (idle, running, archived, gone, reading
/// only or in an exempt role): it holds nothing back by its scope or that
/// thread's focus, and fills its lane still. The project's work, which
/// sees the thread, is told what that thread holds back.
#[test]
fn an_unseen_claim_threads_state_backs_no_conflict() {
    let lane = Some(format!("lane `{HOT}` full 1/1"));
    for holding in HOLDINGS {
        let Shared { d, hidden, item, probes } = shared(holding);
        let writing = matches!(holding, Holding::Idle | Holding::Running);
        let works = if writing {
            vec![
                Some(format!("claimed `{item}` touches `work/crates/shared/mods/type/mod.rs` under way")),
                Some(format!("thread `{hidden}` touches `{SECRET_FOCUS}` under way")),
                lane.clone(),
            ]
        } else {
            vec![None, None, lane.clone()]
        };
        for (caller, who) in [(None, "the work"), (Some(&everyone as &dyn Fn(&ThreadId) -> bool), "a caller seeing every thread")] {
            let (digest, text) = d.read(caller);
            assert_eq!(conflicts(&digest, &probes, &text), works, "{holding:?}, {who}: {text}");
        }

        let blind = |t: &ThreadId| *t != hidden;
        let (digest, text) = d.read(Some(&blind));
        assert_eq!(conflicts(&digest, &probes, &text), vec![None, None, lane.clone()], "{holding:?}: {text}");
        assert_eq!((digest.ready_count, digest.ready_conflicted_count, digest.ready_actionable_count), (3, 1, 2), "{holding:?}: {text}");
        assert_eq!((placeable(&digest, &d.role), hot(&digest)), ((3, 2), (1, 1)), "{holding:?}: {text}");
        let all = said(&digest, &text);
        assert!(!all.contains(SECRET_FOCUS) && !all.contains(hidden.as_str()), "{holding:?}: {all}");
    }
}

/// An exempt lead's claim, the lead seen, holds work back while a writing
/// helper is at work under it that the caller sees: one it does not see
/// holds nothing back for it, and is not told of.
#[test]
fn an_exempt_leads_claim_is_backed_only_by_a_writing_helper_the_caller_sees() {
    let mut d = desk("exempt-lead");
    let scope = Scope::Project { project: d.launch.clone() };
    let docs = d.w.role("Docs", |r| r.scope = scope);
    d.w.ok(d.w.member(), command("project.set_check_in_policy", json!({ "project": d.launch, "path_conflict_exempt_roles": [docs] })));
    let lead = d.w.thread_in(&d.launch, &docs, "Docs lead");
    let item = d.ready("Set the type", |file| {
        file.holder = Some(Holder::Agent { role: Some(docs.clone()) });
        file.touches = vec!["work/crates/shared/mods/type/mod.rs".into()];
    });
    d.claim(&lead, &item);
    let mut create = new_thread(Some(&d.launch), "Nightjar helper");
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&d.w.ok(d.w.member(), Command::ThreadCreate(create)));
    let beside = d.ready("Meets its touch", |file| file.touches = vec!["work/crates/shared/mods/type".into()]);
    let probes = [(beside, String::new())];
    let blind = |t: &ThreadId| *t != helper;
    let callers: [(Caller<'_>, &str); 3] = [(None, "the work"), (Some(&everyone), "a caller seeing every thread"), (Some(&blind), "a caller not seeing the helper")];
    for (caller, who) in callers {
        let (digest, text) = d.read(caller);
        assert_eq!(conflicts(&digest, &probes, &text), vec![None], "{who}: the premise: its helper idle: {text}");
    }

    d.start(&helper);
    let held = Some(format!("claimed `{item}` touches `work/crates/shared/mods/type/mod.rs` under way"));
    for ((caller, who), want) in callers.into_iter().zip([held.clone(), held, None]) {
        let (digest, text) = d.read(caller);
        assert_eq!(conflicts(&digest, &probes, &text), vec![want.clone()], "{who}: {text}");
        if want.is_none() {
            let all = said(&digest, &text);
            assert!(!all.contains(helper.as_str()) && !all.contains("Nightjar"), "{who}: {all}");
        }
    }
}

/// The hub's own starts weigh what the project's work sees, whoever read
/// the digest: an item of its own beside the hidden claim stays held back,
/// before and after a caller that does not see the claim reads it as
/// ready with nothing in its way; once that claim's item closes, it starts.
#[test]
fn the_hub_still_holds_back_work_beside_a_claim_the_caller_does_not_see() {
    let Met { mut d, hidden, secret, .. } = met("dispatch");
    let hubs = d.ready("Started by the hub", |file| {
        file.auto_dispatch = Some(true);
        file.touches = vec!["work/crates/shared/mods/v2".into()];
    });
    assert!(d.w.item(&hubs).auto_dispatch && d.w.item(&hubs).claim.is_none(), "the premise: the hub's, held back");
    // Hive is not offered what the hub holds back.
    let (digest, text) = d.read(None);
    assert!(digest.ready.iter().all(|r| r.item != hubs), "{text}");
    // Told to who sees no reason for it, it is only ready.
    let blind = |t: &ThreadId| *t != hidden;
    let (digest, text) = d.read(Some(&blind));
    let row = digest.ready.iter().find(|r| r.item == hubs).unwrap_or_else(|| panic!("ready: {text}"));
    assert_eq!((row.conflict.as_deref(), row.tag), (None, "auto_dispatch"), "{text}");
    d.w.pass(HOUR);
    d.w.tick();
    assert!(d.w.item(&hubs).claim.is_none(), "the hub started it beside the hidden claim");
    d.w.close(&secret, "done");
    d.w.tick();
    assert!(d.w.item(&hubs).claim.is_some(), "the control: nothing in its way, the hub starts it");
}

// ------------------------------------------------------------ 2. routines

/// A routine of the launch, on and due within the hour, two runs failed in
/// a row, whose runs go `to`.
fn routine(d: &mut Desk, name: &str, to: RoutineTarget) -> RoutineId {
    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: d.launch.clone() },
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Every { interval: HOUR },
        does: RoutineDoes::Turn { text: "Look over the queue".into(), thread: None, role: None, to, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let id: RoutineId = made(&d.w.ok(d.w.member(), Command::RoutineCreate(create)));
    d.set("r_routine", id.as_str(), "failures", json!(2));
    let row = d.w.store.find::<Routine>(id.as_str()).unwrap().unwrap();
    assert!(row.failures == 2 && row.next_at.is_some_and(|at| at <= d.w.now + HOUR), "the premise: due and failing: {row:?}");
    id
}

/// Exactly `seen` of `all` are said due and said failing, each counted as
/// it is named, and nothing of the rest is told at all.
fn routines_told(d: &Desk, caller: Caller<'_>, all: &[(&str, RoutineId)], seen: &[&str], who: &str) {
    let (digest, text) = d.read(caller);
    let whole = said(&digest, &text);
    let failing: Vec<&RoutineId> = digest.failed_routines.iter().map(|r| &r.id).collect();
    for (name, id) in all {
        let told = seen.contains(name);
        assert_eq!(digest.due.iter().any(|line| line.contains(id.as_str())), told, "{who}: `{name}` due: {text}");
        assert_eq!(failing.contains(&id), told, "{who}: `{name}` failing: {text}");
        assert_eq!(whole.contains(id.as_str()) || whole.contains(name), told, "{who}: `{name}` told: {whole}");
    }
    assert_eq!((digest.due_count, digest.failed_routines_count), (seen.len(), seen.len()), "{who}: {text}");
}

/// A routine is due or failing only to who sees it: never one whose last
/// run went to, that was proposed in, or whose task is owed by a thread
/// now behind a sealed wall, nor one of the assistant's; and, read for a
/// caller, never one whose threads or tasks the caller does not see.
#[test]
fn routines_are_due_and_failing_only_where_seen() {
    let mut d = desk("routines");
    let ours = d.w.discussion(&d.launch, "Print run");
    let hidden = d.w.discussion(&d.launch, "Side desk");
    let walled = d.w.discussion(&d.launch, "Client brief");
    let mut all: Vec<(&str, RoutineId)> = Vec::new();

    // One for each way a routine names a thread or a task, for a thread
    // everyone sees, one the caller does not, and one behind a sealed wall
    // (ten seen at most: what each list names).
    for (names, thread) in [
        (["Ours last ran", "Ours proposed", "Ours tasked", "Ours last filed", "Ours turned"], &ours),
        (["Hidden last ran", "Hidden proposed", "Hidden tasked", "Hidden last filed", "Hidden turned"], &hidden),
        (["Walled last ran", "Walled proposed", "Walled tasked", "Walled last filed", "Walled turned"], &walled),
    ] {
        let item = d.owed_by(thread, &format!("The task of {}", names[2]), |_| {});
        let last_ran = routine(&mut d, names[0], RoutineTarget::NewThread);
        d.set("r_routine", last_ran.as_str(), "last_thread", json!(thread));
        let proposed = routine(&mut d, names[1], RoutineTarget::NewThread);
        d.set("r_routine", proposed.as_str(), "proposed_in", json!(thread));
        let tasked = routine(&mut d, names[2], RoutineTarget::Task { item: item.clone() });
        let last_filed = routine(&mut d, names[3], RoutineTarget::NewTask { outcome: None });
        d.set("r_routine", last_filed.as_str(), "last_item", json!(item));
        let turned = routine(&mut d, names[4], RoutineTarget::NewThread);
        d.set("r_routine", turned.as_str(), "does.to", json!({ "kind": "thread", "thread": thread }));
        all.extend(names.into_iter().zip([last_ran, proposed, tasked, last_filed, turned]));
    }
    let diary = routine(&mut d, "Diary", RoutineTarget::NewThread);
    d.set("r_routine", diary.as_str(), "assistant", json!({}));
    all.push(("Diary", diary));
    let vault = d.vault.clone();
    d.move_to(&walled, &vault);

    let own = ["Ours last ran", "Ours proposed", "Ours tasked", "Ours last filed", "Ours turned"];
    let mut works = own.to_vec();
    works.extend(["Hidden last ran", "Hidden proposed", "Hidden tasked", "Hidden last filed", "Hidden turned"]);
    routines_told(&d, None, &all, &works, "the work");
    routines_told(&d, Some(&everyone), &all, &works, "a caller seeing every thread");
    let blind = |t: &ThreadId| *t != hidden;
    routines_told(&d, Some(&blind), &all, &own, "a caller not seeing the side desk");
}

/// A routine naming a thread or a task that is gone: its last thread and
/// its tasks hold nothing (as a read of routines has it), so it is told
/// still; the one thread it always turns in fails closed.
#[test]
fn a_routine_naming_what_is_gone_is_told_as_a_read_of_routines_tells_it() {
    let mut d = desk("routine-gone");
    let last_ran = routine(&mut d, "Last ran nowhere", RoutineTarget::NewThread);
    d.set("r_routine", last_ran.as_str(), "last_thread", json!("thr_01JD0000000000000000000009"));
    let last_filed = routine(&mut d, "Last filed nothing", RoutineTarget::NewTask { outcome: None });
    d.set("r_routine", last_filed.as_str(), "last_item", json!("itm_01JD0000000000000000000009"));
    let turned = routine(&mut d, "Turns nowhere", RoutineTarget::NewThread);
    d.set("r_routine", turned.as_str(), "does.to", json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000009" }));
    let all = [("Last ran nowhere", last_ran), ("Last filed nothing", last_filed), ("Turns nowhere", turned)];
    for (caller, who) in [(None, "the work"), (Some(&everyone as &dyn Fn(&ThreadId) -> bool), "a caller seeing every thread")] {
        routines_told(&d, caller, &all, &["Last ran nowhere", "Last filed nothing"], who);
    }
}

/// Read for a caller, a routine a read of routines does not tell it
/// (`sees_routine`) is neither due nor failing, though the project's work
/// and every thread and task it names are seen.
#[test]
fn a_routine_the_callers_own_read_leaves_out_is_not_told() {
    let mut d = desk("routine-read");
    let told = routine(&mut d, "Plain sweep", RoutineTarget::NewThread);
    let kept = routine(&mut d, "Quiet sweep", RoutineTarget::NewThread);
    let tells = |r: &Routine| r.id != kept;
    let everything = |_: &Routine| true;
    let checks: [(Tells<'_>, usize); 2] = [(&everything, 2), (&tells, 1)];
    for (sees_routine, count) in checks {
        let (digest, text) = d
            .w
            .store
            .check_in_digest_filtered(&d.launch, d.w.now, Some(&everyone), Some(&pill_record::ReadGate::open()), None, Some(sees_routine), &Default::default(), true)
            .unwrap();
        assert_eq!((digest.due_count, digest.failed_routines_count), (count, count), "{text}");
        let all = said(&digest, &text);
        assert!(all.contains(told.as_str()), "{all}");
        assert_eq!(all.contains(kept.as_str()) || all.contains("Quiet sweep"), count == 2, "{all}");
    }
}

// ------------------------------------------------- overdue board schedules

/// An overdue board schedule is due only in a channel the reader's gate
/// lets it read (none, with no gate) and only where the thread that set it
/// is seen: by the project's work, and by the caller, as a read of
/// schedules tells it.
#[test]
fn an_overdue_board_schedule_is_due_only_where_its_channel_and_author_are_seen() {
    let mut d = desk("schedules");
    let ours = d.w.discussion(&d.launch, "Print run");
    let hidden = d.w.discussion(&d.launch, "Side desk");
    let walled = d.w.discussion(&d.launch, "Client brief");
    let reader = d.w.discussion(&d.launch, "Reader");
    let set = |d: &mut Desk, by: &ThreadId, channel: &str| {
        d.w.ok(World::agent(by), Command::BoardSchedule(BoardScheduleArgs { channel: Some(channel.into()), body: "Post the weekly note".into(), in_secs: Some(60), ..BoardScheduleArgs::default() }));
    };
    let channels = ["ops/open", "ops/closed", "ops/side", "ops/client"];
    for (by, channel) in [&ours, &ours, &hidden, &walled].into_iter().zip(channels) {
        set(&mut d, by, channel);
    }
    d.w.ok(d.w.member(), Command::BoardGrantSet(BoardGrantSet { project: d.launch.clone(), principal: GrantPrincipal::Threads, pattern: "ops/closed".into(), perms: vec![BoardPerm::Post], remove: false }));
    let vault = d.vault.clone();
    d.move_to(&walled, &vault);
    d.w.pass(10 * MINUTE);

    let open = pill_record::ReadGate::open();
    let readers = d.w.store.board_read_gate(&d.launch, &World::agent(&reader)).unwrap();
    assert!(readers.allows("ops/open") && !readers.allows("ops/closed"), "the premise: one channel closed to it");
    let blind = |t: &ThreadId| *t != hidden;
    let cases: [(Caller<'_>, Option<&pill_record::ReadGate>, &[&str], &str); 5] = [
        (None, Some(&open), &["ops/open", "ops/closed", "ops/side"], "the work, reading the whole board"),
        (Some(&everyone), Some(&readers), &["ops/open", "ops/side"], "a caller with a channel closed to it"),
        (Some(&blind), Some(&readers), &["ops/open"], "and not seeing the side desk"),
        (Some(&everyone), None, &[], "a caller refused the board"),
        (None, None, &[], "no gate"),
    ];
    for (caller, gate, want, who) in cases {
        let (digest, text) = d.w.store.check_in_digest(&d.launch, d.w.now, caller, gate).unwrap();
        assert_eq!(digest.due_count, want.len(), "{who}: {:?}", digest.due);
        let all = said(&digest, &text);
        for channel in channels {
            assert_eq!(digest.due.iter().any(|line| line.contains(&format!("`{channel}`"))), want.contains(&channel), "{who}: {channel}: {:?}", digest.due);
            assert_eq!(all.contains(channel), want.contains(&channel), "{who}: {channel}: {all}");
        }
    }
}

// --------------------------------------------------------- 3. failed turns

fn failed_since(digest: &CheckInDigest) -> usize {
    digest.delta.as_ref().expect("a delta").failed_turns
}

/// A failed turn counts since the last check-in only of a thread the
/// digest sees: never a straddling helper's, one's moved behind a sealed
/// wall or one's that is gone, nor, read for a caller, one's it does not
/// see. A thread that failed twice counts twice.
#[test]
fn failed_turns_are_counted_only_of_threads_the_digest_sees() {
    let mut d = desk("failed-turns");
    let ours = d.w.discussion(&d.launch, "Print run");
    let hidden = d.w.discussion(&d.launch, "Side desk");
    let walled = d.w.discussion(&d.launch, "Client brief");
    let gone = d.w.discussion(&d.launch, "Old desk");
    let (helper, lead) = d.helper("Side helper");
    let since = d.w.store.revision().0;
    d.raw("UPDATE r_project SET body = json_set(body, '$.last_check_in_rev', CAST(?1 AS INTEGER)) WHERE id = ?2", &[&since.to_string(), d.launch.as_str()]);
    for thread in [&ours, &ours, &hidden, &walled, &gone, &helper] {
        d.fail(thread);
        d.w.pass(MINUTE);
    }
    let (digest, text) = d.read(None);
    assert_eq!(failed_since(&digest), 6, "the premise: every one seen, all count: {text}");

    let vault = d.vault.clone();
    d.move_to(&walled, &vault);
    d.move_to(&lead, &vault);
    assert_eq!(d.w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().project.as_ref(), Some(&d.launch), "the premise: the helper stays, straddling");
    d.raw("DELETE FROM r_thread WHERE id = ?1", &[gone.as_str()]);
    for (caller, who) in [(None, "the work"), (Some(&everyone as &dyn Fn(&ThreadId) -> bool), "a caller seeing every thread")] {
        let (digest, text) = d.read(caller);
        assert_eq!(failed_since(&digest), 3, "{who}: ours twice, the side desk's once: {text}");
    }
    let blind = |t: &ThreadId| *t != hidden;
    let (digest, text) = d.read(Some(&blind));
    assert_eq!(failed_since(&digest), 2, "{text}");
    assert!(text.contains("2 failed turns"), "{text}");
}

// ------------------------------------- outcomes ready, and a role's room

/// An item under `outcome` that `thread` owes, as an older record keeps it
/// (no filing puts an item under an outcome on a thread).
fn owed_under(d: &mut Desk, outcome: &OutcomeId, thread: &ThreadId, title: &str) -> ItemId {
    let mut file = item_under(outcome, title);
    file.auto_dispatch = Some(false);
    let (item, _) = d.w.file(d.w.member(), file);
    d.raw("UPDATE r_item SET thread = ?1, body = json_set(body, '$.thread', ?1) WHERE id = ?2", &[thread.as_str(), item.as_str()]);
    item
}

/// An outcome is said ready to close by the settled items the reader sees
/// alone: one with none of them, and not offered (its own state, told with
/// its row), is not said at all; what is still owed under it keeps it from
/// being ready for every reader, seen or not.
#[test]
fn an_outcome_is_ready_by_the_settled_items_the_reader_sees() {
    let mut d = desk("outcomes");
    let hidden = d.w.discussion(&d.launch, "Side desk");
    let mixed = d.w.outcome(&d.launch, "The posters");
    let theirs = d.w.outcome(&d.launch, "The side desk's own");
    let owing = d.w.outcome(&d.launch, "The banners");
    let own = |d: &mut Desk, outcome: &OutcomeId, title: &str| {
        let mut file = item_under(outcome, title);
        file.auto_dispatch = Some(false);
        d.w.file(d.w.member(), file).0
    };
    let closing = [
        own(&mut d, &mixed, "Print the posters"),
        owed_under(&mut d, &mixed, &hidden, "Side posters"),
        owed_under(&mut d, &theirs, &hidden, "Side work"),
        own(&mut d, &owing, "Print the banners"),
    ];
    owed_under(&mut d, &owing, &hidden, "Side banners");
    for item in &closing {
        d.w.pass(6 * MINUTE);
        d.w.close(item, "done");
    }
    d.set("r_outcome", theirs.as_str(), "offered", json!(false));

    let ready = |digest: &CheckInDigest| -> Vec<(OutcomeId, usize)> { digest.outcomes_ready.iter().map(|o| (o.id.clone(), o.closed_items)).collect() };
    for (caller, who) in [(None, "the work"), (Some(&everyone as &dyn Fn(&ThreadId) -> bool), "a caller seeing every thread")] {
        let (digest, text) = d.read(caller);
        assert_eq!(ready(&digest), [(mixed.clone(), 2), (theirs.clone(), 1)], "{who}: {text}");
        assert_eq!(digest.outcomes_ready_count, 2, "{who}: {text}");
    }
    let blind = |t: &ThreadId| *t != hidden;
    let (digest, text) = d.read(Some(&blind));
    assert_eq!(ready(&digest), [(mixed.clone(), 1)], "{text}");
    assert_eq!(digest.outcomes_ready_count, 1, "{text}");

    // Behind a sealed wall, the work sees none of it either.
    let vault = d.vault.clone();
    d.move_to(&hidden, &vault);
    let (digest, text) = d.read(None);
    assert_eq!(ready(&digest), [(mixed, 1)], "{text}");
}

/// A role's active threads and free slots are its whole room, whoever
/// reads: a thread at work in it that the caller does not see still takes
/// its slot, and is named nowhere.
#[test]
fn a_roles_room_counts_every_thread_in_it_and_names_none_unseen() {
    let mut d = desk("room");
    let hidden = d.w.thread_in(&d.launch, &d.role, "Nightjar worker");
    d.start(&hidden);
    let room = |digest: &CheckInDigest| digest.roles.iter().find(|r| r.role == d.role).map(|r| (r.active, r.free)).unwrap();
    let (whole, text) = d.read(None);
    assert_eq!(room(&whole).0, 1, "the premise: it takes a slot: {text}");
    let blind = |t: &ThreadId| *t != hidden;
    let (digest, text) = d.read(Some(&blind));
    assert_eq!(room(&digest), room(&whole), "{text}");
    let all = said(&digest, &text);
    assert!(!all.contains(hidden.as_str()) && !all.contains("Nightjar worker"), "{all}");
}
