//! A row a routine is set off by is placed by every side it names, never
//! by its project alone.
//!
//! An ask, a page, a note, an item (and a wake on it), a pull request's
//! link and a notice each name a project and a thread (and an ask or a
//! link an item, an ask or a note who made it). Each side is placed on
//! its own (`routine::whose_thread`, `whose_item`, the project itself) and
//! the row is seen only where every side is: a straddler's side, a held
//! conversation's, a removed thread's, or sides on two walls (a sealed
//! project's and an open one's, or two sealed compartments') keep the row
//! from every routine. Before, a named project won, so a straddler's ask,
//! page, note, item or link in an open project set off that project's and
//! the workspace's routines, and an ask about a sealed helper's item set
//! off every routine.
//!
//! An item alone goes on past the thread that owes it: what is written of it
//! once that thread is gone is its project's (`routine::whose_item`,
//! `itm_01MB3FXH83VQ5R3E4H5HPZWS03`).
//!
//! An ordinary open project's thread, a sealed project's thread and a
//! sealed helper outside projects still set off exactly the routines they
//! did; work across two open projects is the workspace's alone.
//!
//! Work outside projects (an open thread with no project anywhere in its
//! lineage and what it holds, the member's rows in no project on no thread,
//! the workspace's playbooks, rules and roles) is open work: it sets off
//! the open routines alone (the workspace's and each open project's),
//! never a sealed compartment's, as `Viewer::sees_unowned` has it. Before,
//! `Whose::Outside` was every routine's, so a sealed compartment's routine
//! was handed open work's rows (`itm_01M9ZYHZ8NNRKSF1R73Y8ETNDE`,
//! `waves/active #20129`).
//!
//! A helper or a handoff outside projects is placed by its nearest parent
//! in a project, open or sealed: under an open project's thread it is that
//! project's work, never every routine's. Only a thread with no project
//! anywhere in its lineage, as `reaching_of` walks it, is outside projects.
//!
//! `itm_01M9MPAAH59YXNK2CZ6Q14D03X` (`#8442 L-A`);
//! `itm_01M9N3R8J17X9JWETTYTV6ETXW` (`#8674 L4`);
//! `itm_01M9ZYHZ8NNRKSF1R73Y8ETNDE` (`#20129`).
//!
//! Run with `cargo test -p pill-record --test sealed_things sealed_row_thread_reach::`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

/// A page's content, kept by the hub: the record holds its hash.
const BLOB: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
const BLOB_2: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const CONTEXT: &str = "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.";

// Every routine scope a row is checked against, by name: the workspace,
// the open `launch` and `marketing`, and the sealed `client_a`,
// `client_a2` (Vault A) and `client_b` (Vault B), as [`scopes`] lists them.

/// The open routines: the workspace's and each open project's. Work outside
/// projects sets off these alone.
const OPEN: &[&str] = &["workspace", "launch", "marketing"];
const NOBODY: &[&str] = &[];

struct Projects {
    /// Open.
    launch: ProjectId,
    /// Open.
    marketing: ProjectId,
    /// Sealed in Vault A.
    client_a: ProjectId,
    /// Sealed in Vault A beside `client_a`.
    client_a2: ProjectId,
    /// Sealed in Vault B.
    client_b: ProjectId,
}

/// The five projects, all open until [`seal`] runs: rows are made first,
/// as any thread makes them, and the walls go up after, so what is
/// checked is where a routine sees the row, not whether it could be made.
fn projects(w: &mut World) -> Projects {
    Projects {
        launch: w.project("Spring launch"),
        marketing: w.project("Marketing"),
        client_a: w.project("Client A"),
        client_a2: w.project("Client A, second matter"),
        client_b: w.project("Client B"),
    }
}

fn vault(w: &mut World, projects: &[&ProjectId], name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
}

/// Client A and its second matter in Vault A, Client B in Vault B.
fn seal(w: &mut World, p: &Projects) {
    vault(w, &[&p.client_a, &p.client_a2], "Vault A");
    vault(w, &[&p.client_b], "Vault B");
}

fn scopes(p: &Projects) -> [(&'static str, Scope); 6] {
    let of = |project: &ProjectId| Scope::Project { project: project.clone() };
    [
        ("workspace", Scope::Workspace),
        ("launch", of(&p.launch)),
        ("client_a", of(&p.client_a)),
        ("client_b", of(&p.client_b)),
        ("client_a2", of(&p.client_a2)),
        ("marketing", of(&p.marketing)),
    ]
}

/// A helper of `root`, started by the member, in `project` or outside any.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// The three kinds of straddler: an open project's helper under a sealed
/// root, a sealed project's helper under an open root, and a sealed
/// project's helper under another vault's root. Made while all is open.
fn straddlers(w: &mut World, p: &Projects) -> Vec<(&'static str, ThreadId)> {
    let sealed_root = w.thread(Some(&p.client_a), "Clause review");
    let open_root = w.thread(Some(&p.launch), "Print run");
    let other_vault_root = w.thread(Some(&p.client_b), "Client B's audit");
    let open_under_sealed = helper_of(w, &sealed_root, Some(&p.launch), "Spring launch, from Client A");
    let sealed_under_open = helper_of(w, &open_root, Some(&p.client_a), "Client A, from the print run");
    let across_vaults = helper_of(w, &other_vault_root, Some(&p.client_a), "Client A, from Client B");
    vec![
        ("open project's thread under a sealed root", open_under_sealed),
        ("sealed project's thread under an open root", sealed_under_open),
        ("sealed project's thread under another vault's root", across_vaults),
    ]
}

// ------------------------------------------------------------- commands

fn ask(thread: Option<&ThreadId>, item: Option<&ItemId>, title: &str) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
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
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: Brief { context: CONTEXT.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn page(project: Option<&ProjectId>, thread: Option<&ThreadId>, title: &str) -> Command {
    Command::PageCreate(PageCreate { retention_sources: Default::default(), id: None, project: project.cloned(), thread: thread.cloned(), title: title.into(), kind: "markdown".into(), content: None, blob: BLOB.into(), inline: false })
}

fn version(page: &PageId) -> Command {
    Command::PageAddVersion(PageAddVersion { retention_sources: Default::default(), page: page.clone(), content: None, blob: BLOB_2.into() })
}

fn note(page: &PageId, body: &str) -> Command {
    Command::NoteAdd(NoteAdd { retention_sources: Default::default(), id: None, page: page.clone(), version: None, anchor: String::new(), kind: NoteKind::Text, body: body.into() })
}

/// An item under no outcome that `thread` owes.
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
        holder: None,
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

/// An item `thread` owes, about the thing `key`: it links them.
fn owed_about(thread: &ThreadId, title: &str, key: &str) -> ItemFile {
    ItemFile { things: vec![about(key)], ..owed_by(thread, title) }
}

/// The member says `item` is about a new thing, `key`; the event's seq.
fn link_thing(w: &mut World, item: &ItemId, key: &str) -> u64 {
    let thing: ThingId = made(&w.ok(w.member(), Command::ThingUpsert(ThingUpsert { id: None, key: key.into(), kind: String::new(), source: String::new(), title: None, url: None, state: None, version: None, project: None })));
    seq_of(&w.ok(w.member(), Command::ThingLink(ThingLink { item: item.clone(), thing, relation: String::new() })), EventKind::ThingLinked)
}

fn wake(w: &World, item: &ItemId) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: Some(w.now + 3_600_000), event: None })
}

fn pr(number: u64, item: Option<&ItemId>, thread: Option<&ThreadId>) -> Command {
    Command::PrLink(PrLinkAdd { id: None, repo: "studio/site".into(), number, url: String::new(), git_account: None, item: item.cloned(), thread: thread.cloned() })
}

fn notice(project: Option<&ProjectId>, thread: Option<&ThreadId>) -> Command {
    Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Something happened.".into(), key: None, project: project.cloned(), thread: thread.cloned(), supersedes: Vec::new() })
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A store's file in the temp dir, removed (with SQLite's side files) once
/// the test ends, a failing one included.
struct TempDb(std::path::PathBuf);

impl TempDb {
    fn new(path: std::path::PathBuf) -> Self {
        let db = Self(path);
        db.remove();
        db
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut file = self.0.clone().into_os_string();
            file.push(suffix);
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}

impl std::ops::Deref for TempDb {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl AsRef<std::path::Path> for TempDb {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

/// A fresh store on a file, for rows written as an older record keeps them.
fn on_disk(label: &str) -> (World, TempDb) {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pill-row-reach-{label}-{}-{run}.db", std::process::id()));
    let path = TempDb::new(path);
    (World::with(pill_record::SqliteStore::open(&path).expect("a store on a file opens")), path)
}

/// Runs `sql` on row `id` (its one parameter), behind the record's back,
/// as an older record keeps the row.
fn rewrite(path: &std::path::Path, sql: &str, id: &str) {
    let raw = rusqlite::Connection::open(path).expect("the store's file opens");
    assert_eq!(raw.execute(sql, [id]).unwrap(), 1, "the row is there to change");
}

/// An item in no project owed by nobody (the workspace's), as a record from
/// before every item had a project or an owing thread keeps it: `item`,
/// its owner written out.
fn unown(w: &World, path: &std::path::Path, item: &ItemId) {
    rewrite(path, "UPDATE r_item SET thread = NULL, project = NULL, body = json_set(body, '$.thread', json('null'), '$.project', json('null')) WHERE id = ?1", item.as_str());
    let row = w.store.find::<Item>(item.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (None, None), "the premise: an item in no project owed by nobody");
}

/// The studio's one Git account: every link takes it.
fn git_account(w: &mut World) {
    w.ok(
        w.member(),
        Command::GitAccountAdd(GitAccountAdd {
            id: None,
            forge: Forge::Github,
            host: "github.com".into(),
            base_url: None,
            login: "studio".into(),
            sign_in: GitSignIn::App { secret_ref: "git/github".into(), how: GitAuth::Token },
            token: None,
        }),
    );
}

/// The seq of the one event of `kind` a command made.
fn seq_of(applied: &Applied, kind: EventKind) -> u64 {
    let found = events_of(&applied.events, kind);
    assert_eq!(found.len(), 1, "one {kind:?}: {:?}", applied.events);
    found[0].seq
}

/// Sends `command` as `by`, giving the row it made and the seq of its
/// `kind` event.
fn act<T: std::str::FromStr>(w: &mut World, by: Actor, command: Command, kind: EventKind) -> (T, u64)
where
    T::Err: std::fmt::Debug,
{
    let applied = w.ok(by, command);
    (made(&applied), seq_of(&applied, kind))
}

fn file(w: &mut World, item: ItemFile) -> (ItemId, u64) {
    let applied = w.ok(w.member(), Command::ItemFile(item));
    let item = match &applied.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    };
    (item, seq_of(&applied, EventKind::ItemFiled))
}

// ------------------------------------------------------------- checking

fn on_event(w: &mut World, scope: Scope, event: &str) -> RoutineId {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let when = RoutineWhen::On { event: event.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope, name: format!("Watch {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

fn set_off(w: &mut World, routine: &RoutineId, event: &str, seq: u64) -> Result<Applied, Rejected> {
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine: routine.clone(),
        event: event.into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// How a refusal is read: as out of the routine's reach alone
/// (`event_in_reach`), or also as a routine's own doing (invariant 9,
/// `cause_of`, which fails closed on an acting thread that is gone).
#[derive(Clone, Copy, PartialEq)]
enum Refusal {
    OutOfReach,
    OutOfReachOrNotAllowed,
}

/// Every mismatch, kept so one run tells all of them.
#[derive(Default)]
struct Misses(Vec<String>);

impl Misses {
    /// Sets off a fresh routine of each scope on event `seq`: those named
    /// in `sees` run, every other refuses it as out of its reach.
    fn check(&mut self, w: &mut World, p: &Projects, what: &str, event: &str, seq: u64, sees: &[&str]) {
        self.check_as(w, p, what, event, seq, sees, Refusal::OutOfReach);
    }

    #[allow(clippy::too_many_arguments)]
    fn check_as(&mut self, w: &mut World, p: &Projects, what: &str, event: &str, seq: u64, sees: &[&str], refusal: Refusal) {
        for (name, scope) in scopes(p) {
            let routine = on_event(w, scope, event);
            let got = set_off(w, &routine, event, seq);
            let want = sees.contains(&name);
            let expected = format!("no event {seq} is in the record");
            let ok = match (&got, want) {
                (Ok(applied), true) => matches!(applied.output, Output::Created { .. }),
                (Err(Rejected::Invalid { reason }), false) => *reason == expected,
                (Err(Rejected::NotAllowed { .. }), false) => refusal == Refusal::OutOfReachOrNotAllowed,
                _ => false,
            };
            if !ok {
                let got = match &got {
                    Ok(applied) => format!("{:?}", applied.output),
                    Err(rejected) => format!("{rejected:?}"),
                };
                self.0.push(format!("{what} ({event} {seq}): the {name} routine should {}; got {got}", if want { "run" } else { "find it out of reach" }));
            }
        }
    }

    fn none(self) {
        assert!(self.0.is_empty(), "{} mismatches:\n{}", self.0.len(), self.0.join("\n"));
    }
}

// ------------------------------------------------------------- straddlers

/// A straddler's ask, page, page version, note, owed item, wake on it and
/// link each set off no routine at all: not its own project's, not its
/// root's, not the workspace's. Before, each was placed by its project
/// alone (`ask.project`, `page.project`, `note.project`, `item.project`,
/// `link.project`), so an open project's straddler set off its project's
/// routines and the workspace's, and a sealed one its project's.
#[test]
fn a_straddlers_rows_set_off_no_routine() {
    let mut w = World::new();
    let p = projects(&mut w);
    let member = w.member();
    git_account(&mut w);
    let mut rows: Vec<(String, &'static str, u64)> = Vec::new();
    for (n, (who, straddler)) in straddlers(&mut w, &p).into_iter().enumerate() {
        let by = World::agent(&straddler);
        let (_, raised): (AskId, u64) = act(&mut w, by.clone(), ask(None, None, &format!("Ship the notes, {n}?")), EventKind::AskRaised);
        let (its_page, created): (PageId, u64) = act(&mut w, by.clone(), page(None, None, &format!("plan-{n}.md")), EventKind::PageCreated);
        let versioned = seq_of(&w.ok(by.clone(), version(&its_page)), EventKind::PageVersionAdded);
        let (_, noted): (NoteId, u64) = act(&mut w, by.clone(), note(&its_page, "Tighten the intro."), EventKind::NoteAdded);
        let (_, member_noted): (NoteId, u64) = act(&mut w, member.clone(), note(&its_page, "And the outro."), EventKind::NoteAdded);
        let (item, filed) = file(&mut w, owed_by(&straddler, &format!("Proof the straddler's copy {n}")));
        let wake_on = wake(&w, &item);
        let (_, woken): (WakeId, u64) = act(&mut w, member.clone(), wake_on, EventKind::WakeSet);
        let (_, linked): (PrLinkId, u64) = act(&mut w, by.clone(), pr(100 + n as u64, None, None), EventKind::PrLinked);
        let (_, item_linked): (PrLinkId, u64) = act(&mut w, member.clone(), pr(200 + n as u64, Some(&item), None), EventKind::PrLinked);
        let (_, asked_of_item): (AskId, u64) = act(&mut w, member.clone(), ask(None, Some(&item), &format!("May the straddler's copy {n} go?")), EventKind::AskRaised);
        for (what, event, seq) in [
            ("its ask", "ask.raised", raised),
            ("its page", "page.created", created),
            ("its page's new version", "page.version_added", versioned),
            ("its note on its page", "note.added", noted),
            ("the member's note on its page", "note.added", member_noted),
            ("the item it owes", "item.filed", filed),
            ("a wake on the item it owes", "wake.set", woken),
            ("its pull request", "pr.linked", linked),
            ("a pull request on the item it owes", "pr.linked", item_linked),
            ("the member's ask about the item it owes", "ask.raised", asked_of_item),
        ] {
            rows.push((format!("{who}: {what}"), event, seq));
        }
    }
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &what, event, seq, NOBODY);
    }
    misses.none();
}

/// A straddler's page placed in another thread of its own project (or a
/// version it adds to that thread's page) is still its work: every thread
/// that wrote a version is a side, so neither sets off a routine, nor
/// does a member's note on such a page. Before, the page named only its
/// project and the worker's thread, so it read as that project's.
#[test]
fn a_page_a_straddler_wrote_in_another_thread_sets_off_no_routine() {
    let mut w = World::new();
    let p = projects(&mut w);
    let member = w.member();
    let mut rows: Vec<(String, &'static str, u64)> = Vec::new();
    for (n, (who, straddler)) in straddlers(&mut w, &p).into_iter().enumerate() {
        let own = w.store.find::<Thread>(straddler.as_str()).unwrap().unwrap().project.expect("a straddler with a project");
        let worker = w.thread(Some(&own), &format!("A worker beside straddler {n}"));
        let by = World::agent(&straddler);
        // Written into the worker's thread.
        let (placed, created): (PageId, u64) = act(&mut w, by.clone(), page(None, Some(&worker), &format!("aside-{n}.md")), EventKind::PageCreated);
        let placed_row = w.store.find::<Page>(placed.as_str()).unwrap().unwrap();
        assert_eq!((placed_row.project.as_ref(), placed_row.thread.as_ref()), (Some(&own), Some(&worker)), "{who}: the page is the worker's");
        // A version added to the worker's own page.
        let (theirs, _): (PageId, u64) = act(&mut w, World::agent(&worker), page(None, None, &format!("worker-{n}.md")), EventKind::PageCreated);
        let versioned = seq_of(&w.ok(by.clone(), version(&theirs)), EventKind::PageVersionAdded);
        // The member's notes on each.
        let (_, noted): (NoteId, u64) = act(&mut w, member.clone(), note(&placed, "Who wrote this?"), EventKind::NoteAdded);
        let (_, noted_version): (NoteId, u64) = act(&mut w, member.clone(), note(&theirs, "And this version?"), EventKind::NoteAdded);
        for (what, event, seq) in [
            ("its page in a worker's thread", "page.created", created),
            ("its version of a worker's page", "page.version_added", versioned),
            ("the member's note on its page in a worker's thread", "note.added", noted),
            ("the member's note on a worker's page it versioned", "note.added", noted_version),
        ] {
            rows.push((format!("{who}: {what}"), event, seq));
        }
    }
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &what, event, seq, NOBODY);
    }
    misses.none();
}

/// Who made a row is a side of it even when it names another thread: an
/// ask a thread raises for a helper it started in another open project is
/// open work across both, and a straddler's note on its project's page
/// sets off no routine.
#[test]
fn the_thread_that_made_a_row_is_a_side_of_it() {
    let mut w = World::new();
    let p = projects(&mut w);
    let member = w.member();
    let writer = w.thread(Some(&p.launch), "The announcement");
    let helper = helper_of(&mut w, &writer, Some(&p.marketing), "Campaign copy, from the announcement");
    let (raised, for_helper): (AskId, u64) = act(&mut w, World::agent(&writer), ask(Some(&helper), None, "Ship the campaign copy?"), EventKind::AskRaised);
    let row = w.ask(&raised);
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&p.marketing), Some(&helper)), "the helper's ask, in its project");
    assert_eq!(row.raised.by, World::agent(&writer), "raised by the writer");

    let straddler = straddlers(&mut w, &p).remove(0).1;
    let (launch_page, _): (PageId, u64) = act(&mut w, member.clone(), page(Some(&p.launch), None, "launch-plan.md"), EventKind::PageCreated);
    let (noted, by_straddler): (NoteId, u64) = act(&mut w, World::agent(&straddler), note(&launch_page, "Move the date."), EventKind::NoteAdded);
    let row = w.store.find::<Note>(noted.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&p.launch), None), "the note is on the project's page");
    assert_eq!(row.by, Some(World::agent(&straddler)), "added by the straddler");
    seal(&mut w, &p);

    let mut misses = Misses::default();
    misses.check(&mut w, &p, "an ask raised for a helper in another open project", "ask.raised", for_helper, &["workspace"]);
    misses.check(&mut w, &p, "a straddler's note on its project's page", "note.added", by_straddler, NOBODY);
    misses.none();
}

/// A notice the member points at a straddler, or at an open thread from a
/// sealed project, sets off no routine: before, its project won.
#[test]
fn a_members_notice_across_a_wall_sets_off_no_routine() {
    let mut w = World::new();
    let p = projects(&mut w);
    let straddler = straddlers(&mut w, &p).remove(0).1;
    let home = w.thread(None, "Errands");
    let at_straddler = seq_of(&w.ok(w.member(), notice(Some(&p.launch), Some(&straddler))), EventKind::NoticePosted);
    let across = seq_of(&w.ok(w.member(), notice(Some(&p.client_a), Some(&home))), EventKind::NoticePosted);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    misses.check(&mut w, &p, "the member's notice at a straddler in its own project", "notice.posted", at_straddler, NOBODY);
    misses.check(&mut w, &p, "the member's notice at an open thread, in a sealed project", "notice.posted", across, NOBODY);
    misses.none();
}

// ------------------------------------------------------- across a wall

/// A link or an ask whose sides sit on two walls, or name a sealed
/// helper's item, is placed by all of them: across a wall, by no routine;
/// a sealed helper's item outside projects, by its compartment's project.
#[test]
fn a_row_naming_sides_on_two_walls_sets_off_no_routine() {
    let mut w = World::new();
    let p = projects(&mut w);
    let member = w.member();
    git_account(&mut w);
    let outcome = w.outcome(&p.launch, "Ship");
    let (launch_item, _) = file(&mut w, item_under(&outcome, "Proof the launch copy"));
    let client_worker = w.thread(Some(&p.client_a), "Clause 9");
    let client_root = w.thread(Some(&p.client_a), "Client A's filings");
    let sealed_helper = helper_of(&mut w, &client_root, None, "Errands for Client A");
    let (helper_item, _) = file(&mut w, owed_by(&sealed_helper, "Post Client A's filing"));
    let home = w.thread(None, "Errands");

    let (_, cross_link): (PrLinkId, u64) = act(&mut w, member.clone(), pr(300, Some(&launch_item), Some(&client_worker)), EventKind::PrLinked);
    let (_, home_link): (PrLinkId, u64) = act(&mut w, member.clone(), pr(301, Some(&helper_item), Some(&home)), EventKind::PrLinked);
    let (_, helper_ask): (AskId, u64) = act(&mut w, member.clone(), ask(None, Some(&helper_item), "May the filing go?"), EventKind::AskRaised);
    seal(&mut w, &p);

    let mut misses = Misses::default();
    misses.check(&mut w, &p, "a link on an open item and a sealed thread", "pr.linked", cross_link, NOBODY);
    misses.check(&mut w, &p, "a link on a sealed helper's item and an open thread", "pr.linked", home_link, NOBODY);
    misses.check(&mut w, &p, "the member's ask about a sealed helper's item", "ask.raised", helper_ask, &["client_a"]);
    misses.none();
}

// ------------------------------------------------------- held and gone

// The channel setup the assistant tests use: the built-in iMessage line,
// the member's own, with his assistant on it.

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn imessage(w: &mut World) {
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
}

/// The member's own assistant, opened by his first message on his line.
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// The owner's assistant asking about an open project's item: the item's
/// project no longer wins over the held conversation that raised it.
#[test]
fn the_owners_assistants_ask_on_an_open_item_sets_off_no_routine() {
    let mut w = World::new();
    imessage(&mut w);
    let p = projects(&mut w);
    let assistant = owners_assistant(&mut w);
    let outcome = w.outcome(&p.launch, "Ship");
    let (launch_item, _) = file(&mut w, item_under(&outcome, "Proof the launch copy"));
    let (raised, seq): (AskId, u64) = act(&mut w, World::agent(&assistant), ask(None, Some(&launch_item), "May the copy go?"), EventKind::AskRaised);
    assert_eq!(w.ask(&raised).project.as_ref(), Some(&p.launch), "shown in the item's project");
    seal(&mut w, &p);
    let mut misses = Misses::default();
    misses.check(&mut w, &p, "the owner's assistant's ask on an open item", "ask.raised", seq, NOBODY);
    misses.none();
}

/// Rows of an open project's thread that is gone are placed by no one: a
/// member's (an ask, a page, an item it owes, a link) read as out of
/// reach, never as their project's; the thread's own are refused too.
#[test]
fn a_removed_threads_rows_set_off_no_routine() {
    let mut w = World::new();
    let p = projects(&mut w);
    let member = w.member();
    git_account(&mut w);
    let worker = w.thread(Some(&p.launch), "The announcement");
    let by = World::agent(&worker);
    let mut its_own: Vec<(&str, &str, u64)> = Vec::new();
    let (_, s): (AskId, u64) = act(&mut w, by.clone(), ask(None, None, "Ship the notes?"), EventKind::AskRaised);
    its_own.push(("its ask", "ask.raised", s));
    let (_, s): (PageId, u64) = act(&mut w, by.clone(), page(None, None, "plan.md"), EventKind::PageCreated);
    its_own.push(("its page", "page.created", s));
    let (_, s): (PrLinkId, u64) = act(&mut w, by.clone(), pr(400, None, None), EventKind::PrLinked);
    its_own.push(("its pull request", "pr.linked", s));

    let mut members: Vec<(&str, &str, u64)> = Vec::new();
    let (_, s): (AskId, u64) = act(&mut w, member.clone(), ask(Some(&worker), None, "Ship the copy?"), EventKind::AskRaised);
    members.push(("the member's ask for it", "ask.raised", s));
    let (_, s): (PageId, u64) = act(&mut w, member.clone(), page(None, Some(&worker), "brief.md"), EventKind::PageCreated);
    members.push(("the member's page in it", "page.created", s));
    let (_, s) = file(&mut w, owed_by(&worker, "Proof the announcement"));
    members.push(("an item it owes", "item.filed", s));
    let (_, s): (PrLinkId, u64) = act(&mut w, member.clone(), pr(401, None, Some(&worker)), EventKind::PrLinked);
    members.push(("the member's pull request on it", "pr.linked", s));

    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: worker.clone() }.into()));
    assert!(w.store.find::<Thread>(worker.as_str()).unwrap().is_none(), "the thread is gone");
    let mut misses = Misses::default();
    for (what, event, seq) in its_own {
        misses.check_as(&mut w, &p, what, event, seq, NOBODY, Refusal::OutOfReachOrNotAllowed);
    }
    for (what, event, seq) in members {
        misses.check(&mut w, &p, what, event, seq, NOBODY);
    }
    misses.none();
}

/// What is written of an item once the thread that owes it is gone is its
/// project's alone, as `Viewer::sees_item` reads the item: it sets off the
/// routines any of that project's work does, wherever the owner was as it
/// went. What was written while the owner was there, or as it went, never
/// does. An ask about the item, a note on it and a pull request tied to it
/// are no item's events: each reads the owner it names as gone, and sets off
/// no routine whenever it was written.
#[test]
fn an_item_whose_owner_is_gone_sets_off_its_projects_routines_from_then_on() {
    for sealed_owner in [false, true] {
        let what = if sealed_owner { "an owner removed behind a wall" } else { "an open owner removed" };
        let (mut w, path) = on_disk("gone-owner");
        let p = projects(&mut w);
        let member = w.member();
        git_account(&mut w);
        let owner = w.discussion(&p.launch, "The announcement");
        let about_banner = w.ok(member.clone(), Command::ItemFile(owed_about(&owner, "Proof the announcement", "launch-banner")));
        let item = match &about_banner.output {
            Output::Filed { item, .. } => item.clone(),
            other => panic!("filing gave {other:?}"),
        };
        let (filed, linked) = (seq_of(&about_banner, EventKind::ItemFiled), seq_of(&about_banner, EventKind::ThingLinked));
        let (plan, _): (PageId, u64) = act(&mut w, member.clone(), page(Some(&p.launch), None, "plan.md"), EventKind::PageCreated);
        seal(&mut w, &p);
        if sealed_owner {
            w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: owner.clone(), project: Some(p.client_a.clone()) }));
        }
        let wake_on = wake(&w, &item);
        let (_, woken): (WakeId, u64) = act(&mut w, member.clone(), wake_on, EventKind::WakeSet);
        w.ok(member.clone(), Command::ThreadRemove(OnThread { thread: owner.clone() }.into()));
        let row = w.item(&item);
        assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&p.launch), Some(&owner)), "{what}: the premise: its project's, still naming it");

        w.pass(60_000);
        let wake_on = wake(&w, &item);
        let (_, woken_after): (WakeId, u64) = act(&mut w, member.clone(), wake_on, EventKind::WakeSet);
        let linked_after = link_thing(&mut w, &item, "launch-poster");
        let (_, asked): (AskId, u64) = act(&mut w, member.clone(), ask(None, Some(&item), "May the announcement go?"), EventKind::AskRaised);
        let (_, tied): (PrLinkId, u64) = act(&mut w, member.clone(), pr(600, Some(&item), None), EventKind::PrLinked);
        // No command puts a note on an item now: one is, as the record may
        // keep it, beside the same note on none.
        let (_, noted): (NoteId, u64) = act(&mut w, member.clone(), note(&plan, "Tighten the intro."), EventKind::NoteAdded);
        let (on_item, noted_on_it): (NoteId, u64) = act(&mut w, member.clone(), note(&plan, "And the outro."), EventKind::NoteAdded);
        rewrite(&path, &format!("UPDATE r_note SET body = json_set(body, '$.item', '{item}') WHERE id = ?1"), on_item.as_str());
        assert_eq!(w.store.find::<Note>(on_item.as_str()).unwrap().unwrap().item.as_ref(), Some(&item), "{what}: the premise: a note on the item");
        let closed = seq_of(&w.close(&item, "Done."), EventKind::ItemClosed);
        let mut misses = Misses::default();
        for (row, event, seq, sees) in [
            ("filed while it was there", "item.filed", filed, NOBODY),
            ("a thing linked while it was there", "thing.linked", linked, NOBODY),
            ("a wake set while it was there", "wake.set", woken, NOBODY),
            ("a wake set once it was gone", "wake.set", woken_after, &["workspace", "launch"][..]),
            ("a thing linked once it was gone", "thing.linked", linked_after, &["workspace", "launch"][..]),
            ("closed once it was gone", "item.closed", closed, &["workspace", "launch"][..]),
            ("an ask raised about it once it was gone", "ask.raised", asked, NOBODY),
            ("a pull request tied to it once it was gone", "pr.linked", tied, NOBODY),
            ("a note on it once it was gone", "note.added", noted_on_it, NOBODY),
            ("a note beside it, on no item", "note.added", noted, &["workspace", "launch"][..]),
        ] {
            misses.check(&mut w, &p, &format!("{what}: {row}"), event, seq, sees);
        }
        misses.none();
    }
}

/// In no project, an item whose owner is gone is nobody's: what is written of
/// it sets off no routine, whenever it was written, the workspace's no more
/// than any project's. The same item, its owner there, sets off the open ones.
#[test]
fn an_item_in_no_project_whose_owner_is_gone_sets_off_no_routine() {
    for goes in [false, true] {
        let what = if goes { "its owner gone" } else { "its owner there" };
        let sees = if goes { NOBODY } else { OPEN };
        let mut w = World::new();
        let p = projects(&mut w);
        let owner = w.thread(None, "Errands");
        let (item, filed) = file(&mut w, owed_by(&owner, "Book the van"));
        seal(&mut w, &p);
        if goes {
            w.ok(w.member(), Command::ThreadRemove(OnThread { thread: owner.clone() }.into()));
        }
        let row = w.item(&item);
        assert_eq!((row.project.as_ref(), row.thread.as_ref()), (None, Some(&owner)), "{what}: the premise: in no project, naming its owner");
        w.pass(60_000);
        let wake_on = wake(&w, &item);
        let member = w.member();
        let (_, woken): (WakeId, u64) = act(&mut w, member, wake_on, EventKind::WakeSet);
        let closed = seq_of(&w.close(&item, "Done."), EventKind::ItemClosed);
        let mut misses = Misses::default();
        for (row, event, seq) in [("filed", "item.filed", filed), ("a wake set after", "wake.set", woken), ("closed after", "item.closed", closed)] {
            misses.check(&mut w, &p, &format!("{what}: {row}"), event, seq, sees);
        }
        misses.none();
    }
}

// --------------------------------------------- what an item's event names

/// An item of `outcome`'s project, owed by no thread, that `from` reported.
fn reported_by(outcome: &OutcomeId, title: &str, from: SourceOf) -> ItemFile {
    ItemFile { source: Some(from), ..item_under(outcome, title) }
}

/// The close of an open project's item is told to each source of it, and
/// each telling (`item.source_told`) sets off only a routine whose work sees
/// that source: never one across a wall, held from work, or gone. The close
/// itself (`item.closed`) still sets off the project's routines.
#[test]
fn a_source_told_of_a_close_sets_off_only_routines_that_see_it() {
    let mut w = World::new();
    imessage(&mut w);
    let p = projects(&mut w);
    let assistant = owners_assistant(&mut w);
    let outcome = w.outcome(&p.launch, "Ship");
    let [stays, moves, goes] = ["Stays", "Moves", "Goes"].map(|title| w.discussion(&p.launch, title));
    let elsewhere = w.discussion(&p.marketing, "Elsewhere");
    let thread = |thread: &ThreadId| SourceOf::Thread { thread: thread.clone() };
    let owner = match w.member() {
        Actor::Member { member } => SourceOf::Member { member },
        other => panic!("the member is {other:?}"),
    };
    let here: &[&str] = &["workspace", "launch"];
    let items: Vec<(&str, ItemId, &[&str])> = [
        ("a thread of its project", thread(&stays), here),
        ("a thread of another open project", thread(&elsewhere), here),
        ("the member", owner, here),
        ("a thread behind a wall since", thread(&moves), NOBODY),
        ("a thread gone since", thread(&goes), NOBODY),
        ("the owner's assistant", thread(&assistant), NOBODY),
    ]
    .into_iter()
    .map(|(what, from, sees)| (what, file(&mut w, reported_by(&outcome, what, from)).0, sees))
    .collect();
    seal(&mut w, &p);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: moves.clone(), project: Some(p.client_a.clone()) }));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: goes.clone() }.into()));
    let mut misses = Misses::default();
    for (what, item, sees) in items {
        let closed = w.close(&item, "Done.");
        misses.check(&mut w, &p, &format!("closed, reported by {what}"), "item.closed", seq_of(&closed, EventKind::ItemClosed), here);
        misses.check(&mut w, &p, &format!("told: {what}"), "item.source_told", seq_of(&closed, EventKind::SourceTold), sees);
    }
    misses.none();
}

/// What a routine is told of an item's event, and of a wake's, names no
/// thread and no source its work does not see, wherever the detail holds the
/// id: only that goes, and all else is told as it was. A routine that sees
/// the thread is told the whole of it, and another kind of row's event is
/// never touched.
#[test]
fn an_items_event_names_a_routine_no_thread_it_does_not_see() {
    let mut w = World::new();
    let p = projects(&mut w);
    let outcome = w.outcome(&p.launch, "Ship");
    let [stays, moves, goes] = ["Stays", "Moves", "Goes"].map(|title| w.discussion(&p.launch, title));
    let (item, _) = file(&mut w, item_under(&outcome, "Proof the launch copy"));
    let claimed = w.claim(&moves, &item, 60 * 60_000).unwrap();
    let claimed = claimed.events.iter().find(|e| e.kind == EventKind::ItemClaimed).cloned().expect("it is claimed");
    let launch = on_event(&mut w, Scope::Project { project: p.launch.clone() }, "item.claimed");
    let client_a = on_event(&mut w, Scope::Project { project: p.client_a.clone() }, "item.claimed");
    let told = |w: &World, routine: &RoutineId, event: &Event| w.store.event_told_to_routine(routine, event).unwrap();
    assert_eq!(claimed.detail["thread"], json!(moves), "the premise: it names who claimed it");
    assert_eq!(told(&w, &launch, &claimed), claimed.detail, "told whole while its work sees the thread");

    seal(&mut w, &p);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: moves.clone(), project: Some(p.client_a.clone()) }));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: goes.clone() }.into()));
    let mut without = claimed.detail.clone();
    without.as_object_mut().unwrap().remove("thread");
    assert!(without["lease_until"].is_i64(), "the premise: it says more: {without}");
    assert_eq!(told(&w, &launch, &claimed), without, "the walled thread alone is left out");
    assert_eq!(told(&w, &client_a, &claimed), claimed.detail, "its own side is told it");

    let by = |thread: &ThreadId| json!({ "kind": "thread", "thread": thread });
    let on = |kind: RowKind, detail: Value| Event { row: RowRef::new(kind, item.as_str()), detail, ..claimed.clone() };
    for (what, given, want) in [
        ("who had it before", json!({ "thread": stays, "took_over_from": moves }), json!({ "thread": stays })),
        ("who closed it", json!({ "proof": { "kind": "manual", "note": "Done.", "by": by(&moves) }, "round": 0 }), json!({ "proof": { "kind": "manual", "note": "Done.", "by": { "kind": "thread" } }, "round": 0 })),
        ("one that is gone", json!({ "thread": goes, "why": "its thread ended" }), json!({ "why": "its thread ended" })),
        ("in a list", json!({ "told": [moves, stays] }), json!({ "told": [stays] })),
        ("a walled source", json!({ "source": by(&moves), "rule": "same", "note": null }), json!({ "rule": "same", "note": null })),
        ("a walled source told", json!({ "source": by(&moves), "reported_at": 5 }), json!({})),
        ("a source it sees", json!({ "source": by(&stays), "reported_at": 5 }), json!({ "source": by(&stays), "reported_at": 5 })),
        ("a source of no kind it knows", json!({ "source": { "kind": "comet", "id": 1 } }), json!({})),
    ] {
        for kind in [RowKind::Item, RowKind::Wake] {
            assert_eq!(told(&w, &launch, &on(kind, given.clone())), want, "{what}, on {kind:?}");
        }
        assert_eq!(told(&w, &launch, &on(RowKind::Outcome, given.clone())), given, "{what}, on another kind of row");
    }
    w.ok(w.member(), Command::RoutineRemove(OnRoutine { routine: launch.clone() }));
    assert_eq!(told(&w, &launch, &claimed), Value::Null, "a routine that is gone is told nothing");
}

/// An open owner's item goes on naming it into a sealed project: from there it
/// sets off that project's routines alone, never those of where it was.
#[test]
fn an_item_of_a_removed_owner_moved_behind_a_wall_sets_off_the_routines_there_alone() {
    let mut w = World::new();
    let p = projects(&mut w);
    let owner = w.thread(Some(&p.launch), "The announcement");
    let (item, _) = file(&mut w, owed_by(&owner, "Proof the announcement"));
    seal(&mut w, &p);
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: owner.clone() }.into()));
    w.ok(w.member(), Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(p.client_a.clone()), rank: None }));
    assert_eq!(w.item(&item).thread.as_ref(), Some(&owner), "the premise: kept");
    let closed = seq_of(&w.close(&item, "Done."), EventKind::ItemClosed);
    let mut misses = Misses::default();
    misses.check(&mut w, &p, "closed behind the wall", "item.closed", closed, &["client_a"]);
    misses.none();
}

/// What is written of an item as its owner goes, in that same change, is
/// written of the owner's work still: a claim let go of with it sets off no
/// routine.
#[test]
fn what_an_owners_removal_writes_of_its_item_sets_off_no_routine() {
    let mut w = World::new();
    let p = projects(&mut w);
    let owner = w.thread(Some(&p.launch), "The announcement");
    let (item, _) = file(&mut w, owed_by(&owner, "Proof the announcement"));
    w.claim(&owner, &item, 60 * 60_000).unwrap();
    seal(&mut w, &p);
    let went = w.ok(w.member(), Command::ThreadRemove(OnThread { thread: owner.clone() }.into()));
    let written: Vec<(String, u64)> = went.events.iter().filter(|e| e.row.kind == RowKind::Item && e.row.id == item.as_str()).map(|e| (e.kind.as_str().to_owned(), e.seq)).collect();
    assert!(!written.is_empty(), "the premise: its claim is let go of: {:?}", went.events);
    let mut misses = Misses::default();
    for (event, seq) in written {
        misses.check(&mut w, &p, "as its owner went", &event, seq, NOBODY);
    }
    misses.none();
}

// ------------------------------------------------------- positive controls

/// An ordinary open project's thread still sets off its project's
/// routines and the workspace's, and no other.
#[test]
fn an_open_projects_rows_still_set_off_its_routines() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let member = w.member();
    let worker = w.thread(Some(&p.launch), "The announcement");
    let by = World::agent(&worker);
    let (_, raised): (AskId, u64) = act(&mut w, by.clone(), ask(None, None, "Ship the notes?"), EventKind::AskRaised);
    let (its_page, created): (PageId, u64) = act(&mut w, by.clone(), page(None, None, "plan.md"), EventKind::PageCreated);
    let versioned = seq_of(&w.ok(by.clone(), version(&its_page)), EventKind::PageVersionAdded);
    let (_, noted): (NoteId, u64) = act(&mut w, by.clone(), note(&its_page, "Tighten the intro."), EventKind::NoteAdded);
    let (_, member_noted): (NoteId, u64) = act(&mut w, member.clone(), note(&its_page, "And the outro."), EventKind::NoteAdded);
    let (item, filed) = file(&mut w, owed_by(&worker, "Proof the announcement"));
    let wake_on = wake(&w, &item);
    let (_, woken): (WakeId, u64) = act(&mut w, member.clone(), wake_on, EventKind::WakeSet);
    let thing_linked = seq_of(&w.ok(member.clone(), Command::ItemFile(owed_about(&worker, "Check the launch banner", "launch-banner"))), EventKind::ThingLinked);
    let (_, linked): (PrLinkId, u64) = act(&mut w, by.clone(), pr(500, None, None), EventKind::PrLinked);
    let posted = seq_of(&w.ok(by.clone(), notice(None, None)), EventKind::NoticePosted);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in [
        ("its ask", "ask.raised", raised),
        ("its page", "page.created", created),
        ("its page's new version", "page.version_added", versioned),
        ("its note", "note.added", noted),
        ("the member's note on its page", "note.added", member_noted),
        ("the item it owes", "item.filed", filed),
        ("a wake on the item it owes", "wake.set", woken),
        ("a thing linked to an item it owes", "thing.linked", thing_linked),
        ("its pull request", "pr.linked", linked),
        ("its notice", "notice.posted", posted),
    ] {
        misses.check(&mut w, &p, &format!("an open worker: {what}"), event, seq, &["workspace", "launch"]);
    }
    misses.none();
}

/// A sealed project's thread, and a sealed helper outside projects, still
/// set off their own project's routines alone: never the workspace's, nor
/// another project's in the same vault.
#[test]
fn a_sealed_projects_rows_still_set_off_its_own_routines() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let member = w.member();
    let worker = w.thread(Some(&p.client_a), "Clause 9");
    let helper = helper_of(&mut w, &worker, None, "Errands for Clause 9");
    let mut rows: Vec<(String, &str, u64)> = Vec::new();
    for (n, (who, thread)) in [("a sealed worker", &worker), ("a sealed helper outside projects", &helper)].into_iter().enumerate() {
        let by = World::agent(thread);
        let (_, s): (AskId, u64) = act(&mut w, by.clone(), ask(None, None, &format!("File the clause, {n}?")), EventKind::AskRaised);
        rows.push((format!("{who}: its ask"), "ask.raised", s));
        let (its_page, s): (PageId, u64) = act(&mut w, by.clone(), page(None, None, &format!("clause-{n}.md")), EventKind::PageCreated);
        rows.push((format!("{who}: its page"), "page.created", s));
        let s = seq_of(&w.ok(by.clone(), version(&its_page)), EventKind::PageVersionAdded);
        rows.push((format!("{who}: its page's new version"), "page.version_added", s));
        // A note on a page outside projects is kept apart by design, so only
        // the worker's page (in Client A) is noted.
        if n == 0 {
            let (_, s): (NoteId, u64) = act(&mut w, member.clone(), note(&its_page, "Check the clause numbers."), EventKind::NoteAdded);
            rows.push((format!("{who}: the member's note on its page"), "note.added", s));
        }
        let (item, s) = file(&mut w, owed_by(thread, &format!("Sign clause copy {n}")));
        rows.push((format!("{who}: the item it owes"), "item.filed", s));
        let wake_on = wake(&w, &item);
        let (_, s): (WakeId, u64) = act(&mut w, member.clone(), wake_on, EventKind::WakeSet);
        rows.push((format!("{who}: a wake on the item it owes"), "wake.set", s));
        let s = seq_of(&w.ok(member.clone(), Command::ItemFile(owed_about(thread, &format!("Check exhibit {n}"), &format!("exhibit-{n}")))), EventKind::ThingLinked);
        rows.push((format!("{who}: a thing linked to an item it owes"), "thing.linked", s));
        // The helper's pull request is tied once Client A is sealed (below):
        // tied now, it would be pinned to the open wall the helper is on
        // before sealing, and so set off no routine once it is sealed
        // (`sealed_routine_pr_link_reach`).
        if n == 0 {
            let (_, s): (PrLinkId, u64) = act(&mut w, by.clone(), pr(600, None, None), EventKind::PrLinked);
            rows.push((format!("{who}: its pull request"), "pr.linked", s));
        }
    }
    seal(&mut w, &p);
    // A sealed helper's pull request, tied with an account kept for Client
    // A: pinned to Vault A, the wall the helper is on.
    let client_a_account: GitAccountId = made(&w.ok(
        member.clone(),
        Command::GitAccountAdd(GitAccountAdd {
            id: None,
            forge: Forge::Github,
            host: "github.com".into(),
            base_url: None,
            login: "client-a".into(),
            sign_in: GitSignIn::App { secret_ref: "git/client-a".into(), how: GitAuth::Token },
            token: None,
        }),
    ));
    let client_a_only = Reach { projects: ProjectReach::Only { projects: vec![p.client_a.clone()] }, ..Reach::nowhere() };
    w.ok(member.clone(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::GitAccount { git_account: client_a_account.clone() }, reach: Some(client_a_only), force: false }));
    let tie = Command::PrLink(PrLinkAdd { id: None, repo: "studio/site".into(), number: 601, url: String::new(), git_account: Some(client_a_account), item: None, thread: Some(helper.clone()) });
    let (helpers, s): (PrLinkId, u64) = act(&mut w, member.clone(), tie, EventKind::PrLinked);
    let pin = w.store.find::<PrLink>(helpers.as_str()).unwrap().unwrap().wall;
    let vault_a = w.store.find::<Project>(p.client_a.as_str()).unwrap().unwrap().compartment.expect("Client A is in Vault A");
    assert_eq!(pin, Some(WallPin::Sealed { compartment: vault_a }), "pinned to Vault A");
    rows.push(("a sealed helper outside projects: its pull request".into(), "pr.linked", s));
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &what, event, seq, &["client_a"]);
    }
    misses.none();
}

/// An open thread outside projects sets off the open routines alone (the
/// workspace's and each open project's) with what it makes outside
/// projects, never a sealed compartment's; and the workspace's and the
/// project's with what it makes on an open project's item. Work across
/// two open projects is the workspace's alone.
#[test]
fn open_rows_outside_or_across_projects_still_set_off_their_routines() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let home = w.thread(None, "Errands");
    let outcome = w.outcome(&p.launch, "Ship");
    let (launch_item, _) = file(&mut w, item_under(&outcome, "Proof the launch copy"));
    let marketer = w.thread(Some(&p.marketing), "The campaign");
    let by = World::agent(&home);
    let (_, raised): (AskId, u64) = act(&mut w, by.clone(), ask(None, None, "Book the van?"), EventKind::AskRaised);
    let (_, created): (PageId, u64) = act(&mut w, by.clone(), page(None, None, "errands.md"), EventKind::PageCreated);
    let (_, filed) = file(&mut w, owed_by(&home, "Book the van"));
    let (_, linked): (PrLinkId, u64) = act(&mut w, by.clone(), pr(700, None, None), EventKind::PrLinked);
    let (_, item_asked): (AskId, u64) = act(&mut w, by.clone(), ask(None, Some(&launch_item), "May the launch copy go?"), EventKind::AskRaised);
    let (_, item_linked): (PrLinkId, u64) = act(&mut w, by.clone(), pr(701, Some(&launch_item), None), EventKind::PrLinked);
    let (_, across): (AskId, u64) = act(&mut w, World::agent(&marketer), ask(None, Some(&launch_item), "May the campaign quote the launch copy?"), EventKind::AskRaised);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in [
        ("its ask", "ask.raised", raised),
        ("its page", "page.created", created),
        ("the item it owes", "item.filed", filed),
        ("its pull request", "pr.linked", linked),
    ] {
        misses.check(&mut w, &p, &format!("an open thread outside projects: {what}"), event, seq, OPEN);
    }
    misses.check(&mut w, &p, "an open thread outside projects: its ask on an open item", "ask.raised", item_asked, &["workspace", "launch"]);
    misses.check(&mut w, &p, "an open thread outside projects: its pull request on an open item", "pr.linked", item_linked, &["workspace", "launch"]);
    misses.check(&mut w, &p, "an open project's thread asking about another open project's item", "ask.raised", across, &["workspace"]);
    misses.none();
}

// ------------------------------------------- open helpers outside projects

/// A thread under `parent`, as `parent_as`, in `project` or outside any,
/// started by `by`: its id and the seq of its `thread.created`.
fn child_of(w: &mut World, by: Actor, parent: &ThreadId, parent_as: ParentAs, project: Option<&ProjectId>, title: &str) -> (ThreadId, u64) {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    let applied = w.ok(by, Command::ThreadCreate(create));
    (made(&applied), seq_of(&applied, EventKind::ThreadCreated))
}

/// A job of `thread`, started by the member: the seq of its `job.asked`.
fn job_of(w: &mut World, thread: &ThreadId) -> u64 {
    let started = w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }));
    seq_of(&started, EventKind::JobAsked)
}

/// `thread` waits for a printer `holder` took first: the seq of its
/// `queue.entered`.
fn queued(w: &mut World, holder: &ThreadId, thread: &ThreadId) -> u64 {
    let n = w.store.all::<Resource>().unwrap().len();
    // One every wall may wait for (`#7648` P2-3: a resource reaches who
    // takes it).
    let printer = w.resource_for_every_wall(&format!("Printer {n}"), 1);
    let take = |by: &ThreadId| Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(Runner::Thread { thread: by.clone() }), lease: None, amount: None });
    assert_eq!(w.ok(w.member(), take(holder)).output, Output::Started);
    let waits = w.ok(w.member(), take(thread));
    assert!(matches!(waits.output, Output::Queued { .. }), "{thread} waits: {:?}", waits.output);
    seq_of(&waits, EventKind::QueueEntered)
}

/// Every row `thread` makes, or the member makes for it, with the seq of
/// its `thread.created` first: (what, event, seq).
fn rows_of(w: &mut World, thread: &ThreadId, created: u64, holder: &ThreadId, n: u64) -> Vec<(&'static str, &'static str, u64)> {
    let member = w.member();
    let by = World::agent(thread);
    let mut rows = vec![("its thread", "thread.created", created)];
    let (_, s): (AskId, u64) = act(w, by.clone(), ask(None, None, &format!("Ship the helper's notes, {n}?")), EventKind::AskRaised);
    rows.push(("its ask", "ask.raised", s));
    let (its_page, s): (PageId, u64) = act(w, by.clone(), page(None, None, &format!("helper-{n}.md")), EventKind::PageCreated);
    rows.push(("its page", "page.created", s));
    rows.push(("its page's new version", "page.version_added", seq_of(&w.ok(by.clone(), version(&its_page)), EventKind::PageVersionAdded)));
    let (item, s) = file(w, owed_by(thread, &format!("Proof the helper's copy {n}")));
    rows.push(("the item it owes", "item.filed", s));
    let wake_on = wake(w, &item);
    let (_, s): (WakeId, u64) = act(w, member.clone(), wake_on, EventKind::WakeSet);
    rows.push(("a wake on the item it owes", "wake.set", s));
    let s = seq_of(&w.ok(member.clone(), Command::ItemFile(owed_about(thread, &format!("Check banner {n}"), &format!("banner-{n}")))), EventKind::ThingLinked);
    rows.push(("a thing linked to an item it owes", "thing.linked", s));
    let (_, s): (PrLinkId, u64) = act(w, by.clone(), pr(800 + n, None, None), EventKind::PrLinked);
    rows.push(("its pull request", "pr.linked", s));
    rows.push(("its notice", "notice.posted", seq_of(&w.ok(by.clone(), notice(None, None)), EventKind::NoticePosted)));
    rows.push(("its job", "job.asked", job_of(w, thread)));
    rows.push(("its wait in the queue", "queue.entered", queued(w, holder, thread)));
    rows
}

/// A helper or a handoff outside projects under an open project's thread
/// is that project's work, as one under a sealed project's thread is its
/// project's: its rows set off the project's routines and the
/// workspace's, never another open project's nor a sealed one's. Before,
/// an open lineage was placed by the thread's own project alone, so each
/// of these read as outside projects and set off every routine, sealed
/// compartments' included (`#8674 L4`).
#[test]
fn an_open_helper_outside_projects_is_its_projects_work() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let member = w.member();
    let holder = w.thread(None, "Holds the printers");
    let root = w.thread(Some(&p.launch), "The announcement");
    let (helper, helper_created) = child_of(&mut w, member.clone(), &root, ParentAs::Helper, None, "Errands for the announcement");
    let (grandchild, grandchild_created) = child_of(&mut w, member.clone(), &helper, ParentAs::Helper, None, "Errands for the errands");
    // A thread in a project that leaves its child's project out starts it
    // in its own (`create_thread`), so the member hands the root off; the
    // helper outside projects hands itself off too.
    let (handoff, handoff_created) = child_of(&mut w, member.clone(), &root, ParentAs::Handoff, None, "Carry the announcement on");
    let (helpers_handoff, helpers_handoff_created) = child_of(&mut w, World::agent(&helper), &helper, ParentAs::Handoff, None, "Carry the errands on");
    for (name, id) in [("the helper", &helper), ("the grandchild", &grandchild), ("the handoff", &handoff), ("the helper's handoff", &helpers_handoff)] {
        assert_eq!(w.store.find::<Thread>(id.as_str()).unwrap().unwrap().project, None, "{name} is outside projects");
    }
    let mut rows: Vec<(String, &'static str, u64)> = Vec::new();
    for (n, (who, thread, created)) in [
        ("a helper under launch", &helper, helper_created),
        ("a helper's helper under launch", &grandchild, grandchild_created),
        ("a handoff under launch", &handoff, handoff_created),
        ("a helper's handoff under launch", &helpers_handoff, helpers_handoff_created),
    ]
    .into_iter()
    .enumerate()
    {
        for (what, event, seq) in rows_of(&mut w, thread, created, &holder, n as u64) {
            rows.push((format!("{who}: {what}"), event, seq));
        }
    }
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &what, event, seq, &["workspace", "launch"]);
    }
    misses.none();
}

/// An open helper outside projects under `launch` asking about, or tying
/// a pull request on its own thread to, an item in `marketing` works
/// across two open projects: the workspace's alone. Before, the helper
/// read as outside projects and the item's project won. A pull request it
/// ties to the item alone names no thread (`git::link`), so it is the
/// item's project's, as an open thread outside projects' is.
#[test]
fn an_open_helpers_row_on_another_open_projects_item_is_the_workspaces() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let root = w.thread(Some(&p.launch), "The announcement");
    let helper = helper_of(&mut w, &root, None, "Errands for the announcement");
    let outcome = w.outcome(&p.marketing, "Campaign");
    let (campaign_item, _) = file(&mut w, item_under(&outcome, "Proof the campaign copy"));
    let by = World::agent(&helper);
    let (raised, asked): (AskId, u64) = act(&mut w, by.clone(), ask(None, Some(&campaign_item), "May the announcement quote the campaign?"), EventKind::AskRaised);
    assert_eq!(w.ask(&raised).project.as_ref(), Some(&p.marketing), "shown in the item's project");
    let (_, linked): (PrLinkId, u64) = act(&mut w, by.clone(), pr(900, Some(&campaign_item), Some(&helper)), EventKind::PrLinked);
    let (item_only, item_linked): (PrLinkId, u64) = act(&mut w, by.clone(), pr(901, Some(&campaign_item), None), EventKind::PrLinked);
    let row = w.store.find::<PrLink>(item_only.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&p.marketing), None), "tied to the item alone");
    seal(&mut w, &p);
    let mut misses = Misses::default();
    misses.check(&mut w, &p, "an open helper's ask on another open project's item", "ask.raised", asked, &["workspace"]);
    misses.check(&mut w, &p, "an open helper's pull request on its thread and another open project's item", "pr.linked", linked, &["workspace"]);
    misses.check(&mut w, &p, "an open helper's pull request on another open project's item alone", "pr.linked", item_linked, &["workspace", "marketing"]);
    misses.none();
}

/// A helper outside projects is placed by its nearest parent in a
/// project: under `launch -> marketing`, `marketing`'s, never `launch`'s.
#[test]
fn an_open_helper_is_placed_by_its_nearest_project() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let member = w.member();
    let holder = w.thread(None, "Holds the printers");
    let root = w.thread(Some(&p.launch), "The announcement");
    let campaign = helper_of(&mut w, &root, Some(&p.marketing), "Campaign copy, from the announcement");
    let (leaf, created) = child_of(&mut w, member, &campaign, ParentAs::Helper, None, "Errands for the campaign");
    let rows = rows_of(&mut w, &leaf, created, &holder, 0);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &format!("a helper outside projects under launch -> marketing: {what}"), event, seq, &["workspace", "marketing"]);
    }
    misses.none();
}

/// An open project in the middle of a lineage places a helper outside
/// projects below it, though the root is outside projects: under
/// `home -> launch`, `launch`'s.
#[test]
fn an_open_project_mid_lineage_places_a_helper_below_it() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let member = w.member();
    let holder = w.thread(None, "Holds the printers");
    let home = w.thread(None, "Errands");
    let launch = helper_of(&mut w, &home, Some(&p.launch), "Spring launch, from the errands");
    let (leaf, created) = child_of(&mut w, member, &launch, ParentAs::Helper, None, "Errands for the launch");
    let rows = rows_of(&mut w, &leaf, created, &holder, 0);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &format!("a helper outside projects under home -> launch: {what}"), event, seq, &["workspace", "launch"]);
    }
    misses.none();
}

/// Another open project's thread asking about an item an open helper
/// outside projects owes works across two open projects: the
/// workspace's alone. Before, the item read as outside projects and the
/// asker's project won.
#[test]
fn another_open_projects_ask_on_an_open_helpers_item_is_the_workspaces() {
    let mut w = World::new();
    let p = projects(&mut w);
    let root = w.thread(Some(&p.launch), "The announcement");
    let helper = helper_of(&mut w, &root, None, "Errands for the announcement");
    let (item, _) = file(&mut w, owed_by(&helper, "Proof the announcement's errands"));
    let marketer = w.thread(Some(&p.marketing), "The campaign");
    let (_, asked): (AskId, u64) = act(&mut w, World::agent(&marketer), ask(None, Some(&item), "May the campaign quote the errands?"), EventKind::AskRaised);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    misses.check(&mut w, &p, "another open project's ask on an open helper's item", "ask.raised", asked, &["workspace"]);
    misses.none();
}

/// A helper with no project anywhere in its lineage is still outside
/// projects: every row it makes, or the member makes for it, sets off the
/// open routines alone, never a sealed compartment's.
#[test]
fn a_helper_with_no_project_in_its_lineage_sets_off_open_routines_alone() {
    let mut w = World::new();
    let p = projects(&mut w);
    git_account(&mut w);
    let member = w.member();
    let holder = w.thread(None, "Holds the printers");
    let home = w.thread(None, "Errands");
    let (helper, created) = child_of(&mut w, member, &home, ParentAs::Helper, None, "Errands for the errands");
    let rows = rows_of(&mut w, &helper, created, &holder, 0);
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &format!("a home helper outside projects: {what}"), event, seq, OPEN);
    }
    misses.none();
}

/// The member's own rows in no project and on no thread (a notice, a plain
/// ask) and an older record's item in no project owed by nobody (with a
/// wake, a thing and the member's ask on it) are the workspace's open work:
/// they set off the open routines alone, never a sealed compartment's.
#[test]
fn the_members_rows_outside_projects_set_off_open_routines_alone() {
    let (mut w, path) = on_disk("members-rows");
    let p = projects(&mut w);
    let member = w.member();
    let home = w.thread(None, "Errands");
    let mut rows: Vec<(&str, &str, u64)> = Vec::new();
    let (item, filed) = file(&mut w, owed_by(&home, "Book the van"));
    let about_van = w.ok(member.clone(), Command::ItemFile(owed_about(&home, "Check the van booking", "van-booking")));
    let linked = match &about_van.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    };
    let thing_linked = seq_of(&about_van, EventKind::ThingLinked);
    unown(&w, &path, &item);
    unown(&w, &path, &linked);
    rows.push(("an item owed by nobody", "item.filed", filed));
    rows.push(("a thing linked to an item owed by nobody", "thing.linked", thing_linked));
    let wake_on = wake(&w, &item);
    let (_, s): (WakeId, u64) = act(&mut w, member.clone(), wake_on, EventKind::WakeSet);
    rows.push(("a wake on an item owed by nobody", "wake.set", s));
    rows.push(("a notice", "notice.posted", seq_of(&w.ok(member.clone(), notice(None, None)), EventKind::NoticePosted)));
    let (_, s): (AskId, u64) = act(&mut w, member.clone(), ask(None, None, "Book the van?"), EventKind::AskRaised);
    rows.push(("a plain ask", "ask.raised", s));
    let (_, s): (AskId, u64) = act(&mut w, member.clone(), ask(None, Some(&item), "May the van be booked?"), EventKind::AskRaised);
    rows.push(("an ask on an item owed by nobody", "ask.raised", s));
    seal(&mut w, &p);
    let mut misses = Misses::default();
    for (what, event, seq) in rows {
        misses.check(&mut w, &p, &format!("the member's, outside projects: {what}"), event, seq, OPEN);
    }
    misses.none();
}

/// The workspace's own playbook and role (older records' ones: made in a
/// project, then scoped to the workspace as a record from before project
/// scopes keeps them) and rule are open work: each sets off the open
/// routines alone, never a sealed compartment's. A project's sets off its
/// own project's routines (and an open one's the workspace's) alone.
#[test]
fn the_workspaces_playbooks_rules_and_roles_set_off_open_routines_alone() {
    let (mut w, path) = on_disk("workspace-rows");
    let p = projects(&mut w);
    seal(&mut w, &p);
    let member = w.member();
    let steps = json!([{ "title": "Look", "closes_on": { "kind": "manual" } }]);
    let mut rows: Vec<(String, &str, u64, &[&str])> = Vec::new();
    for (at, scope, sees) in [
        ("the workspace's", Scope::Workspace, OPEN),
        ("Client A's", Scope::Project { project: p.client_a.clone() }, &["client_a"][..]),
        ("Spring launch's", Scope::Project { project: p.launch.clone() }, &["workspace", "launch"][..]),
    ] {
        // A playbook and a role are made in a project; the workspace's are
        // older records' ones.
        let made_in = match &scope {
            Scope::Workspace => Scope::Project { project: p.launch.clone() },
            project => project.clone(),
        };
        let to_workspace = "UPDATE {table} SET body = json_set(body, '$.scope', json('{\"kind\":\"workspace\"}')) WHERE id = ?1";
        let created = w.ok(member.clone(), command("playbook.create", json!({ "scope": made_in, "name": format!("{at} review"), "steps": steps })));
        let book: PlaybookId = made(&created);
        if scope == Scope::Workspace {
            rewrite(&path, &to_workspace.replace("{table}", "r_playbook"), book.as_str());
        }
        let row = w.store.find::<Playbook>(book.as_str()).unwrap().expect("the playbook is there");
        assert_eq!(row.scope, scope, "the premise: {at} playbook");
        rows.push((format!("{at} playbook"), "playbook.created", seq_of(&created, EventKind::PlaybookCreated), sees));
        let words = format!("{at} drafts go out on Fridays.");
        let origin = json!({ "member": w.owner, "words": words, "at": w.now });
        let rule = command("rule.add", json!({ "scope": scope, "text": words, "kind": { "kind": "way" }, "origin": origin }));
        rows.push((format!("{at} rule"), "rule.added", seq_of(&w.ok(member.clone(), rule), EventKind::RuleAdded), sees));
        let role = command("role.create", json!({ "scope": made_in, "name": format!("{at} proofreader"), "text": "Proofreads." }));
        let created = w.ok(member.clone(), role);
        let role: RoleId = made(&created);
        if scope == Scope::Workspace {
            rewrite(&path, &to_workspace.replace("{table}", "r_role"), role.as_str());
        }
        let row = w.store.find::<Role>(role.as_str()).unwrap().expect("the role is there");
        assert_eq!(row.scope, scope, "the premise: {at} role");
        rows.push((format!("{at} role"), "role.created", seq_of(&created, EventKind::RoleCreated), sees));
    }
    let mut misses = Misses::default();
    for (what, event, seq, sees) in rows {
        misses.check(&mut w, &p, &what, event, seq, sees);
    }
    misses.none();
}
