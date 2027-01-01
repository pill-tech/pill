//! A hub's live state, upgraded: records written by earlier releases (at
//! schema 1, before the wiki, and at schema 2, before the Assistant), full
//! of the rows a workspace in use holds, are opened by this build and
//! brought up to [`CURRENT_SCHEMA_VERSION`] without losing a row; a record
//! one step ahead is refused by an older build and left untouched; a step
//! that fails half way leaves nothing of itself; and a hub whose five
//! databases (`record.db`, `keys.db`, `transcripts.db`, `sessions.db`,
//! `usage.db`) and key files are all populated boots on them, upgrades the
//! record, restarts, and finds every secret, token, relay key, transcript,
//! past session and usage record where it was.
//!
//! Every fixture is synthetic: invented names, `example.com` addresses and
//! `555-01xx` numbers, keys made for the test. Two kinds of record are
//! brought up. One was written by the schema 3 build and is checked in,
//! rows and all (`fixtures/record-v3.sql`), with the tables and indexes
//! schema 1, 2 and 3 made (`fixtures/record-v*.schema.sql`): later builds
//! must open those bytes as they are, so a table, column, index or stored
//! JSON field changed without a step of its own fails here. The other is
//! written by this build's own commands. Either is taken back to an
//! earlier schema by dropping only what later steps add (each table
//! checked empty, unless it is derived from rows that stay) and setting
//! `PRAGMA user_version`, and must then have exactly the checked-in shape
//! of that version.
//!
//! Run with `cargo test -p pill-hub --test upgrade_rollback_live_state`,
//! and with `--features next-schema` for the real twenty-fourth step.

#[allow(dead_code, unused_imports, clippy::all)]
#[path = "../../record/tests/common/mod.rs"]
mod world;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use pill_hub::keys::{kek, seal, Kek, Keys};
use pill_hub::past::Past;
use pill_hub::tokens::Tokens;
use pill_hub::usage::{Keep, Requests};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::wire::{PastEntry, SessionBody, SessionRow, SessionsFrame};
use pill_proto::*;
use pill_record::{
    migrate_to, migrate_with, report_progress, user_version, verify_schema, MigrateError, Migration, Progress, RecordStore, SqliteStore,
    StoreError, CURRENT_SCHEMA_VERSION, MIGRATIONS,
};
use rusqlite::Connection;
use serde_json::json;
use world::{item_under, made, waits_on_item, World, HOUR, MINUTE};

// ------------------------------------------------------------ shared state

/// Migration progress is reported to one place per process: every test
/// here runs alone, so what is seen is its own.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    guard
}

fn progress() -> &'static Mutex<Vec<Progress>> {
    static SEEN: OnceLock<Mutex<Vec<Progress>>> = OnceLock::new();
    SEEN.get_or_init(|| {
        report_progress(|p| {
            if let Some(seen) = SEEN.get() {
                seen.lock().unwrap_or_else(PoisonError::into_inner).push(p);
            }
        });
        Mutex::new(Vec::new())
    })
}

fn steps_seen() -> Vec<Progress> {
    progress().lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|p| matches!(p, Progress::Step { .. })).copied().collect()
}

fn ticks_seen() -> usize {
    progress().lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|p| matches!(p, Progress::Tick { .. })).count()
}

/// A folder of its own for one test, removed when it passes.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("pill-live-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

// --------------------------------------------------------------- raw files

fn raw(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}

fn table_names(conn: &Connection) -> BTreeSet<String> {
    conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| row.get(0)).unwrap()
}

/// Every row of one table, each written out whole, sorted.
fn table_rows(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
    let width = stmt.column_count();
    let mut rows: Vec<String> = stmt
        .query_map([], |row| Ok((0..width).map(|n| format!("{:?}", row.get_ref(n).unwrap())).collect::<Vec<_>>().join("|")))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows.sort();
    rows
}

/// Every row of every table of a database file, as it reads now (its
/// `-wal` included).
fn dump(path: &Path) -> BTreeMap<String, Vec<String>> {
    let conn = raw(path);
    table_names(&conn).into_iter().map(|table| {
        let rows = table_rows(&conn, &table);
        (table, rows)
    }).collect()
}

fn integrity(path: &Path) -> String {
    raw(path).query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap()
}

/// Every table's columns and every index's columns: a file's shape.
fn shape(conn: &Connection) -> Vec<String> {
    let mut out = Vec::new();
    let objects: Vec<(String, String, String)> = conn
        .prepare("SELECT type, name, tbl_name FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (kind, name, table) in objects {
        let pragma = if kind == "table" { "table_info" } else { "index_xinfo" };
        let cols: Vec<String> = conn
            .prepare(&format!("PRAGMA {pragma}(\"{name}\")"))
            .unwrap()
            .query_map([], |row| {
                Ok((0..6).map(|n| row.get_ref(n).map(|v| format!("{v:?}")).unwrap_or_default()).collect::<Vec<_>>().join("|"))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        out.push(format!("{kind} {name} on {table}: {}", cols.join("; ")));
    }
    out
}

/// The tables and indexes each earlier release made, as it made them:
/// written once, from the schema 1, 2 and 3 builds' own steps, and checked
/// in. Never written again: a later build must bring these up as they are,
/// so a table, column or index changed without a step of its own fails
/// here (`schema::verify` refuses it on open), however this build's steps
/// now make it.
const SCHEMA_DDL: [&str; 3] = [
    include_str!("fixtures/record-v1.schema.sql"),
    include_str!("fixtures/record-v2.schema.sql"),
    include_str!("fixtures/record-v3.schema.sql"),
];

/// A record as the schema 3 build wrote it, rows and all (a synthetic
/// workspace in use, as `live_record` makes one), checked in as SQL, and
/// the ids in it that the checks after an upgrade use.
const RECORD_V3: &str = include_str!("fixtures/record-v3.sql");
const RECORD_V3_IDS: &str = include_str!("fixtures/record-v3.ids.json");

/// The newest schema the checked-in fixtures are of.
const CHECKED_IN: u32 = 3;

/// A record of schema `at` with no rows, in memory: the checked-in shape
/// an earlier release made, and for a schema past those, this build's
/// steps on from the newest of them.
fn frozen(at: u32) -> Connection {
    let last = at.clamp(1, CHECKED_IN);
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA_DDL[last as usize - 1]).unwrap();
    conn.pragma_update(None, "user_version", last).unwrap();
    if at > last {
        assert_eq!(migrate_with(&mut conn, at, None, MIGRATIONS).unwrap(), at);
    }
    conn
}

/// Tables every open makes, at whatever version, and no step of its own
/// (`schema::ensure_rollback_tables`, `schema::ensure_job_key_scrub`, and
/// `curated_state` with the check of the curated index).
const EVERY_OPEN_MAKES: [&str; 5] = ["board_seq_floor", "curated_state", "job_key_scrub", "rollback_reconciled", "rollback_rev_gaps"];

/// The tables the steps after schema `at` make, up to this build's.
fn made_after(at: u32) -> BTreeSet<String> {
    table_names(&frozen(CURRENT_SCHEMA_VERSION)).difference(&table_names(&frozen(at))).cloned().collect()
}

/// The shape of a record this build makes new.
fn fresh_shape() -> Vec<String> {
    let scratch = Scratch::new("fresh-shape");
    let path = scratch.0.join("record.db");
    drop(SqliteStore::open(&path).unwrap());
    let conn = raw(&path);
    shape(&conn)
}

/// A table's columns, in order.
fn columns_of(conn: &Connection, table: &str) -> Vec<String> {
    conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .unwrap()
        .query_map([], |row| row.get(1))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Columns a step adds to a table an earlier release already had, last
/// (`ALTER TABLE ... ADD COLUMN`), empty on every row it had: schema 12's
/// `contact` on the wiki's tables.
const ADDED_COLUMNS: &[(&str, usize)] = &[("r_wiki_page", 1), ("r_wiki_asset", 1), ("wiki_fts", 1)];

/// Columns a step adds and fills from what each row's body says, last too:
/// schema 20's `thread` and `state` on the jobs.
const DERIVED_COLUMNS: &[(&str, &[&str])] = &[("r_job", &["thread", "state"])];

/// The rows of a table whose [`DERIVED_COLUMNS`] do not say what their
/// bodies do.
fn out_of_step(conn: &Connection, table: &str, col: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\" WHERE \"{col}\" IS NOT json_extract(body, '$.{col}')"), [], |row| row.get(0)).unwrap()
}

/// A table's rows as an earlier release wrote them: where a later step
/// added columns at the end and the rows hold nothing in them, those
/// columns cut off, so a row kept verbatim reads as it was. Those a step
/// fills from the body are cut off whatever they hold ([`out_of_step`]
/// checks them).
fn as_written(table: &str, rows: &[String], old: &[String]) -> Vec<String> {
    if let Some((_, derived)) = DERIVED_COLUMNS.iter().find(|(t, _)| *t == table) {
        if rows == old {
            return rows.to_vec();
        }
        let mut cut: Vec<String> = rows.iter().map(|row| row.rsplitn(derived.len() + 1, '|').last().unwrap_or_default().to_owned()).collect();
        cut.sort();
        return cut;
    }
    let Some((_, added)) = ADDED_COLUMNS.iter().find(|(t, _)| *t == table) else { return rows.to_vec() };
    if rows == old {
        return rows.to_vec();
    }
    let tail = "|Null".repeat(*added);
    let mut cut: Vec<String> = rows.iter().map(|row| row.strip_suffix(&tail).map(str::to_owned).unwrap_or_else(|| row.clone())).collect();
    cut.sort();
    cut
}

fn index_names(conn: &Connection) -> BTreeSet<String> {
    conn.prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn virtual_tables(conn: &Connection) -> BTreeSet<String> {
    conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL TABLE%'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The tables SQLite keeps a virtual table's index in, made with it.
fn shadow_tables(conn: &Connection) -> BTreeSet<String> {
    let virtuals = virtual_tables(conn);
    table_names(conn)
        .into_iter()
        .filter(|t| virtuals.iter().any(|v| t.strip_prefix(&format!("{v}_")).is_some_and(|rest| ["data", "idx", "content", "docsize", "config"].contains(&rest))))
        .collect()
}

/// Takes a record back to schema `to`, as the release that wrote `to`
/// would have left it: the tables later steps add are dropped (virtual
/// ones first, their shadow tables with them), each one empty unless it is
/// `derived` from rows that stay; the indexes `to` did not have are
/// dropped too (a store makes the indexes its build declares on every
/// open); and the version set. Its shape must then be exactly the
/// checked-in shape of `to`: a column or an index that differs cannot be
/// taken back, and fails here.
fn downgrade(path: &Path, to: u32, derived: &[&str]) {
    let keep = table_names(&frozen(to));
    let conn = raw(path);
    let added: Vec<String> = table_names(&conn).difference(&keep).cloned().collect();
    let virtuals = virtual_tables(&conn);
    let ordered = added.iter().filter(|t| virtuals.contains(*t)).chain(added.iter().filter(|t| !virtuals.contains(*t)));
    for table in ordered {
        if !table_names(&conn).contains(table) {
            continue;
        }
        if !derived.contains(&table.as_str()) {
            assert_eq!(count(&conn, table), 0, "{table} is not in schema {to} and holds rows: the fixture would lose them");
        }
        conn.execute_batch(&format!("DROP TABLE \"{table}\"")).unwrap();
    }
    for index in index_names(&conn).difference(&index_names(&frozen(to))) {
        conn.execute_batch(&format!("DROP INDEX \"{index}\"")).unwrap();
    }
    // Columns a later step added to a table schema `to` has (schema 12's
    // `contact` on the wiki's tables): each empty, or the fixture would
    // lose what it holds, then dropped. One filled from its row's body
    // (schema 20's on the jobs) loses nothing where it says what that does.
    let old = frozen(to);
    for table in table_names(&conn).intersection(&table_names(&old)) {
        let had = columns_of(&old, table);
        for col in columns_of(&conn, table).into_iter().filter(|c| !had.contains(c)) {
            let derived = DERIVED_COLUMNS.iter().any(|(t, cols)| t == table && cols.contains(&col.as_str()));
            let lost: i64 = if derived {
                out_of_step(&conn, table, &col)
            } else {
                conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\" WHERE \"{col}\" IS NOT NULL"), [], |row| row.get(0)).unwrap()
            };
            assert_eq!(lost, 0, "{table}.{col} is not in schema {to} and holds values: the fixture would lose them");
            conn.execute_batch(&format!("ALTER TABLE \"{table}\" DROP COLUMN \"{col}\"")).unwrap();
        }
    }
    conn.pragma_update(None, "user_version", to).unwrap();
    assert_eq!(shape(&conn), shape(&frozen(to)), "the fixture is a record of schema {to}, as the checked-in shape says");
    drop(conn);
    assert!(!PathBuf::from(format!("{}-wal", path.display())).exists(), "the fixture is closed cleanly");
}

// ------------------------------------------------------- the live record

/// What a fixture holds that the checks after an upgrade name.
struct LiveState {
    owner: MemberId,
    now: Millis,
    projects: Vec<ProjectId>,
    outcomes: Vec<OutcomeId>,
    threads: Vec<ThreadId>,
    /// Each project's Hive discussion.
    hives: Vec<ThreadId>,
    /// Filed, never claimed or closed.
    open_items: Vec<ItemId>,
    open_asks: Vec<AskId>,
}

fn text_part(question: &str) -> NewPart {
    serde_json::from_value(json!({ "id": "p1", "kind": "text", "question": question })).expect("a text part")
}

fn sendblue() -> PluginInstall {
    PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..Default::default() },
    }
}

fn step(title: &str) -> PlaybookStep {
    PlaybookStep { title: title.into(), role: None, closes_on: ClosesOn::Manual, gate: Vec::new(), loops: false, waits_on: Some(Vec::new()), max_runs: None, side_by_side: Vec::new(), auto_dispatch: true, wait_rules: Vec::new() }
}

/// Applies a command; a refusal is noted, so every one is said at once.
fn send(w: &mut World, actor: Actor, command: Command, refused: &mut Vec<String>) -> Option<Applied> {
    let name = command.name();
    match w.send(actor, command) {
        Ok(applied) => Some(applied),
        Err(rejected) => {
            refused.push(format!("{name}: {rejected}"));
            None
        }
    }
}

/// A workspace in use, written by this build at `path`: three projects
/// with nested outcomes; threads in roles; items open, claimed, waiting on
/// another and closed with a proof; asks open and answered; roles, a
/// playbook, rules and a routine; a channel with its plugin and contacts
/// on it; paired nodes and devices; places, resources, a harness and an
/// account; dictation vocabulary; the board's channels, posts and tasks;
/// and, with `wiki`, wiki pages with revisions.
fn live_record(path: &Path, wiki: bool) -> LiveState {
    let mut w = World::with(SqliteStore::open(path).unwrap());
    let mut refused = Vec::new();
    let member = w.member();
    let (mut projects, mut outcomes, mut threads, mut hives, mut open_items, mut open_asks) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());

    w.harness("claude-code");
    w.account("Example Max");
    w.place("Studio box", 3);
    w.resource("The staging database", 1);
    if let Err(why) = w.hub(Command::HubPluginBuiltIn(sendblue())) {
        refused.push(format!("hub.plugin_built_in: {why}"));
    }
    send(&mut w, member.clone(), Command::ChannelAdd(ChannelAdd { name: "iMessage".into(), plugin: Some("dev.pill.sendblue".into()), ..ChannelAdd::default() }), &mut refused);
    for (n, name) in ["Avery Example", "Blair Example", "Casey Example"].into_iter().enumerate() {
        let address = Address { channel: "iMessage".into(), address: format!("+1555010{n}"), kind: Some("phone".into()) };
        send(&mut w, member.clone(), Command::ContactAdd(ContactAdd { id: None, name: name.into(), addresses: vec![address], place: None, projects: Vec::new() }), &mut refused);
    }
    let studio = send(&mut w, member.clone(), Command::NodePair(NodePair { id: None, name: "Studio laptop".into(), public_key: format!("sha256:{}", "7a".repeat(32)) }), &mut refused).map(|a| made::<NodeId>(&a));
    send(&mut w, member.clone(), Command::DevicePair(DevicePair { id: None, name: "Studio tablet".into(), public_key: format!("sha256:{}", "5d".repeat(32)), node: None }), &mut refused);
    for (term, aliases) in [("Kubernetes", vec!["kube"]), ("Northwind", vec!["north wind"]), ("pill.dev", vec!["pill dev"])] {
        let vocab: Command = serde_json::from_value(json!({ "name": "dictation.vocab_add", "args": { "term": term, "aliases": aliases, "note": "synthetic" } })).unwrap();
        send(&mut w, member.clone(), vocab, &mut refused);
    }

    for name in ["Spring launch", "Harbor ledger", "Attic archive"] {
        w.pass(MINUTE);
        let project = w.project(name);
        let outcome = w.outcome(&project, &format!("{name}: ready to ship"));
        let part = w.part(&project, Some(&outcome), &format!("{name}: figures checked"));
        let worker = w.thread(Some(&project), &format!("{name}: build"));
        let reviewer = w.thread(Some(&project), &format!("{name}: review"));
        let hive = w.hive(&project);
        let scope = Scope::Project { project: project.clone() };

        let (open, _) = w.file(member.clone(), item_under(&outcome, &format!("{name}: write the notes")));
        let (claimed, _) = w.file(member.clone(), item_under(&outcome, &format!("{name}: build the page")));
        let (waited_on, _) = w.file(member.clone(), item_under(&part, &format!("{name}: collect the figures")));
        let (waiting, _) = w.file(member.clone(), item_under(&part, &format!("{name}: chart the figures")));
        let (closed, _) = w.file(member.clone(), item_under(&part, &format!("{name}: agree the scope")));
        if let Err(why) = w.claim(&worker, &claimed, 4 * HOUR) {
            refused.push(format!("item.claim: {why}"));
        }
        send(&mut w, member.clone(), Command::ItemWait(ItemWait { item: waiting.clone(), on: vec![waits_on_item(&waited_on)], replace: false }), &mut refused);
        w.close(&closed, "Agreed with the member on a call");
        // Jobs that ended, each its own way.
        for (thread, state) in [(&worker, JobState::Done), (&worker, JobState::Failed), (&reviewer, JobState::Stopped)] {
            let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make figures".into(), place: None, sandbox: None, notify_on_end: Some(false), node: None, folder: None, if_allowed: false };
            let Some(job) = send(&mut w, member.clone(), Command::JobStart(start), &mut refused).map(|a| made::<JobId>(&a)) else { continue };
            for state in [JobState::Running, state] {
                let set = JobStateSet { job: job.clone(), state, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false };
                if let Err(why) = w.hub(Command::HubJobState(set)) {
                    refused.push(format!("hub.job_state: {why}"));
                }
            }
        }

        let asked = |question: &str| Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: None,
            to: None,
            title: question.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![text_part(question)],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        });
        // A thread's asks go to its project's Hive; Hive's go to the member.
        let answer = |ask: AskId, text: &str| AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask, part: "p1".into(), value: AnswerValue::Text { text: text.into() }, through: "the app".into(), note: String::new(), expect_rev: None };
        let open_ask = send(&mut w, World::agent(&worker), asked(&format!("Which figures go on the {name} page?")), &mut refused).map(|a| made::<AskId>(&a));
        if let Some(ask) = send(&mut w, World::agent(&reviewer), asked(&format!("Who signs off {name}?")), &mut refused).map(|a| made::<AskId>(&a)) {
            send(&mut w, World::agent(&hive), Command::AskAnswer(answer(ask, "Blair Example signs off")), &mut refused);
        }
        if let Some(ask) = send(&mut w, World::agent(&hive), asked(&format!("Which day does {name} go out?")), &mut refused).map(|a| made::<AskId>(&a)) {
            send(&mut w, member.clone(), Command::AskAnswer(answer(ask, "The 17th")), &mut refused);
        }
        send(&mut w, World::agent(&hive), asked(&format!("May {name} quote the partner?")), &mut refused);

        w.role(&format!("{name} reviewer"), |role| {
            role.scope = scope.clone();
            role.text = "Reviews every change before it ships.".into();
        });
        send(&mut w, member.clone(), Command::PlaybookCreate(PlaybookCreate { id: None, scope: scope.clone(), name: format!("{name} release"), guidance: "Build, then review.".into(), steps: vec![step("Build"), step("Review")] }), &mut refused);
        let rule = RuleAdd { id: None, scope: scope.clone(), role: None, text: "Quote prices in euros.".into(), origin: None, kind: RuleKind::Way, private: false, answers: Vec::new(), replaces: Vec::new() };
        send(&mut w, member.clone(), Command::RuleAdd(rule), &mut refused);
        let routine = RoutineCreate {
            id: None,
            scope: scope.clone(),
            name: format!("{name} morning check"),
            note: "Say where things stand.".into(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Say where things stand.".into(), thread: None, role: None, to: Default::default(), model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        };
        send(&mut w, member.clone(), Command::RoutineCreate(routine), &mut refused);

        for (n, body) in ["Build started", "Build green", "Review asked"].into_iter().enumerate() {
            let labels: BTreeMap<String, String> = [("wave".to_owned(), "w1".to_owned()), ("step".to_owned(), n.to_string())].into_iter().collect();
            let post = BoardPostArgs { channel: Some("waves/active".into()), body: format!("{name}: {body}"), labels, ..BoardPostArgs::default() };
            send(&mut w, World::agent(&worker), Command::BoardPost(post), &mut refused);
        }
        let task = BoardTaskCreate { id: None, project: Some(project.clone()), channel: "handoffs".into(), task: BoardTaskSpec { text: format!("{name}: hand the notes over"), ..BoardTaskSpec::default() }, retention_sources: Vec::new() };
        send(&mut w, member.clone(), Command::BoardTaskCreate(task), &mut refused);

        if wiki {
            // The rules page every project is made with, revised; and a
            // page of its own, written and revised.
            for (slug, version, body) in [
                ("rules", Some(1), "# Rules\nAsk before deploying.\nQuote prices in euros."),
                ("architecture", None, "# Parts\nThe page, the figures."),
                ("architecture", Some(1), "# Parts\nThe page, the figures, the chart."),
            ] {
                let page = WikiWrite {
                    project: Some(project.clone()),
                    slug: slug.into(),
                    title: version.is_none().then(|| "Architecture".to_owned()),
                    summary: Some("How it fits together".into()),
                    body: body.into(),
                    expected_version: version,
                    change_summary: if version.is_some() { "Revised".into() } else { String::new() },
                    ..Default::default()
                };
                send(&mut w, member.clone(), Command::WikiWrite(page), &mut refused);
            }
            // A picture its wiki keeps (schema 4): the row the hub hands
            // the record once it has kept the bytes.
            let picture = WikiAssetUpload {
                project: Some(project.clone()),
                filename: Some("logo.svg".into()),
                alt: Some(format!("{name}'s logo")),
                at: format!("sha256:{:064x}", projects.len() + 1),
                media_type: WIKI_ASSET_SVG.into(),
                size: 2_048,
                ..Default::default()
            };
            send(&mut w, member.clone(), Command::WikiAssetUpload(picture), &mut refused);
        }
        // An outward action of its work (schema 6): a payment a reply may
        // follow, with the ids it may carry.
        let paid = OutwardRecord {
            project: Some(project.clone()),
            kind: Some("payment".into()),
            counterparty: Some(format!("{name} supplier")),
            references: Some(vec![format!("INV-{}", projects.len() + 1)]),
            summary: Some(format!("{name}: paid the deposit")),
            ..Default::default()
        };
        send(&mut w, member.clone(), Command::OutwardRecord(paid), &mut refused);
        // A skill the hub keeps for its threads (schema 7): the row the hub
        // hands the record once it has kept the files' bytes.
        let skill_md = format!("---\ndescription: How {name} writes its notes.\n---\n# Notes");
        let script = "echo tidy";
        let skill = SkillCreate {
            id: None,
            slug: format!("notes-{}", projects.len() + 1),
            name: format!("{name} notes"),
            description: None,
            on: None,
            access: Some(AccessPolicy { audience: AudienceScope::Scoped { projects: vec![project.clone()], assistant: false }, runtime: RuntimeScope::All }),
            files: Vec::new(),
            kept: vec![
                SkillFileEntry { path: "SKILL.md".into(), sha256: sha256_hex(skill_md.as_bytes()), size: skill_md.len() as u64, executable: false },
                SkillFileEntry { path: "scripts/tidy.sh".into(), sha256: sha256_hex(script.as_bytes()), size: script.len() as u64, executable: true },
            ],
        };
        send(&mut w, member.clone(), Command::SkillCreate(skill), &mut refused);
        // A page its sidebar holds (schema 8): the manifest the hub hands
        // the record once it kept the linted bundle, a key of its store and
        // a dataset filled.
        let board = SidebarPageUpsert {
            project: Some(project.clone()),
            slug: Some("release-board".into()),
            title: Some("Release board".into()),
            icon: Some("kanban".into()),
            bundle_sha256: format!("sha256:{:064x}", 100 + projects.len()),
            ..Default::default()
        };
        if let Some(Applied { output: Output::SidebarPage { id: page, .. }, .. }) = send(&mut w, member.clone(), Command::SidebarPageUpsert(board), &mut refused) {
            let columns = SidebarPageStoreSet { page: page.clone(), key: "columns".into(), value: json!(["Ready", "Doing", "Done"]), expected_rev: Some(0), scope: SidebarPageStoreScope::Page };
            send(&mut w, member.clone(), Command::SidebarPageStoreSet(columns), &mut refused);
            let prs = SidebarPageDatasetPut {
                page,
                name: "prs".into(),
                data: None,
                path: None,
                attachment: None,
                data_sha256: format!("sha256:{:064x}", 200 + projects.len()),
                data_bytes: 64,
                error: None,
                stale_after_ms: Some(HOUR as u64),
            };
            send(&mut w, member.clone(), Command::SidebarPageDatasetPut(prs), &mut refused);
        }
        // A deliverable of its work (schema 10): registered, a revision
        // committed and one proposed, a draft note and a sent one, and a
        // notice pinning it.
        deliverable_story(&mut w, &member, &project, &worker, projects.len() as u8 + 1, &mut refused);
        // Decisions its Discussion settled (schema 13): one the hub captured
        // as the owner's, then superseded by the member.
        let captured = DecisionRecord { retention_sources: Default::default(),
            project: Some(project.clone()),
            title: "Main database".into(),
            statement: format!("{name} runs on Postgres"),
            rationale: Some("The team knows it.".into()),
            thread: Some(hive.clone()),
            message_id: Some(format!("msg-{}", projects.len() + 1)),
            source_seq: Some(1),
            decided_by: Some(DecisionAuthor::Owner),
            supersedes: None,
        };
        let first = send(&mut w, Actor::Hub, Command::DecisionRecord(captured), &mut refused);
        if let Some(Output::Decision { id, .. }) = first.map(|a| a.output) {
            let later = DecisionRecord { project: Some(project.clone()), title: "Main database".into(), statement: format!("{name} runs on MySQL"), supersedes: Some(id), ..Default::default() };
            send(&mut w, member.clone(), Command::DecisionRecord(later), &mut refused);
        }

        projects.push(project);
        outcomes.push(outcome);
        threads.extend([worker, reviewer]);
        hives.push(hive);
        open_items.push(open);
        open_asks.extend(open_ask);
    }
    // An MCP server the hub keeps (schema 7), run on the studio laptop.
    if let Some(host) = studio.clone() {
        let tracker = McpServerAdd {
            id: None,
            name: "tracker".into(),
            host_node: host,
            transport: McpTransport::Stdio { command: "tracker-mcp".into(), args: vec!["--stdio".into()], cwd: None, env: BTreeMap::new() },
            secrets: Vec::new(),
            on: None,
            access: None,
        };
        send(&mut w, member.clone(), Command::McpServerAdd(tracker), &mut refused);
    }
    // Integrations (schema 9): a connection with named profiles (one
    // removed since), a Git account moved to a GitHub profile as it was
    // added, a place given profiles by name and one the whole integration,
    // an Allow once a thread holds, and an open and an answered request.
    integrations(&mut w, &member, studio.as_ref(), &projects, &threads, &mut refused);
    assert!(refused.is_empty(), "the fixture was refused:\n{}", refused.join("\n"));
    let state = LiveState { owner: w.owner.clone(), now: w.now, projects, outcomes, threads, hives, open_items, open_asks };
    drop(w);
    state
}

/// The integrations' rows of a workspace in use (schema 9).
fn integrations(w: &mut World, member: &Actor, studio: Option<&NodeId>, projects: &[ProjectId], threads: &[ThreadId], refused: &mut Vec<String>) {
    let connect = IntegrationConnect { integration_id: "aws".into(), tier: IntegrationTier::OpenSourceCli, default_node: studio.cloned(), way: None, vault: None, enabled: None, capability_tiers: Vec::new() };
    send(w, member.clone(), Command::IntegrationConnect(connect), refused);
    let mut profiles: Vec<IntegrationProfileId> = Vec::new();
    for (name, tier) in [("Orbix", CapabilityTier::Admin), ("Juno", CapabilityTier::Standard), ("Old", CapabilityTier::ReadOnly)] {
        let add = IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: "aws".into(),
            name: name.into(),
            slug: None,
            account_label: format!("{}-example", name.to_lowercase()),
            host: None,
            node: None,
            capability_tier: tier,
            git: None,
            provider: None,
            fields: Default::default(),
        };
        if let Some(applied) = send(w, member.clone(), Command::IntegrationProfileAdd(add), refused) {
            profiles.push(made(&applied));
        }
    }
    let [orbix, juno, old] = profiles.as_slice() else { return };
    send(w, member.clone(), Command::IntegrationProfileRemove(IntegrationProfileRemove { profile: old.clone() }), refused);
    let github = GitAccountAdd {
        id: None,
        forge: Forge::Github,
        host: String::new(),
        base_url: None,
        login: "avery-example".into(),
        sign_in: GitSignIn::App { secret_ref: "git:avery-example@github.com".into(), how: GitAuth::Token },
        token: None,
    };
    send(w, member.clone(), Command::GitAccountAdd(github), refused);
    let named = IntegrationSetAccess {
        place: IntegrationPlace::Project { project: projects[0].clone() },
        integration_id: "aws".into(),
        all_profiles: false,
        max_capability_tier: CapabilityTier::ReadOnly,
        profiles: vec![IntegrationProfileGrant { profile: orbix.clone(), max_capability_tier: CapabilityTier::ReadOnly, from_git_account: None }],
        runtime: None,
    };
    send(w, member.clone(), Command::IntegrationSetAccess(named), refused);
    let whole = IntegrationSetAccess {
        place: IntegrationPlace::Project { project: projects[1].clone() },
        integration_id: "aws".into(),
        all_profiles: true,
        max_capability_tier: CapabilityTier::Standard,
        profiles: Vec::new(),
        runtime: None,
    };
    send(w, member.clone(), Command::IntegrationSetAccess(whole), refused);
    let ask = |thread: &ThreadId, profile: Option<&IntegrationProfileId>| {
        Command::HubIntegrationRequestAccess(IntegrationRequestAccess {
            thread: thread.clone(),
            integration_id: "aws".into(),
            profile: profile.cloned(),
            all_profiles: profile.is_none(),
            requested_tier: CapabilityTier::ReadOnly,
            reason: "The March costs.".into(),
            blocking: true,
        })
    };
    let answer = |request: IntegrationRequestId, decision| Command::IntegrationResolveAccessRequest(IntegrationResolveAccessRequest { request, decision, enable_proxy: false });
    // `threads` are Spring launch's two first, its project the named one.
    if let Some(applied) = send(w, Actor::Hub, ask(&threads[0], Some(juno)), refused) {
        send(w, member.clone(), answer(made(&applied), IntegrationAccessDecision::AllowOnce), refused);
    }
    if let Some(applied) = send(w, Actor::Hub, ask(&threads[1], Some(juno)), refused) {
        send(w, member.clone(), answer(made(&applied), IntegrationAccessDecision::Deny), refused);
    }
    send(w, Actor::Hub, ask(&threads[1], None), refused);
}

/// A fixed id of `kind` ending in `n`.
fn fixed<T: std::str::FromStr>(prefix: &str, n: u8) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5F{n:02}").parse().expect("a well-formed id")
}

/// A deliverable's life in `project`: registered by the member, revision 1
/// committed, revision 2 proposed by `worker`, a draft note and a sent
/// one, and a notice pinning it. Its id.
fn deliverable_story(w: &mut World, member: &Actor, project: &ProjectId, worker: &ThreadId, n: u8, refused: &mut Vec<String>) -> Option<DeliverableId> {
    let register = DeliverableRegister {
        project: Some(project.clone()),
        name: Some(format!("Forecast {n}.xlsx")),
        media_type: Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into()),
        source: Some(DeliverableSource::Artifact { attachment: fixed("att_", n) }),
        ..Default::default()
    };
    let applied = send(w, member.clone(), Command::DeliverableRegister(register), refused)?;
    let Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } = applied.output else {
        refused.push(format!("deliverable.register: {:?}", applied.output));
        return None;
    };
    let revision = |state: Option<RevisionState>, k: u8| DeliverableCommitRevision {
        deliverable: deliverable.clone(),
        state,
        parents: None,
        content_ref: RevisionContentRef::Attachment { attachment: fixed("att_", n + 10 * k) },
        sha256: format!("{k:02x}").repeat(32),
        byte_size: 4_096,
        summary: format!("Revision {k}"),
        change_set_summary: None,
        expect_head: None,
        external_version: None,
        hold_wake: false,
    };
    send(w, member.clone(), Command::DeliverableCommitRevision(revision(None, 1)), refused);
    send(w, World::agent(worker), Command::DeliverableCommitRevision(revision(Some(RevisionState::Proposed), 2)), refused);
    for (body, sent) in [("Check the growth rate", false), ("Round to thousands", true)] {
        let note = DeliverableNoteAdd {
            deliverable: deliverable.clone(),
            revision: None,
            selector: DeliverableSelector::Cells { sheet_id: None, sheet_name: "Q3".into(), range: "C14:F18".into(), value_quote: None },
            body: body.into(),
            send: sent,
            thread: None,
            voice: false,
            files: Vec::new(),
            stored: Vec::new(),
            refs: Vec::new(),
        };
        send(w, member.clone(), Command::DeliverableNoteAdd(note), refused);
    }
    let notice = send(w, member.clone(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: format!("Forecast {n} updated"), key: None, project: Some(project.clone()), thread: None, supersedes: Vec::new() }), refused)?;
    let notice: NoticeId = made(&notice);
    let pin = DeliverablePinRefs { notice: Some(notice), ask: None, deliverables: vec![DeliverableRefBlock { deliverable: deliverable.clone(), revision: None, compare_from: None, title: None, summary: None }] };
    send(w, member.clone(), Command::DeliverablePinRefs(pin), refused);
    Some(deliverable)
}

/// What a record holds, read the way the hub and its clients read it.
struct Typed {
    revision: Revision,
    rows: Vec<Vec<AnyRow>>,
    changes: Vec<Vec<Change>>,
    events: Vec<Event>,
}

fn typed(store: &SqliteStore) -> Typed {
    Typed {
        revision: store.revision(),
        rows: RowKind::ALL.iter().map(|kind| store.rows(*kind).unwrap()).collect(),
        changes: SyncCollection::ALL.iter().map(|c| store.changes_since(*c, Revision::ZERO).unwrap()).collect(),
        events: store.events_since(Revision::ZERO).unwrap(),
    }
}

fn assert_same_typed(after: &Typed, before: &Typed) {
    assert_eq!(after.revision, before.revision, "the revision");
    for (n, kind) in RowKind::ALL.iter().enumerate() {
        assert_eq!(after.rows[n], before.rows[n], "every {kind:?} row, verbatim");
    }
    assert_eq!(after.changes, before.changes, "what a client is sent from nothing");
    assert_eq!(after.events, before.events, "the history");
}

/// The rows a workspace in use is expected to hold, counted.
#[allow(clippy::too_many_arguments)]
fn assert_lived_in(before: &Typed, wiki: bool, pictures: bool, outward: bool, skills: bool, pages: bool, integrations: bool, deliverables: bool, decisions: bool) {
    let of = |kind: RowKind| before.rows[RowKind::ALL.iter().position(|k| *k == kind).unwrap()].len();
    for (kind, least) in [
        (RowKind::Project, 3),
        (RowKind::Outcome, 6),
        (RowKind::Item, 15),
        (RowKind::Ask, 12),
        (RowKind::Thread, 6),
        (RowKind::Role, 3),
        (RowKind::Playbook, 3),
        (RowKind::Rule, 3),
        (RowKind::Routine, 3),
        (RowKind::Channel, 1),
        (RowKind::Contact, 3),
        (RowKind::Node, 1),
        (RowKind::Device, 1),
        (RowKind::Place, 1),
        (RowKind::Resource, 1),
        (RowKind::BoardPost, 9),
    ] {
        assert!(of(kind) >= least, "the fixture holds {least} {kind:?} rows or more, not {}", of(kind));
    }
    // Not in the checked-in record, which the schema 3 build wrote.
    let jobs = of(RowKind::Job);
    assert!(jobs == 0 || jobs >= 9, "the fixture holds 9 jobs or more, not {jobs}");
    assert_eq!(of(RowKind::WikiPage) >= 6, wiki, "wiki pages only from schema 2");
    assert_eq!(of(RowKind::WikiAsset) >= 3, pictures, "a wiki's pictures only from schema 4");
    assert_eq!(of(RowKind::OutwardAction) >= 3, outward, "outward actions only from schema 6");
    assert_eq!(of(RowKind::Skill) >= 3, skills, "the hub's skills only from schema 7");
    assert_eq!(of(RowKind::McpServer) >= 1, skills, "the hub's MCP servers only from schema 7");
    assert_eq!(of(RowKind::SidebarPage) >= 3, pages, "sidebar pages only from schema 8");
    assert_eq!(of(RowKind::SidebarPageEntry) >= 6, pages, "a sidebar page's store and datasets only from schema 8");
    assert_eq!(of(RowKind::IntegrationConnection) >= 2, integrations, "integrations' connections (aws, and github moved from a Git account) only from schema 9");
    assert_eq!(of(RowKind::IntegrationProfile) >= 3, integrations, "integrations' profiles only from schema 9");
    assert_eq!(of(RowKind::IntegrationAccess) >= 2, integrations, "places' access only from schema 9");
    assert_eq!(of(RowKind::IntegrationThreadGrant) >= 1, integrations, "an Allow once only from schema 9");
    assert_eq!(of(RowKind::IntegrationAccessRequest) >= 3, integrations, "access requests only from schema 9");
    for (kind, least) in [(RowKind::Deliverable, 3), (RowKind::DeliverableRevision, 6), (RowKind::DeliverableNote, 6), (RowKind::DeliverablePin, 3)] {
        assert_eq!(of(kind) >= least, deliverables, "{kind:?} rows only from schema 10");
    }
    assert_eq!(of(RowKind::Decision) >= 6, decisions, "the decision ledger only from schema 13");
}

/// What every check after an upgrade compares against: the record as this
/// build wrote it, before it was taken back.
struct Before {
    dump: BTreeMap<String, Vec<String>>,
    typed: Typed,
    /// The file as the earlier release left it.
    old: BTreeMap<String, Vec<String>>,
}

/// Tables a later step fills from rows that stay (schema 5's curated tier,
/// `curated_doc` and its search `curated_fts`, backfilled from every live
/// curated row, and `curated_state`, the one row that says they are in
/// step; the `next-schema` step's index of every event's kind): dropped
/// with their rows when a record is taken back before that step.
const DERIVED: &[&str] = &["event_kinds", "curated_doc", "curated_fts", "curated_state"];

/// Takes out of a record this build wrote the rows of tables schema `at`
/// does not have, with their history: what a release of schema `at` never
/// wrote. (This build makes every project with its rules page; a release
/// before the wiki made none, and the hub makes one when it next starts.)
fn prune_later(path: &Path, at: u32) {
    let keep = table_names(&frozen(at));
    let conn = raw(path);
    let added: BTreeSet<String> = table_names(&conn).difference(&keep).cloned().collect();
    let virtuals: Vec<String> = added.iter().filter(|t| conn.query_row("SELECT sql LIKE 'CREATE VIRTUAL TABLE%' FROM sqlite_master WHERE name = ?1", [t.as_str()], |row| row.get::<_, bool>(0)).unwrap()).cloned().collect();
    for table in &added {
        let shadow = virtuals.iter().any(|v| table.starts_with(&format!("{v}_")));
        if !shadow && !DERIVED.contains(&table.as_str()) {
            conn.execute_batch(&format!("DELETE FROM \"{table}\"")).unwrap();
        }
    }
    for kind in RowKind::ALL {
        if added.contains(&format!("r_{}", kind.as_str())) {
            conn.execute("DELETE FROM events WHERE row_kind = ?1", [kind.as_str()]).unwrap();
            // A row the curated tier indexes (a decision, schema 13) leaves
            // it with its table, as a release before never indexed it.
            if keep.contains("curated_doc") {
                conn.execute("DELETE FROM curated_fts WHERE rowid IN (SELECT fts FROM curated_doc WHERE kind = ?1)", [kind.as_str()]).unwrap();
                conn.execute("DELETE FROM curated_doc WHERE kind = ?1", [kind.as_str()]).unwrap();
            }
        }
    }
}

fn fixture(path: &Path, at: u32, wiki: bool) -> (LiveState, Before) {
    let state = live_record(path, wiki);
    prune_later(path, at);
    let store = SqliteStore::open(path).unwrap();
    let typed = typed(&store);
    drop(store);
    assert_lived_in(&typed, wiki, wiki && at >= 4, at >= 6, at >= 7, at >= 8, at >= 9, at >= 10, at >= 13);
    let dump = dump(path);
    downgrade(path, at, DERIVED);
    assert_eq!(user_version(&raw(path)).unwrap(), at);
    let old = self::dump(path);
    (state, Before { dump, typed, old })
}

/// The commands a member and a thread send once the record is upgraded:
/// on old projects, outcomes, items, asks and threads, and into tables the
/// upgrade made.
fn after_upgrade(state: &LiveState, studio: &NodeId) -> Vec<(Actor, Command)> {
    let member = Actor::Member { member: state.owner.clone() };
    vec![
        (member.clone(), Command::OutcomeCreate(OutcomeCreate { id: None, project: state.projects[0].clone(), parent: None, title: "Written after the upgrade".into(), rank: None })),
        (member.clone(), Command::ItemFile(item_under(&state.outcomes[1], "Filed after the upgrade"))),
        (member.clone(), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: state.open_items[2].clone(), proof: ProofOf::Manual { note: "Closed after the upgrade".into() }, version: None, epoch: None, result: None, tags: Vec::new() })),
        (World::agent(&state.hives[0]), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: state.open_asks[0].clone(), part: "p1".into(), value: AnswerValue::Text { text: "The March figures".into() }, through: "the app".into(), note: String::new(), expect_rev: None })),
        (World::agent(&state.threads[0]), Command::BoardPost(BoardPostArgs { channel: Some("waves/active".into()), body: "Posted after the upgrade".into(), ..BoardPostArgs::default() })),
        (member.clone(), Command::WikiWrite(WikiWrite { project: Some(state.projects[1].clone()), slug: "after-upgrade".into(), title: Some("After the upgrade".into()), summary: Some("Written once upgraded".into()), body: "# Upgraded".into(), ..Default::default() })),
        (
            member.clone(),
            Command::SidebarPageUpsert(SidebarPageUpsert {
                project: Some(state.projects[2].clone()),
                slug: Some("after-upgrade".into()),
                title: Some("After the upgrade".into()),
                bundle_sha256: format!("sha256:{:064x}", 999),
                ..Default::default()
            }),
        ),
        (
            member,
            Command::OutwardRecord(OutwardRecord {
                project: Some(state.projects[2].clone()),
                kind: Some("email".into()),
                counterparty: Some("A supplier".into()),
                references: Some(vec!["REF-AFTER".into()]),
                summary: Some("Recorded after the upgrade".into()),
                ..Default::default()
            }),
        ),
        (
            Actor::Member { member: state.owner.clone() },
            Command::SkillCreate(SkillCreate {
                id: None,
                slug: "after-upgrade".into(),
                name: "Made after the upgrade".into(),
                description: Some("A skill made once upgraded.".into()),
                on: None,
                access: None,
                files: Vec::new(),
                kept: vec![SkillFileEntry { path: "SKILL.md".into(), sha256: sha256_hex(b"# After"), size: 7, executable: false }],
            }),
        ),
        (
            World::agent(&state.hives[2]),
            Command::DecisionRecord(DecisionRecord { title: "Release cadence".into(), statement: "Recorded after the upgrade".into(), ..Default::default() }),
        ),
        (
            Actor::Member { member: state.owner.clone() },
            Command::McpServerAdd(McpServerAdd {
                id: None,
                name: "after-upgrade".into(),
                host_node: studio.clone(),
                transport: McpTransport::Http { url: "http://127.0.0.1:8931/mcp".into(), headers: BTreeMap::new() },
                secrets: Vec::new(),
                on: None,
                access: None,
            }),
        ),
    ]
}

/// The studio laptop every live record pairs (the checked-in one too).
fn studio_of(store: &SqliteStore) -> NodeId {
    store.all::<Node>().unwrap().into_iter().find(|node| node.name == "Studio laptop" && !node.revoked).expect("the studio laptop is paired").id
}

fn apply_after_upgrade(store: &mut SqliteStore, state: &LiveState) {
    let studio = studio_of(store);
    let mut commands = after_upgrade(state, &studio);
    // A contact's wiki (schema 12), where the record keeps a person.
    if let Some(contact) = store.all::<Contact>().unwrap().into_iter().find(|c| !c.is_group() && c.tier() != Tier::Blocked) {
        commands.push((
            Actor::Member { member: state.owner.clone() },
            Command::WikiWrite(WikiWrite { contact: Some(contact.id), slug: "after-upgrade-contact".into(), title: Some("After the upgrade".into()), summary: Some("A contact's page".into()), body: "# Kept".into(), ..Default::default() }),
        ));
    }
    for (n, (actor, command)) in commands.into_iter().enumerate() {
        let name = command.name();
        let envelope = Envelope::new(format!("after-upgrade-{n}"), actor, command);
        if let Err(why) = store.apply(&envelope, state.now + HOUR) {
            panic!("`{name}` was refused after the upgrade: {why}");
        }
    }
    // A deliverable's life in the tables the upgrade made: each command
    // names what the one before made.
    let member = Actor::Member { member: state.owner.clone() };
    let mut sent = 0;
    let mut apply = |store: &mut SqliteStore, actor: &Actor, command: Command| -> Output {
        sent += 1;
        let name = command.name();
        match store.apply(&Envelope::new(format!("after-upgrade-deliverable-{sent}"), actor.clone(), command), state.now + HOUR) {
            Ok(applied) => applied.output,
            Err(why) => panic!("`{name}` was refused after the upgrade: {why}"),
        }
    };
    let register = DeliverableRegister {
        project: Some(state.projects[1].clone()),
        name: Some("Written after the upgrade.xlsx".into()),
        media_type: Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into()),
        source: Some(DeliverableSource::Provider { provider: "Drive".into(), external_id: "after-upgrade".into(), url: Some("https://docs.example/d/after-upgrade".into()) }),
        ..Default::default()
    };
    let Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } = apply(store, &member, Command::DeliverableRegister(register)) else { panic!("no deliverable") };
    let revision = |state: Option<RevisionState>, k: u8, expect_head: Option<DeliverableRevisionId>| DeliverableCommitRevision {
        deliverable: deliverable.clone(),
        state,
        parents: None,
        content_ref: RevisionContentRef::InlinePatch { patch_json: format!("{{\"k\":{k}}}") },
        sha256: format!("{k:02x}").repeat(32),
        byte_size: 64,
        summary: format!("After the upgrade, revision {k}"),
        change_set_summary: None,
        expect_head,
        external_version: None,
        hold_wake: false,
    };
    let Output::Deliverable { deliverable: DeliverableOut::Revision { revision: first, .. } } = apply(store, &member, Command::DeliverableCommitRevision(revision(None, 1, None))) else { panic!("no revision") };
    apply(store, &member, Command::DeliverableCommitRevision(revision(None, 2, Some(first))));
    apply(store, &World::agent(&state.threads[2]), Command::DeliverableCommitRevision(revision(Some(RevisionState::Proposed), 3, None)));
    for (body, sent) in [("A draft written after the upgrade", false), ("A note sent after the upgrade", true)] {
        let note = DeliverableNoteAdd { deliverable: deliverable.clone(), revision: None, selector: DeliverableSelector::Whole, body: body.into(), send: sent, thread: None, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() };
        apply(store, &member, Command::DeliverableNoteAdd(note));
    }
    let notice: NoticeId = match apply(store, &member, Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Pinned after the upgrade".into(), key: None, project: Some(state.projects[1].clone()), thread: None, supersedes: Vec::new() })) {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("no notice: {other:?}"),
    };
    let pin = DeliverablePinRefs { notice: Some(notice), ask: None, deliverables: vec![DeliverableRefBlock { deliverable, revision: None, compare_from: None, title: Some("After the upgrade".into()), summary: None }] };
    apply(store, &member, Command::DeliverablePinRefs(pin));
}

/// What the commands after the upgrade left, read back.
fn assert_after_upgrade(store: &SqliteStore, state: &LiveState) {
    assert!(store.all::<Outcome>().unwrap().iter().any(|o| o.title == "Written after the upgrade" && o.project == state.projects[0]));
    assert!(store.all::<Item>().unwrap().iter().any(|i| i.title == "Filed after the upgrade"));
    let closed = store.find::<Item>(state.open_items[2].as_str()).unwrap().unwrap();
    assert_eq!(closed.state, ItemState::Closed, "{closed:?}");
    assert!(store.all::<WikiPage>().unwrap().iter().any(|p| p.slug == "after-upgrade"));
    if store.all::<Contact>().unwrap().iter().any(|c| !c.is_group() && c.tier() != Tier::Blocked) {
        assert!(store.all::<WikiPage>().unwrap().iter().any(|p| p.slug == "after-upgrade-contact" && p.contact.is_some() && p.project.is_none()));
    }
    assert!(store.all::<OutwardAction>().unwrap().iter().any(|a| a.summary == "Recorded after the upgrade" && a.project.as_ref() == Some(&state.projects[2])));
    assert!(store.all::<SkillRow>().unwrap().iter().any(|s| s.slug == "after-upgrade" && s.version == 1));
    assert!(store.all::<DecisionRow>().unwrap().iter().any(|d| d.statement == "Recorded after the upgrade" && d.project == state.projects[2] && d.decided_by == DecisionAuthor::Agent && d.thread.as_ref() == Some(&state.hives[2])));
    let studio = studio_of(store);
    assert!(store.all::<McpServerRow>().unwrap().iter().any(|m| m.name == "after-upgrade" && m.host_node == studio && m.access == AccessPolicy::host_only(&studio)));
    assert!(store.all::<SidebarPage>().unwrap().iter().any(|p| p.slug == "after-upgrade" && p.project.as_ref() == Some(&state.projects[2]) && p.version == 1));
    // The deliverable written after the upgrade, its lineage, notes and pin.
    let after = store.all::<Deliverable>().unwrap().into_iter().find(|d| d.name == "Written after the upgrade.xlsx").expect("the deliverable is kept");
    assert_eq!((after.project.as_ref(), after.revision_count), (Some(&state.projects[1]), 3));
    let lineage: Vec<DeliverableRevision> = store.all::<DeliverableRevision>().unwrap().into_iter().filter(|r| r.deliverable == after.id).collect();
    let head = lineage.iter().find(|r| Some(&r.id) == after.head_revision.as_ref()).expect("its head is kept");
    assert_eq!((head.seq, head.state), (2, RevisionState::Committed));
    assert!(lineage.iter().any(|r| r.seq == 3 && r.state == RevisionState::Proposed && r.parents == [head.id.clone()]));
    let notes: Vec<DeliverableNote> = store.all::<DeliverableNote>().unwrap().into_iter().filter(|n| n.deliverable == after.id).collect();
    assert_eq!(notes.iter().map(|n| n.batch_state).collect::<std::collections::HashSet<_>>().len(), 2, "a draft and a sent note");
    assert!(store.all::<DeliverablePin>().unwrap().iter().any(|p| p.deliverables.iter().any(|d| d.deliverable == after.id && d.revision.as_ref() == Some(&head.id))));
}

/// Every table the earlier release's file had holds every row it had,
/// verbatim; every table the steps made is there as this build declares
/// it, and empty, but for a table derived from rows that stay, which holds
/// one row for each.
fn assert_kept(path: &Path, before: &Before) {
    let after = dump(path);
    for (table, rows) in &before.old {
        let kept = after.get(table).map(|now| as_written(table, now, rows));
        assert_eq!(kept.as_ref(), Some(rows), "table {table}: every row kept verbatim");
    }
    let conn = raw(path);
    let virtuals: BTreeSet<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL TABLE%'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let made: Vec<&String> = after.keys().filter(|t| !before.old.contains_key(*t)).collect();
    for table in made {
        assert!(before.dump.contains_key(table), "{table} is a table this build declares");
        if virtuals.iter().any(|v| table.starts_with(&format!("{v}_"))) {
            continue;
        }
        if table == "event_kinds" {
            assert_eq!(after[table].len(), after["events"].len(), "{table} is filled from every event");
        } else if DERIVED.contains(&table.as_str()) {
            // The curated tier, backfilled from the rows that stay: one
            // document a live curated row, each with its words.
            assert!(!after[table].is_empty(), "{table} is filled from the record's rules, asks, posts and outcomes");
            assert_eq!(after["curated_doc"].len(), after["curated_fts"].len(), "one search row a document");
        } else {
            assert!(after[table].is_empty(), "{table} is new and empty: {:?}", after[table].first());
        }
    }
    assert_eq!(after.keys().collect::<Vec<_>>(), before.dump.keys().collect::<Vec<_>>(), "the same tables as a record made new");
}

/// Opens a record an earlier release wrote with this build, and checks it
/// came up whole: the steps said, the schema current and as declared,
/// every row of every table it had verbatim (raw and as read), and new
/// rows taken and kept.
fn upgrade_and_check(path: &Path, state: &LiveState, before: &Before, from: u32) {
    let store = SqliteStore::open(path).unwrap();
    assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let total = CURRENT_SCHEMA_VERSION - from;
    let expected: Vec<Progress> = (1..=total).map(|step| Progress::Step { step, total, to: from + step }).collect();
    assert_eq!(steps_seen(), expected, "each step was said as it began");

    assert_same_typed(&typed(&store), &before.typed);
    drop(store);
    let path_conn = raw(path);
    verify_schema(&path_conn).unwrap();
    assert_eq!(shape(&path_conn), fresh_shape(), "one shape, however the record came to it");
    for (table, cols) in DERIVED_COLUMNS {
        for col in *cols {
            assert_eq!(out_of_step(&path_conn, table, col), 0, "{table}.{col} says what each row's body does");
        }
    }
    drop(path_conn);
    assert_eq!(integrity(path), "ok");
    assert_kept(path, before);

    // Written to after the upgrade, on old rows and new tables, and kept.
    let mut store = SqliteStore::open(path).unwrap();
    apply_after_upgrade(&mut store, state);
    drop(store);
    let store = SqliteStore::open(path).unwrap();
    assert_after_upgrade(&store, state);
    assert!(store.revision() > before.typed.revision);
    drop(store);
    assert_eq!(integrity(path), "ok");
}

// -------------------------------------------------- the checked-in record

/// A value as SQL.
fn sql_value(value: rusqlite::types::ValueRef<'_>) -> String {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(f) => format!("{f:?}"),
        ValueRef::Text(text) => format!("'{}'", String::from_utf8_lossy(text).replace('\'', "''")),
        ValueRef::Blob(bytes) => format!("X'{}'", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()),
    }
}

/// Every table, virtual table and index of a file as SQLite keeps it, in
/// the order they were made (a virtual table's shadow tables come with
/// it).
fn ddl(conn: &Connection) -> String {
    let shadows = shadow_tables(conn);
    let made: Vec<(String, String)> = conn
        .prepare("SELECT name, sql FROM sqlite_master WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY rowid")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    made.into_iter().filter(|(name, _)| !shadows.contains(name)).map(|(_, sql)| format!("{sql};\n")).collect()
}

/// Whether a table keeps a rowid of its own that `SELECT *` leaves out.
fn hidden_rowid(conn: &Connection, table: &str) -> bool {
    let sql: String = conn.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [table], |row| row.get(0)).unwrap();
    if sql.to_ascii_uppercase().contains("WITHOUT ROWID") {
        return false;
    }
    let keys: Vec<String> = conn
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(2)?, row.get::<_, i64>(5)?)))
        .unwrap()
        .filter_map(|r| r.ok().filter(|(_, pk)| *pk > 0).map(|(ty, _)| ty))
        .collect();
    !(keys.len() == 1 && keys[0].eq_ignore_ascii_case("INTEGER"))
}

/// A whole record as SQL: its tables as made, then every row of every
/// table (a virtual table's index as its shadow tables hold it), then its
/// schema version, in one transaction.
fn sql_dump(conn: &Connection) -> String {
    let mut out = String::from("BEGIN;\n");
    out.push_str(&ddl(conn));
    let (virtuals, shadows) = (virtual_tables(conn), shadow_tables(conn));
    for table in table_names(conn) {
        if virtuals.contains(&table) {
            continue;
        }
        if shadows.contains(&table) {
            out.push_str(&format!("DELETE FROM \"{table}\";\n"));
        }
        let rowid = hidden_rowid(conn, &table);
        let mut stmt = conn.prepare(&format!("SELECT {}* FROM \"{table}\"{}", if rowid { "rowid, " } else { "" }, if rowid { " ORDER BY rowid" } else { "" })).unwrap();
        let names: Vec<String> = stmt.column_names().iter().map(|n| format!("\"{n}\"")).collect();
        let width = names.len();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let values: Vec<String> = (0..width).map(|n| sql_value(row.get_ref(n).unwrap())).collect();
            out.push_str(&format!("INSERT INTO \"{table}\" ({}) VALUES ({});\n", names.join(", "), values.join(", ")));
        }
    }
    out.push_str(&format!("PRAGMA user_version = {};\nCOMMIT;\n", user_version(conn).unwrap()));
    out
}

fn state_json(state: &LiveState) -> String {
    let ids = |v: &[String]| json!(v);
    let value = json!({
        "owner": state.owner.to_string(),
        "now": state.now,
        "projects": ids(&state.projects.iter().map(ToString::to_string).collect::<Vec<_>>()),
        "outcomes": ids(&state.outcomes.iter().map(ToString::to_string).collect::<Vec<_>>()),
        "threads": ids(&state.threads.iter().map(ToString::to_string).collect::<Vec<_>>()),
        "hives": ids(&state.hives.iter().map(ToString::to_string).collect::<Vec<_>>()),
        "open_items": ids(&state.open_items.iter().map(ToString::to_string).collect::<Vec<_>>()),
        "open_asks": ids(&state.open_asks.iter().map(ToString::to_string).collect::<Vec<_>>()),
    });
    format!("{}\n", serde_json::to_string_pretty(&value).unwrap())
}

/// The ids in the checked-in record.
fn checked_in_state() -> LiveState {
    let value: serde_json::Value = serde_json::from_str(RECORD_V3_IDS).expect("record-v3.ids.json");
    fn list<T: std::str::FromStr>(value: &serde_json::Value, key: &str) -> Vec<T>
    where
        T::Err: std::fmt::Debug,
    {
        value[key].as_array().unwrap_or_else(|| panic!("{key}")).iter().map(|id| id.as_str().unwrap().parse().unwrap()).collect()
    }
    LiveState {
        owner: value["owner"].as_str().unwrap().parse().unwrap(),
        now: value["now"].as_i64().unwrap(),
        projects: list(&value, "projects"),
        outcomes: list(&value, "outcomes"),
        threads: list(&value, "threads"),
        hives: list(&value, "hives"),
        open_items: list(&value, "open_items"),
        open_asks: list(&value, "open_asks"),
    }
}

const FIXTURE_NOTE: &str = "-- Written once by `write_the_checked_in_fixtures` (upgrade_rollback_live_state.rs)\n\
     -- with the schema 3 build, from synthetic data. Never write it again: later\n\
     -- builds must bring this up as it is.\n";

/// Writes the checked-in fixtures. Run once, with the schema 3 build:
/// `PILL_WRITE_FIXTURES=1 cargo test -p pill-hub --test
/// upgrade_rollback_live_state write_the_checked_in_fixtures -- --ignored`.
#[test]
#[ignore = "writes the checked-in fixtures; run by hand with PILL_WRITE_FIXTURES=1"]
fn write_the_checked_in_fixtures() {
    if std::env::var_os("PILL_WRITE_FIXTURES").is_none() {
        return;
    }
    assert_eq!(CURRENT_SCHEMA_VERSION, 3, "the fixtures are of schema 3");
    let _serial = serial();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::create_dir_all(&out).unwrap();
    for at in 1..=3u32 {
        let mut conn = Connection::open_in_memory().unwrap();
        assert_eq!(migrate_with(&mut conn, at, None, MIGRATIONS).unwrap(), at);
        std::fs::write(out.join(format!("record-v{at}.schema.sql")), format!("{FIXTURE_NOTE}{}", ddl(&conn))).unwrap();
    }
    let scratch = Scratch::new("write-fixtures");
    let path = scratch.0.join("record.db");
    let state = live_record(&path, true);
    std::fs::write(out.join("record-v3.sql"), format!("{FIXTURE_NOTE}{}", sql_dump(&raw(&path)))).unwrap();
    std::fs::write(out.join("record-v3.ids.json"), state_json(&state)).unwrap();
}

/// The checked-in schema 3 record, taken back to schema `at` as
/// `fixture` takes this build's own back, at `path`.
fn from_checked_in(path: &Path, at: u32) -> Before {
    raw(path).execute_batch(RECORD_V3).unwrap();
    assert_eq!(user_version(&raw(path)).unwrap(), CHECKED_IN);
    assert_eq!(shape(&raw(path)), shape(&frozen(CHECKED_IN)), "the checked-in record is of the checked-in schema 3");
    assert_eq!(integrity(path), "ok");
    prune_later(path, at);
    // What this build reads in it, on a copy brought up to the current
    // schema.
    let copy = path.with_extension("current.db");
    std::fs::copy(path, &copy).unwrap();
    let store = SqliteStore::open(&copy).unwrap();
    let typed = typed(&store);
    drop(store);
    let dump = dump(&copy);
    downgrade(path, at, DERIVED);
    let old = self::dump(path);
    Before { dump, typed, old }
}

/// Whether `again` keeps every field `stored` had, with its value, at
/// every depth: an object may gain fields (a later build's, defaulted), but
/// none it had is dropped or renamed; a list keeps its length and each
/// element is held to the same; any other value is kept as it was.
fn check_kept_fields(ctx: &str, stored: &serde_json::Value, again: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    match (stored, again) {
        (Value::Object(stored), Value::Object(again)) => {
            for (field, value) in stored {
                let got = again.get(field).ok_or_else(|| format!("{ctx}: field `{field}` is not kept as stored (dropped or renamed)"))?;
                check_kept_fields(&format!("{ctx}.{field}"), value, got)?;
            }
            Ok(())
        }
        (Value::Array(stored), Value::Array(again)) => {
            if stored.len() != again.len() {
                return Err(format!("{ctx}: {} elements stored, {} read back", stored.len(), again.len()));
            }
            for (i, (value, got)) in stored.iter().zip(again).enumerate() {
                check_kept_fields(&format!("{ctx}[{i}]"), value, got)?;
            }
            Ok(())
        }
        _ if again == stored => Ok(()),
        _ => Err(format!("{ctx}: is not kept as stored: stored {stored}, read back {again}")),
    }
}

/// Every row a build before this one stored is read by this one, and
/// written out again keeps every field it had, with its value: no field
/// renamed or dropped without a step.
fn assert_bodies_read(path: &Path) {
    let conn = raw(path);
    let tables = table_names(&conn);
    let mut read = 0;
    for kind in RowKind::ALL {
        let table = format!("r_{}", kind.as_str());
        assert!(tables.contains(&table), "{table}");
        let bodies: Vec<(String, String)> = conn
            .prepare(&format!("SELECT id, body FROM \"{table}\" WHERE gone = 0"))
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for (id, body) in bodies {
            let row = AnyRow::from_json(*kind, &body).unwrap_or_else(|err| panic!("{kind:?} {id} does not read: {err}\n{body}"));
            let stored: serde_json::Value = serde_json::from_str(&body).unwrap();
            let again = serde_json::to_value(&row).unwrap()["row"].clone();
            assert!(stored.is_object(), "{kind:?} {id}: {body}");
            check_kept_fields(&format!("{kind:?} {id}"), &stored, &again).unwrap_or_else(|err| panic!("{err}"));
            read += 1;
        }
    }
    assert!(read > 100, "{read} rows read");
}

// ------------------------------------------------------------------- tests

/// The tables and indexes schema 1, 2 and 3 made, as checked in, are
/// brought up by this build to the shape it makes new. A table, column or
/// index changed without a step fails here.
#[test]
fn the_shapes_earlier_releases_made_are_brought_up_to_this_builds() {
    let _serial = serial();
    let scratch = Scratch::new("shapes");
    let fresh = fresh_shape();
    for at in 1..=CHECKED_IN {
        let path = scratch.0.join(format!("v{at}.db"));
        let conn = raw(&path);
        conn.execute_batch(SCHEMA_DDL[at as usize - 1]).unwrap();
        conn.pragma_update(None, "user_version", at).unwrap();
        drop(conn);
        let store = SqliteStore::open(&path).unwrap_or_else(|err| panic!("a record of schema {at}, as that release made it, is refused: {err}"));
        assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
        drop(store);
        let conn = raw(&path);
        verify_schema(&conn).unwrap();
        assert_eq!(shape(&conn), fresh, "brought up from schema {at}, it has the shape of a record made new");
    }
    // Each release kept every table and index of the one before.
    for at in 2..=CHECKED_IN {
        let (before, after) = (frozen(at - 1), frozen(at));
        assert!(table_names(&before).is_subset(&table_names(&after)), "schema {at} kept schema {}'s tables", at - 1);
        assert!(index_names(&before).is_subset(&index_names(&after)), "schema {at} kept schema {}'s indexes", at - 1);
    }
}

/// A record the schema 3 build wrote (checked in, rows and all), and the
/// same taken back to schema 2 and 1, are brought up by this build with
/// every row of every table verbatim, every row read as it was read, every
/// stored body still read with every field it had, and new rows taken.
#[test]
fn a_record_an_earlier_release_wrote_is_brought_up_with_every_row_and_body() {
    let _serial = serial();
    let scratch = Scratch::new("written");
    let state = checked_in_state();
    for at in (1..=CHECKED_IN).rev() {
        let path = scratch.0.join(format!("v{at}.db"));
        let before = from_checked_in(&path, at);
        // Written by the schema 3 build: no wiki pictures, outward
        // actions, hub skills, sidebar pages, integrations, deliverables or
        // decisions yet.
        assert_lived_in(&before.typed, at >= 2, false, false, false, false, false, false, false);
        progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
        upgrade_and_check(&path, &state, &before, at);
        assert_bodies_read(&path);
        assert_dictation_cleanup_defaulted(&path, at);
    }
}

/// The dictation row the schema 3 build wrote, before cleanup could skip
/// short dictations, reads with cleanup as it was stored (off, no prompt)
/// and the short-dictation skip at its defaults.
fn assert_dictation_cleanup_defaulted(path: &Path, at: u32) {
    use rusqlite::OptionalExtension;
    let body: Option<String> = raw(path)
        .query_row("SELECT body FROM r_dictation WHERE id = ?1 AND gone = 0", [DICTATION_KEY], |row| row.get(0))
        .optional()
        .unwrap();
    let Some(body) = body else {
        assert!(at < CHECKED_IN, "the schema 3 record's dictation row is kept, brought up from schema {at}");
        return;
    };
    let dictation: Dictation = serde_json::from_str(&body).unwrap_or_else(|err| panic!("the dictation row does not read: {err}\n{body}"));
    let cleanup = &dictation.cleanup;
    assert!(!cleanup.enabled, "brought up from schema {at}: cleanup stays off");
    assert!(cleanup.prompt.is_empty(), "brought up from schema {at}: cleanup prompt stays empty");
    assert!(cleanup.skip_short, "brought up from schema {at}: short dictations skip cleanup by default");
    assert_eq!(cleanup.short_max_words, pill_proto::dictation::DEFAULT_SHORT_MAX_WORDS, "brought up from schema {at}");
}

/// A field a later build adds, defaulted, at any depth, is no change; a
/// field dropped, renamed or changed, or a list of another length, is.
#[test]
fn a_stored_body_is_kept_when_read_back_with_new_defaulted_fields_only() {
    let stored = json!({
        "cleanup": { "enabled": false, "prompt": "" },
        "vocab": [{ "term": "Kubernetes", "aliases": ["kube"] }],
        "rev": 15,
    });
    let kept = |again: serde_json::Value| check_kept_fields("Dictation dictation", &stored, &again);

    // New defaulted fields, in a nested object and in a list's element.
    kept(json!({
        "cleanup": { "enabled": false, "prompt": "", "skip_short": true, "short_max_words": 40 },
        "vocab": [{ "term": "Kubernetes", "aliases": ["kube"], "note": "" }],
        "rev": 15,
        "created_rev": 0,
    }))
    .unwrap();

    let refused = |again: serde_json::Value, says: &str| {
        let err = kept(again).expect_err(says);
        assert!(err.starts_with("Dictation dictation"), "{err}");
        assert!(err.contains(says), "`{err}` names `{says}`");
    };
    // A nested field dropped, or renamed.
    refused(json!({ "cleanup": { "enabled": false }, "vocab": [{ "term": "Kubernetes", "aliases": ["kube"] }], "rev": 15 }), "Dictation dictation.cleanup: field `prompt`");
    refused(json!({ "cleanup": { "enabled": false, "instructions": "" }, "vocab": [{ "term": "Kubernetes", "aliases": ["kube"] }], "rev": 15 }), "field `prompt`");
    // A nested value changed.
    refused(json!({ "cleanup": { "enabled": true, "prompt": "" }, "vocab": [{ "term": "Kubernetes", "aliases": ["kube"] }], "rev": 15 }), "Dictation dictation.cleanup.enabled");
    // Another type: an object read back as null.
    refused(json!({ "cleanup": null, "vocab": [{ "term": "Kubernetes", "aliases": ["kube"] }], "rev": 15 }), "Dictation dictation.cleanup: is not kept");
    // A list of another length, at the top and nested.
    refused(json!({ "cleanup": { "enabled": false, "prompt": "" }, "vocab": [], "rev": 15 }), "Dictation dictation.vocab: 1 elements stored, 0 read back");
    refused(json!({ "cleanup": { "enabled": false, "prompt": "" }, "vocab": [{ "term": "Kubernetes", "aliases": [] }], "rev": 15 }), "Dictation dictation.vocab[0].aliases: 1 elements stored");
    // A field of a list's element dropped, or changed.
    refused(json!({ "cleanup": { "enabled": false, "prompt": "" }, "vocab": [{ "aliases": ["kube"] }], "rev": 15 }), "Dictation dictation.vocab[0]: field `term`");
    refused(json!({ "cleanup": { "enabled": false, "prompt": "" }, "vocab": [{ "term": "kubernetes", "aliases": ["kube"] }], "rev": 15 }), "Dictation dictation.vocab[0].term");
    // A top-level field dropped.
    refused(json!({ "cleanup": { "enabled": false, "prompt": "" }, "vocab": [{ "term": "Kubernetes", "aliases": ["kube"] }] }), "field `rev`");
}

/// A record from the first release (schema 1, before the wiki and the
/// Assistant), full of a workspace's rows, is brought up by this build one
/// step at a time, each step said, with every row of every table kept.
#[test]
fn a_live_record_from_schema_1_is_brought_up_with_every_row() {
    let _serial = serial();
    let scratch = Scratch::new("v1");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 1, false);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 1);
}

/// A record from the second release (schema 2, with the wiki), its pages
/// and revisions included, is brought up the same way.
#[test]
fn a_live_record_from_schema_2_is_brought_up_with_its_wiki() {
    let _serial = serial();
    let scratch = Scratch::new("v2");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 2, true);
    assert!(before.old.get("r_wiki_page").is_some_and(|rows| rows.len() >= 3), "the wiki is kept in the schema 2 file");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 2);
}

/// A record of the release before this one (schema 5: the wiki's
/// pictures and Memory's curated tier, no outward actions), full, is
/// brought up by the sixth step: every row kept, the outward actions'
/// table made empty, and new actions taken after.
#[test]
fn a_live_record_from_schema_5_is_brought_up_with_its_outward_actions_table() {
    let _serial = serial();
    let scratch = Scratch::new("v5");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 5, true);
    assert!(before.old.get("r_wiki_asset").is_some_and(|rows| rows.len() >= 3), "the wiki's pictures are kept in the schema 5 file");
    assert!(!before.old.contains_key("r_outward_action"), "no outward actions before schema 6");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 5);
}

/// A record of the release before this one (schema 6: outward actions, no
/// hub-kept skills or MCP servers), full, is brought up by the seventh
/// step: every row kept, the skills' and MCP servers' tables made empty,
/// and new ones taken after.
#[test]
fn a_live_record_from_schema_6_is_brought_up_with_its_skills_and_mcp_servers_tables() {
    let _serial = serial();
    let scratch = Scratch::new("v6");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 6, true);
    assert!(before.old.get("r_outward_action").is_some_and(|rows| rows.len() >= 3), "the outward actions are kept in the schema 6 file");
    assert!(!before.old.contains_key("r_skill") && !before.old.contains_key("r_mcp_server"), "no hub skills or MCP servers before schema 7");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 6);
}

/// A record of the release before this one (schema 7: the hub's skills
/// and MCP servers, no sidebar pages), full, is brought up by the eighth
/// step: every row kept, the sidebar pages' tables made empty, and new
/// pages taken after.
#[test]
fn a_live_record_from_schema_7_is_brought_up_with_its_sidebar_pages_tables() {
    let _serial = serial();
    let scratch = Scratch::new("v7");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 7, true);
    assert!(before.old.get("r_skill").is_some_and(|rows| rows.len() >= 3), "the hub's skills are kept in the schema 7 file");
    assert!(!before.old.contains_key("r_sidebar_page") && !before.old.contains_key("r_sidebar_page_entry"), "no sidebar pages before schema 8");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 7);
}

/// A record of the release before this one (schema 8: sidebar pages, no
/// integrations' profiles), full, is brought up by the ninth step: every
/// row kept, the integrations' tables made empty (Git accounts are moved
/// by a command, never by the step), and new rows taken after.
#[test]
fn a_live_record_from_schema_8_is_brought_up_with_its_integrations_tables() {
    let _serial = serial();
    let scratch = Scratch::new("v8");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 8, true);
    assert!(before.old.contains_key("r_sidebar_page"), "the sidebar pages' table is in the schema 8 file");
    assert!(before.old.keys().all(|table| !table.starts_with("r_integration_")), "no integrations' profiles before schema 9");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 8);
}

/// A record of the release before this one (schema 9: integrations'
/// profiles, no deliverables), full, is brought up by the tenth step: every
/// row kept, the deliverables' tables made empty, and new ones taken after.
#[test]
fn a_live_record_from_schema_9_is_brought_up_with_its_deliverables_tables() {
    let _serial = serial();
    let scratch = Scratch::new("v9");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 9, true);
    assert!(before.old.keys().any(|table| table.starts_with("r_integration_")), "the integrations' tables are kept in the schema 9 file");
    assert!(!before.old.keys().any(|table| table.starts_with("r_deliverable")), "no deliverables before schema 10");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 9);
}

/// A record of the release before this one (schema 10: deliverables, no
/// view that acts), full, is brought up by the eleventh step, which changes
/// no table: every row kept. Then a view acts in it (a message it sends, a
/// board post, a thread it starts), each read back as the view's; and the
/// schema 10 build refuses that record, untouched, rather than open it and
/// fail on the first row naming a view.
#[test]
fn a_live_record_from_schema_10_is_brought_up_and_a_view_that_acts_is_refused_by_the_build_before() {
    let _serial = serial();
    let scratch = Scratch::new("v10");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 10, true);
    assert!(before.old.keys().any(|table| table.starts_with("r_deliverable")), "deliverables' tables are in the schema 10 file");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 10);

    // A view acts in the record brought up: as itself, never the member.
    let mut store = SqliteStore::open(&path).unwrap();
    let at = state.now + 2 * HOUR;
    let mut apply = |n: &str, actor: Actor, command: Command| -> Applied {
        let name = command.name();
        store.apply(&Envelope::new(format!("view-{n}"), actor, command), at).unwrap_or_else(|why| panic!("`{name}` was refused: {why}"))
    };
    let member = Actor::Member { member: state.owner.clone() };
    let project = state.projects[0].clone();
    let board = SidebarPageUpsert { project: Some(project.clone()), slug: Some("triage-view".into()), title: Some("Triage".into()), icon: Some("inbox".into()), bundle_sha256: format!("sha256:{:064x}", 900), ..Default::default() };
    let page = match apply("page", member, Command::SidebarPageUpsert(board)).output {
        Output::SidebarPage { id, .. } => id,
        other => panic!("{other:?}"),
    };
    let view = Actor::Page { page: page.clone(), member: state.owner.clone() };
    let worker = state.threads[0].clone();
    apply("send", view.clone(), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "[via view] retry the deploy".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    apply("post", view.clone(), Command::BoardPost(BoardPostArgs { project: Some(project.clone()), channel: Some("ops/views".into()), body: "Deploy retried".into(), ..Default::default() }));
    let started: ThreadId = made(&apply("thread", view, Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Follow up" })).unwrap())));
    let thread = store.find::<Thread>(started.as_str()).unwrap().unwrap();
    assert!(matches!(&thread.origin, ThreadOrigin::Page { page: from } if from == &page), "{:?}", thread.origin);
    let sent = store.find::<Thread>(worker.as_str()).unwrap().unwrap();
    assert!(sent.queued.iter().any(|m| matches!(&m.by, Actor::Page { .. })), "{:?}", sent.queued);
    drop(store);
    assert_eq!(integrity(&path), "ok");

    // The schema 10 build refuses it, to read or to write, and changes not
    // a byte of it.
    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 10, &MIGRATIONS[..10]).unwrap_err(), migrate_with(&mut old_reader, 10, None, &MIGRATIONS[..10]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 10, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of the release before this one (schema 11: views that act, no
/// contact wikis), full, is brought up by the twelfth step: every row kept
/// (the wiki's rows with an empty `contact`), and contact wikis taken
/// after.
#[test]
fn a_live_record_from_schema_11_is_brought_up_with_contact_wikis() {
    let _serial = serial();
    let scratch = Scratch::new("v11");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 11, true);
    assert!(before.old.get("r_wiki_page").is_some_and(|rows| rows.len() >= 3), "the wiki's pages are kept in the schema 11 file");
    let conn = raw(&path);
    assert!(!columns_of(&conn, "r_wiki_page").contains(&"contact".to_owned()), "no contact wikis before schema 12");
    drop(conn);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 11);
}

/// A record of the release before this one (schema 12: contact wikis, no
/// decision ledger), full, is brought up by the thirteenth step: every row
/// kept, the decisions' table made empty (and nothing of it in the curated
/// tier), and new decisions taken after.
#[test]
fn a_live_record_from_schema_12_is_brought_up_with_its_decisions_table() {
    let _serial = serial();
    let scratch = Scratch::new("v12");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 12, true);
    let conn = raw(&path);
    assert!(columns_of(&conn, "r_wiki_page").contains(&"contact".to_owned()), "contact wikis are in the schema 12 file");
    drop(conn);
    assert!(!before.old.contains_key("r_decision"), "no decisions before schema 13");
    assert!(!before.old.get("curated_doc").into_iter().flatten().any(|row| row.contains("\"decision\"")), "nor any decision in the curated tier");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 12);
}

/// A record of the release before this one (schema 13: the decision
/// ledger, no retention provenance), full, is brought up by the fourteenth
/// step: every row kept, retention provenance made empty (nothing was
/// tagged before it), and every row's JSON read as it was.
#[test]
fn a_live_record_from_schema_13_is_brought_up_with_retention_provenance() {
    let _serial = serial();
    let scratch = Scratch::new("v13");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 13, true);
    assert!(before.old.contains_key("r_decision"), "decisions are in the schema 13 file");
    assert!(!before.old.contains_key("retention_provenance"), "no provenance before schema 14");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 13);
    let after = dump(&path);
    assert_eq!(after.get("retention_provenance").map(Vec::len), Some(0), "made empty: nothing to backfill");
}

/// A record of the release before this one (schema 14: retention
/// provenance, no integration sessions), full, brought to schema 15
/// (NI-P4): every row kept, the sessions' table made empty, and the record
/// taken and written to after.
#[test]
fn a_live_record_from_schema_14_upgrades_to_15_with_its_integration_sessions_table() {
    let _serial = serial();
    let scratch = Scratch::new("v14");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 14, true);
    let conn = raw(&path);
    assert!(table_names(&conn).contains("retention_provenance"), "retention provenance is in the schema 14 file");
    assert!(!table_names(&conn).contains("r_integration_session"), "no integration sessions before schema 15");
    drop(conn);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 14);
    let conn = raw(&path);
    assert!(table_names(&conn).contains("r_integration_session"), "made by the step");
    assert_eq!(count(&conn, "r_integration_session"), 0, "nothing backfilled");
}

/// A record of the release before this one (schema 15: integration
/// sessions, no shared assistant notes), full, brought to schema 16
/// (Assistant Hive Mind S1): every row kept, the notes' table made empty
/// (and nothing of it in the curated tier), and the record taken and
/// written to after.
#[test]
fn a_live_record_from_schema_15_upgrades_to_16_with_its_assistant_notes_table() {
    let _serial = serial();
    let scratch = Scratch::new("v15");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 15, true);
    let conn = raw(&path);
    assert!(table_names(&conn).contains("r_integration_session"), "integration sessions are in the schema 15 file");
    assert!(!table_names(&conn).contains("r_assistant_note"), "no shared assistant notes before schema 16");
    drop(conn);
    assert!(!before.old.get("curated_doc").into_iter().flatten().any(|row| row.contains("\"assistant_note\"")), "nor any note in the curated tier");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 15);
    let conn = raw(&path);
    assert!(table_names(&conn).contains("r_assistant_note"), "made by the step");
    assert_eq!(count(&conn, "r_assistant_note"), 0, "nothing backfilled");
}

/// A record of the release before this one (schema 16: shared assistant
/// notes, every folder a project sends a bare path), full, is brought up
/// by the seventeenth step, which changes no table: every row kept, and a
/// folder bound to the studio laptop then set and read back. The schema 16
/// build refuses that record, untouched, rather than open it and fail on
/// the project whose folder names its machine.
#[test]
fn a_live_record_from_schema_16_is_brought_up_and_a_folder_on_one_machine_is_refused_by_the_build_before() {
    let _serial = serial();
    let scratch = Scratch::new("v16");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 16, true);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 16);

    let mut store = SqliteStore::open(&path).unwrap();
    let studio = studio_of(&store);
    let project = state.projects[0].clone();
    let folders = vec![SentFolder::on_node("/srv/launch", studio.clone()), SentFolder::unbound("~/work/launch")];
    let set = Command::ProjectSetSent(ProjectSetSent { project: project.clone(), sent: Sent { folders: folders.clone(), ..Sent::default() } });
    store.apply(&Envelope::new("bound-folder", Actor::Member { member: state.owner.clone() }, set), state.now + 2 * HOUR).unwrap();
    assert_eq!(store.find::<Project>(project.as_str()).unwrap().unwrap().settings.sent.folders, folders);
    drop(store);
    assert_eq!(integrity(&path), "ok");

    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 16, &MIGRATIONS[..16]).unwrap_err(), migrate_with(&mut old_reader, 16, None, &MIGRATIONS[..16]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 16, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of schema 17 (a project's folders
/// may name their machine, no word on folder access), full, is brought up
/// by the eighteenth step, which changes no table: every row kept, every
/// thread on every folder as before, and the workspace, a machine and a
/// project then held to fine-grained access, read back. The schema 17 build
/// refuses that record, untouched: it would open it, drop those words
/// unread, and give every thread every folder again.
#[test]
fn a_live_record_from_schema_17_is_brought_up_and_fine_grained_folders_are_refused_by_the_build_before() {
    let _serial = serial();
    let scratch = Scratch::new("v17");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 17, true);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 17);

    let mut store = SqliteStore::open(&path).unwrap();
    let studio = studio_of(&store);
    let project = state.projects[0].clone();
    let workspace = |store: &SqliteStore| store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert_eq!(workspace(&store).folder_access, FolderAccessMode::AllFolders, "as every record before it");
    let fine = FolderAccessMode::FineGrained;
    for (n, set) in [
        Command::WorkspaceSetFolderAccess(SetFolderAccess { mode: fine }),
        Command::NodeSetFolderAccess(NodeSetFolderAccess { node: studio.clone(), mode: Some(fine) }),
        Command::ProjectSetFolderAccess(ProjectSetFolderAccess { project: project.clone(), node: Some(studio.clone()), mode: Some(fine) }),
    ]
    .into_iter()
    .enumerate()
    {
        store.apply(&Envelope::new(format!("fine-{n}"), Actor::Member { member: state.owner.clone() }, set), state.now + 2 * HOUR).unwrap();
    }
    assert_eq!(workspace(&store).folder_access, fine);
    let node = store.find::<Node>(studio.as_str()).unwrap().unwrap();
    let settings = store.find::<Project>(project.as_str()).unwrap().unwrap().settings;
    assert_eq!((node.folder_access, settings.folder_access_on(&studio)), (Some(fine), Some(fine)));
    drop(store);
    assert_eq!(integrity(&path), "ok");

    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 17, &MIGRATIONS[..17]).unwrap_err(), migrate_with(&mut old_reader, 17, None, &MIGRATIONS[..17]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 17, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of schema 18 (no composer's snippets nor drafts), full, brought
/// to schema 19 (C12, C13) and after: every row kept, both tables made
/// empty, and the record taken and written to after. The schema 18 build
/// refuses it then, untouched.
#[test]
fn a_live_record_from_schema_18_upgrades_to_19_with_its_snippets_and_drafts_tables() {
    let _serial = serial();
    let scratch = Scratch::new("v18");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 18, true);
    let conn = raw(&path);
    assert!(table_names(&conn).contains("r_assistant_note"), "shared assistant notes are in the schema 18 file");
    for table in ["r_snippet", "r_composer_draft"] {
        assert!(!table_names(&conn).contains(table), "no {table} before schema 19");
    }
    drop(conn);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 18);
    let conn = raw(&path);
    for table in ["r_snippet", "r_composer_draft"] {
        assert!(table_names(&conn).contains(table), "{table} is made by the step");
        assert_eq!(count(&conn, table), 0, "{table}: nothing backfilled");
    }
    drop(conn);

    let mut store = SqliteStore::open(&path).unwrap();
    let draft = Command::ComposerDraftPut(ComposerDraftPut { target: "new:home".into(), words: "Half a".into(), client_updated_at: 1, ..Default::default() });
    store.apply(&Envelope::new("first-draft", Actor::Member { member: state.owner.clone() }, draft), state.now + 2 * HOUR).unwrap();
    drop(store);
    assert_eq!(integrity(&path), "ok");
    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 18, &MIGRATIONS[..18]).unwrap_err(), migrate_with(&mut old_reader, 18, None, &MIGRATIONS[..18]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 18, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of schema 19 (a job's thread and
/// state in its body alone), full, brought to schema 20: every row kept,
/// each job's columns filled from its body, a removed one's too, and the
/// jobs listed by them as they were by their bodies. The schema 19 build
/// refuses it then, untouched.
#[test]
fn a_live_record_from_schema_19_upgrades_to_20_with_its_jobs_threads_and_states() {
    let _serial = serial();
    let scratch = Scratch::new("v19");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 19, true);
    let conn = raw(&path);
    assert_eq!(columns_of(&conn, "r_job"), ["id", "rev", "created_rev", "gone", "body"], "nothing beside a job's body before schema 20");
    type Key = (String, Option<String>, Option<String>);
    let keys: Vec<Key> = conn
        .prepare("SELECT id, json_extract(body, '$.thread'), json_extract(body, '$.state') FROM r_job WHERE gone = 0 ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(keys.len() >= 9 && keys.iter().all(|(_, thread, state)| thread.is_some() && state.is_some()), "{keys:?}");
    drop(conn);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 19);

    let store = SqliteStore::open(&path).unwrap();
    let listed = |state: Option<&str>| -> Vec<(String, Option<String>)> { store.job_keys(state, None).unwrap().into_iter().map(|key| (key.id, key.thread)).collect() };
    let said = |of: Option<&str>| -> Vec<(String, Option<String>)> { keys.iter().filter(|(_, _, state)| of.is_none() || state.as_deref() == of).map(|(id, thread, _)| (id.clone(), thread.clone())).collect() };
    for of in [None, Some("done"), Some("failed"), Some("stopped")] {
        assert!(!said(of).is_empty(), "{of:?}");
        assert_eq!(listed(of), said(of), "{of:?}");
    }
    assert!(listed(Some("running")).is_empty() && listed(Some("queued")).is_empty());
    let mut threads = store.job_threads().unwrap();
    threads.sort();
    assert_eq!(threads, said(None));
    drop(store);
    assert_eq!(integrity(&path), "ok");

    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 19, &MIGRATIONS[..19]).unwrap_err(), migrate_with(&mut old_reader, 19, None, &MIGRATIONS[..19]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 19, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of schema 20 (a View's approvals say neither the rules nor the
/// schedule they were given for), full, brought to schema 21 and after:
/// every row kept and no table changed. The schema 20 build refuses it
/// then, untouched, rather than fail on an open ask for a View's folders or
/// drop what an approval was given for.
#[test]
fn a_live_record_from_schema_20_upgrades_to_21_with_its_views_approvals_as_they_were() {
    let _serial = serial();
    let scratch = Scratch::new("v20");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 20, true);
    let tables = table_names(&raw(&path));
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 20);
    let after = table_names(&raw(&path));
    assert!(tables.is_subset(&after), "no table is dropped");
    let later = made_after(20);
    assert_eq!(after.difference(&tables).filter(|table| !later.contains(*table)).map(String::as_str).collect::<Vec<_>>(), EVERY_OPEN_MAKES);
    assert_eq!(shape(&frozen(20)), shape(&frozen(21)), "the step changes no table");
    assert_eq!(integrity(&path), "ok");
    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 20, &MIGRATIONS[..20]).unwrap_err(), migrate_with(&mut old_reader, 20, None, &MIGRATIONS[..20]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 20, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of schema 21 (a sandbox's RAM is a whole number of GiB), full,
/// brought to schema 22 and after: every row kept and no table changed by
/// the step. The schema 21 build refuses it then, untouched, rather than
/// fail on a workspace whose sandbox provider says half a GiB.
#[test]
fn a_live_record_from_schema_21_upgrades_to_22_with_no_table_changed() {
    let _serial = serial();
    let scratch = Scratch::new("v21");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 21, true);
    let tables = table_names(&raw(&path));
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 21);
    let after = table_names(&raw(&path));
    assert!(tables.is_subset(&after), "no table is dropped");
    let later = made_after(21);
    assert_eq!(after.difference(&tables).filter(|table| !later.contains(*table)).map(String::as_str).collect::<Vec<_>>(), EVERY_OPEN_MAKES);
    assert_eq!(shape(&frozen(21)), shape(&frozen(22)), "the step changes no table");
    assert_eq!(integrity(&path), "ok");
    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 21, &MIGRATIONS[..21]).unwrap_err(), migrate_with(&mut old_reader, 21, None, &MIGRATIONS[..21]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 21, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// A record of the release before this one (schema 22: no row says how
/// replies are read aloud), full, brought to schema 23: every row kept and
/// `r_tts` made empty, the one table the step adds. Read aloud is then set,
/// and a thread's change to it asked. The schema 22 build refuses that
/// record, untouched, rather than open it and fail on the open ask, whose
/// command it does not know.
#[test]
fn a_live_record_from_schema_22_upgrades_to_23_with_its_read_aloud_table() {
    let _serial = serial();
    let scratch = Scratch::new("v22");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 22, true);
    let tables = table_names(&raw(&path));
    assert!(!tables.contains("r_tts"), "no r_tts before schema 23");
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 22);
    let conn = raw(&path);
    let after = table_names(&conn);
    assert!(tables.is_subset(&after), "no table is dropped");
    assert_eq!(count(&conn, "r_tts"), 0, "nothing backfilled");
    drop(conn);
    assert_eq!(table_names(&frozen(23)).difference(&table_names(&frozen(22))).map(String::as_str).collect::<Vec<_>>(), ["r_tts"], "the one table the step adds");

    let mut store = SqliteStore::open(&path).unwrap();
    let set = |args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": "tts.set_config", "args": args })).unwrap() };
    let cloud = set(serde_json::json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "key_ref": "tts:openai" }));
    store.apply(&Envelope::new("read-aloud", Actor::Member { member: state.owner.clone() }, cloud), state.now + 2 * HOUR).unwrap();
    assert_eq!(store.find::<Tts>(TTS_KEY).unwrap().unwrap().config.key_ref, "tts:openai");
    let moved = set(serde_json::json!({ "key_ref": "tts:other" }));
    let asked = store.apply(&Envelope::new("read-aloud-asked", World::agent(&state.threads[0]), moved), state.now + 2 * HOUR).unwrap();
    let Output::Raised { ask } = asked.output else { panic!("not asked: {:?}", asked.output) };
    drop(store);
    let body: String = raw(&path).query_row("SELECT body FROM r_ask WHERE id = ?1", [ask.id.as_str()], |row| row.get(0)).unwrap();
    assert!(body.contains("tts.set_config"), "the premise: {body}");
    assert_eq!(integrity(&path), "ok");

    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 22, &MIGRATIONS[..22]).unwrap_err(), migrate_with(&mut old_reader, 22, None, &MIGRATIONS[..22]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 22, .. }), "{err}");
    }
    drop(old_reader);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
}

/// The step that comes next: a record of this release (schema 23), full,
/// is brought one step on (with `--features next-schema`, by the real
/// twenty-fourth step through the store; without it, by the same kind of step
/// run directly), every row kept and the new table filled from every event.
/// The schema 24 file is then refused by a schema 23 reader and writer
/// alike, and not a byte of it changes.
#[test]
fn a_live_record_takes_the_next_step_and_an_older_build_refuses_it_untouched() {
    let _serial = serial();
    let scratch = Scratch::new("next");
    let path = scratch.0.join("record.db");
    // Without the feature the record is at 23 already and nothing is
    // dropped; with it, the twenty-fourth step's table is derived from the events.
    let (_state, before) = fixture(&path, 23, true);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();

    #[cfg(feature = "next-schema")]
    {
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), 24);
        assert_same_typed(&typed(&store), &before.typed);
        drop(store);
        assert_eq!(steps_seen(), vec![Progress::Step { step: 1, total: 1, to: 24 }]);
    }
    #[cfg(not(feature = "next-schema"))]
    {
        fn event_kinds(conn: &Connection) -> rusqlite::Result<()> {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS event_kinds (seq INTEGER PRIMARY KEY, kind TEXT NOT NULL, at INTEGER NOT NULL);\
                 INSERT OR IGNORE INTO event_kinds (seq, kind, at) SELECT seq, kind, at FROM events;\
                 CREATE INDEX IF NOT EXISTS event_kinds_kind ON event_kinds(kind, at);",
            )
        }
        let mut steps = MIGRATIONS.to_vec();
        steps.push(Migration { to: 24, name: "every event's kind, backfilled and indexed", up: event_kinds });
        let mut conn = raw(&path);
        assert_eq!(migrate_to(&mut conn, 24, &steps).unwrap(), 24);
        drop(conn);
        assert_eq!(steps_seen(), vec![Progress::Step { step: 1, total: 1, to: 24 }]);
    }
    assert_eq!(integrity(&path), "ok");
    let after = dump(&path);
    for (table, rows) in &before.old {
        assert_eq!(after.get(table), Some(rows), "table {table}: every row kept verbatim");
    }
    let events = after["events"].len();
    assert!(events > 50, "{events} events");
    assert_eq!(after["event_kinds"].len(), events, "the new table holds every event");

    // A build of schema 23 refuses the schema 24 record and leaves it as it
    // was: not one byte of the file, nor a row.
    let bytes = std::fs::read(&path).unwrap();
    let mut old_reader = raw(&path);
    for err in [migrate_to(&mut old_reader, 23, &MIGRATIONS[..23]).unwrap_err(), migrate_with(&mut old_reader, 23, None, &MIGRATIONS[..23]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { found: 24, supported: 23 }), "{err}");
        assert!(err.to_string().contains("newer pill-hub"), "{err}");
    }
    assert_eq!(user_version(&old_reader).unwrap(), 24);
    drop(old_reader);
    #[cfg(not(feature = "next-schema"))]
    {
        // This build is the schema 23 one: its store refuses it too, to
        // write or to read.
        for opened in [SqliteStore::open(&path).err(), SqliteStore::open_reader(&path).err()] {
            let err = opened.expect("a newer record is refused");
            assert!(matches!(err, StoreError::Migrate(MigrateError::Newer { found: 24, supported: 23 })), "{err:?}");
        }
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
    assert_eq!(dump(&path), after);
    assert_eq!(integrity(&path), "ok");
}

/// A wiki step that fails half way, after it made its tables and changed
/// rows.
fn wiki_then_fails(conn: &Connection) -> rusqlite::Result<()> {
    (MIGRATIONS[1].up)(conn)?;
    conn.execute_batch("UPDATE r_project SET body = json_set(body, '$.name', 'half migrated'); INSERT INTO no_such_table VALUES (1);")
}

/// The Assistant's step made in full, then a long backfill that says it is
/// advancing, then a statement that fails.
fn assistant_then_fails(conn: &Connection) -> rusqlite::Result<()> {
    (MIGRATIONS[2].up)(conn)?;
    conn.execute_batch(
        "CREATE TABLE migration_scratch AS \
           WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000000) \
           SELECT i, hex(randomblob(16)) AS h FROM n; \
         CREATE INDEX migration_scratch_h ON migration_scratch(h); \
         UPDATE r_item SET body = json_set(body, '$.title', 'half migrated'); \
         INSERT INTO no_such_table VALUES (1);",
    )
}

/// A step that fails half way through a migration of a full record rolls
/// back whole: the record stays at the version before the failing step
/// (the steps before it kept), with every row, and passes its integrity
/// check; a long failing step still said it was advancing. Opened again by
/// this build, it is brought up whole.
#[test]
fn a_migration_that_fails_half_way_leaves_the_live_record_whole() {
    let _serial = serial();
    let scratch = Scratch::new("fails");
    let path = scratch.0.join("record.db");
    let (state, before) = fixture(&path, 1, false);

    // The first step fails: still schema 1, every row as it was.
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    let steps = [MIGRATIONS[0], Migration { to: 2, name: "a wiki step that fails half way", up: wiki_then_fails }];
    let err = migrate_to(&mut raw(&path), 2, &steps).unwrap_err();
    assert!(matches!(err, MigrateError::Failed { to: 2, .. }), "{err}");
    assert_eq!(user_version(&raw(&path)).unwrap(), 1);
    assert_eq!(integrity(&path), "ok");
    assert_eq!(dump(&path), before.old, "nothing of the failed step is left");

    // The second of two steps fails: the first is kept (schema 2, its
    // tables empty), nothing of the second, every row as it was.
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    let steps = [MIGRATIONS[0], MIGRATIONS[1], Migration { to: 3, name: "the Assistant's step, failing half way", up: assistant_then_fails }];
    let err = migrate_to(&mut raw(&path), 3, &steps).unwrap_err();
    assert!(matches!(err, MigrateError::Failed { to: 3, .. }), "{err}");
    assert!(err.to_string().contains("rolled back"), "{err}");
    assert_eq!(steps_seen(), vec![Progress::Step { step: 1, total: 2, to: 2 }, Progress::Step { step: 2, total: 2, to: 3 }]);
    assert!(ticks_seen() > 0, "the long step said it was advancing before it failed");
    assert_eq!(user_version(&raw(&path)).unwrap(), 2);
    assert_eq!(integrity(&path), "ok");
    let now = dump(&path);
    for (table, rows) in &before.old {
        assert_eq!(now.get(table), Some(rows), "table {table}: every row kept verbatim");
    }
    let added: Vec<&String> = now.keys().filter(|t| !before.old.contains_key(*t)).collect();
    let wiki = table_names(&frozen(2));
    for table in &added {
        assert!(wiki.contains(*table), "{table} is not the wiki step's");
        if !table.starts_with("wiki_page_fts_") {
            assert!(now[*table].is_empty(), "{table} is empty");
        }
    }
    assert!(!now.contains_key("migration_scratch") && !now.contains_key("assistant_memory"), "nothing of the failed step");

    // Opened by this build: brought up the rest of the way, whole.
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
    upgrade_and_check(&path, &state, &before, 2);
}

// ------------------------------------------------- the hub's five databases

fn keep_session(past: &Past, node: &NodeId, id: &str, changed: i64, words: &str) {
    let entry: PastEntry = serde_json::from_value(json!({ "from": "person", "text": words })).unwrap();
    let row = SessionRow { id: id.into(), version: 1, title: format!("Session {id}"), first: words.into(), changed, ..Default::default() };
    let body = SessionBody { id: id.into(), version: 1, from: 0, entries: vec![entry], done: true, ..Default::default() };
    past.take(node, &SessionsFrame { source: "/sessions".into(), rows: vec![row], bodies: Some(vec![body]) }).unwrap();
}

fn usage_record(n: usize, at: Millis, thread: &ThreadId, project: &ProjectId) -> pill_gateway::hub::RequestRecord {
    pill_gateway::hub::RequestRecord {
        id: format!("req_live_{n}"),
        at,
        thread: Some(thread.clone()),
        role: None,
        project: Some(project.clone()),
        compartment: None,
        account: Some("Example Max".into()),
        model: Some("example-model".into()),
        format: None,
        streamed: true,
        sizes: pill_gateway::hub::Sizes { input: Some(1_000 + n as u64), output: Some(200 + n as u64), ..Default::default() },
        bytes_in: 4_000,
        bytes_out: 900,
        queued_ms: 0,
        waited_ms: 0,
        first_byte_ms: Some(40),
        total_ms: 900,
        attempts: 1,
        status: 200,
        origin: pill_gateway::error::Origin::Provider,
        ended: pill_gateway::hub::Ended::Done,
        moved_from: None,
        harness: Some("claude-code".into()),
        provider: Some("example".into()),
        turn: None,
        provider_msg_id: Some(format!("msg_live_{n}")),
        speed: None,
        router: None,
        geo_us: false,
        reported_usd: None,
    }
}

/// What the other four databases hold, to look for after the hub ran.
struct Folder {
    state: LiveState,
    before: Before,
    secrets: Vec<(String, String, u64)>,
    tokens: Vec<(ThreadId, String)>,
    relay_seed: [u8; 32],
    pieces_each: u64,
    sessions: Vec<String>,
    usage_records: usize,
    keys_before: BTreeMap<String, Vec<String>>,
    pieces_before: Vec<String>,
    /// The key local callers show, as the old release left it.
    local_key: Vec<u8>,
    /// The usage events in `usage.db`, at its step 3.
    usage_events: i64,
    /// The board claims a hub kept in `keys.db`'s `meta`, sealed, and what
    /// they open to.
    board_claims: (Vec<u8>, Vec<u8>),
}

const SECRETS: [(&str, &str); 4] = [
    ("account:Example Max", "sk-test-0000-example-max"),
    ("sandbox:boat.dev", "boat-test-0000-example"),
    ("channel:iMessage", "sendblue-test-0000-example"),
    ("git:dev@example.com", "ghp_test0000example"),
];

/// A hub's folder as a release before this one left it while it ran: the
/// record at schema `at`, sealed secrets, thread tokens and the relay key
/// in `keys.db` under its master key, threads' transcripts, imported past
/// sessions, and usage records, the last of them only in `usage.db-wal`
/// (copied while its writer still had it open, as a hub that was killed
/// leaves it).
fn live_folder(src: &Path, data: &Path, at: u32) -> Folder {
    std::fs::create_dir_all(src).unwrap();
    let (state, before) = fixture(&src.join("record.db"), at, at >= 2);

    let keys = Arc::new(Keys::open(&src.join("keys.db"), &src.join("local.key")).unwrap());
    let mut secrets = Vec::new();
    for (name, value) in SECRETS {
        let version = keys.put_secret(name, value, state.now).unwrap();
        secrets.push((name.to_owned(), value.to_owned(), version));
    }
    // A key rotated: version 2 of it is the one kept.
    let version = keys.put_secret(SECRETS[0].0, "sk-test-0001-example-max", state.now + MINUTE).unwrap();
    secrets[0] = (SECRETS[0].0.to_owned(), "sk-test-0001-example-max".to_owned(), version);
    assert_eq!(version, 2);
    let relay_seed = *keys.relay_identity_seed().unwrap();
    let minted = Tokens::load(keys.clone()).unwrap();
    let tokens: Vec<(ThreadId, String)> = state.threads.iter().map(|t| (t.clone(), minted.for_thread(t, state.now).unwrap())).collect();
    drop((minted, keys));
    // The board claims a hub kept across its restarts (`board_claims`, a
    // versioned envelope sealed under the master key), one still leased.
    let claims = json!({ "version": 1, "claims": [{
        "thread": state.threads[0].to_string(), "seq": 1, "epoch": 2, "token": "claim-test-0000-example",
        "until": state.now + 6 * HOUR, "path": "handoffs",
    }] });
    let plain = serde_json::to_vec(&claims).unwrap();
    let sealed = kek::read_file(&src.join(kek::MASTER_FILE)).unwrap().seal(&plain, seal::BOARD_CLAIMS_AAD).unwrap();
    raw(&src.join("keys.db")).execute("INSERT INTO meta (name, value) VALUES ('board_claims', ?1)", [&sealed]).unwrap();
    let board_claims = (sealed, plain);

    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let pieces_each = 12;
    let written = pill_hub::transcripts::seed(&src.join("transcripts.db"), &node, &state.threads, pieces_each, state.now).unwrap();
    assert_eq!(written, pieces_each * state.threads.len() as u64);
    // Taken back to before `told_seq`, as an older release left it: this
    // build adds it on open, with every end the store shows counted as
    // accounted for.
    raw(&src.join("transcripts.db")).execute_batch("ALTER TABLE thread DROP COLUMN told_seq").unwrap();

    let past = Past::open(&src.join("sessions.db")).unwrap();
    let mut sessions = Vec::new();
    for n in 0..6 {
        let id = format!("lighthouse-{n}");
        keep_session(&past, &node, &id, state.now - (n as i64 + 1) * HOUR, &format!("the lighthouse keeper's log, entry {n}: the lamp was trimmed at dusk"));
        sessions.push(id);
    }
    drop(past);

    let usage = Requests::open(&src.join("usage.db"), Keep::default()).unwrap();
    let days = 5;
    let batch: Vec<_> = (0..40).map(|n| usage_record(n, state.now - (n % days) as i64 * 24 * HOUR - n as i64 * MINUTE, &state.threads[n % state.threads.len()], &state.projects[n % 3])).collect();
    usage.write(&batch, state.now);
    drop(usage);
    // Taken back to step 3, as a hub from before step 4 left it: no key of
    // a counted event kept apart, no cut said, no price rules. Its events
    // are there: step 4 fills `usage_seen` from them when the hub starts.
    let old_usage = raw(&src.join("usage.db"));
    let events: i64 = old_usage.query_row("SELECT COUNT(*) FROM usage_event", [], |row| row.get(0)).unwrap();
    assert!(events >= 40, "{events} usage events");
    old_usage
        .execute_batch(
            "DROP TABLE usage_seen; DELETE FROM usage_meta WHERE key = 'events_cut'; \
             ALTER TABLE usage_price DROP COLUMN context_tiers; ALTER TABLE usage_price DROP COLUMN peak_windows; \
             PRAGMA user_version = 3;",
        )
        .unwrap();
    drop(old_usage);

    // The last records, written by a hub still running: only in the -wal.
    let writer = raw(&src.join("usage.db"));
    writer.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
    for n in 40..43 {
        let record = usage_record(n, state.now, &state.threads[0], &state.projects[0]);
        writer
            .execute(
                "INSERT INTO request (rid, at, thread, account, body) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![record.id, record.at, state.threads[0].to_string(), "Example Max", serde_json::to_string(&record).unwrap()],
            )
            .unwrap();
    }
    std::fs::create_dir_all(data).unwrap();
    for entry in std::fs::read_dir(src).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), data.join(entry.file_name())).unwrap();
        }
    }
    drop(writer);
    assert!(std::fs::metadata(data.join("usage.db-wal")).map(|m| m.len() > 0).unwrap_or(false), "the last usage records are only in the -wal");
    for name in ["record.db", "keys.db", "transcripts.db", "sessions.db", "local.key", "master.key"] {
        assert!(data.join(name).exists(), "{name} is in the folder");
    }

    let local_key = std::fs::read(data.join("local.key")).unwrap();
    assert!(!local_key.is_empty());
    let keys_before = dump(&data.join("keys.db"));
    let pieces_before = dump(&data.join("transcripts.db")).remove("piece").unwrap_or_default();
    Folder { state, before, secrets, tokens, relay_seed, pieces_each, sessions, usage_records: 43, keys_before, pieces_before, local_key, usage_events: events, board_claims }
}

fn config(data: &Path) -> Config {
    let mut config = Config::at(data);
    config.tick_ms = 200;
    config
}

/// What a hub that came up on the folder finds in it.
async fn assert_hub_holds(hub: &Hub, folder: &Folder) {
    let version = hub.record.read(|store| store.schema_version()).await.unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
    // Every row the record had is still there, by kind and key.
    let rows = hub.record.read(|store| RowKind::ALL.iter().map(|kind| store.rows(*kind)).collect::<Result<Vec<_>, _>>()).await.unwrap();
    for (n, kind) in RowKind::ALL.iter().enumerate() {
        let now: BTreeSet<String> = rows[n].iter().map(AnyRow::key).collect();
        for row in &folder.before.typed.rows[n] {
            assert!(now.contains(&row.key()), "{kind:?} {} is still there", row.key());
        }
    }
    let projects = hub.record.read(|store| store.all::<Project>()).await.unwrap();
    for project in &folder.state.projects {
        assert!(projects.iter().any(|p| &p.id == project), "{project}");
    }
    // Every secret opens, at its version; the relay key and every token
    // are the ones kept.
    let names = hub.keys.secret_names();
    for (name, _, version) in &folder.secrets {
        assert!(names.contains(&(name.clone(), *version)), "{name} v{version} in {names:?}");
    }
    assert_eq!(*hub.keys.relay_identity_seed().unwrap(), folder.relay_seed, "the relay key is the one kept");
    for (thread, token) in &folder.tokens {
        assert_eq!(hub.tokens.thread_of(token).as_ref(), Some(thread), "the token of {thread}");
    }
    assert!(hub.keys.board_claims_kept(), "the board's kept claims");
    // Every thread's transcript, whole, and found by what it said.
    for thread in &folder.state.threads {
        let pieces = hub.transcripts.read(thread, 0, 1_000, false).unwrap();
        assert_eq!(pieces.len() as u64, folder.pieces_each, "the transcript of {thread}");
        // Its last end, from before `told_seq`, is accounted for: no
        // reconcile tells it again.
        let view = hub.transcripts.view(thread).expect("its row in the transcripts");
        assert_eq!((view.ended_seq, view.told_seq), (folder.pieces_each, folder.pieces_each), "the last end of {thread}, accounted for");
    }
    let hits = hub.transcripts.search("answer", 20, 20).unwrap();
    assert!(!hits.is_empty(), "Memory finds what the threads said");
    // Every usage record, those only in the -wal included.
    assert_eq!(hub.usage.read(None, 1_000).unwrap().len(), folder.usage_records);
    // Every past session, found by its words.
    let past = Past::open(&hub.config.data.join("sessions.db")).unwrap();
    let found: BTreeSet<String> = past.find("lighthouse keeper", None, None, 50).unwrap().into_iter().map(|held| held.row.id).collect();
    for id in &folder.sessions {
        assert!(found.contains(id), "{id} in {found:?}");
    }
    assert_eq!(past.count().0, folder.sessions.len() as u64);
}

/// A hub's folder with all five databases populated, its record two
/// schema versions behind, its `usage.db` two steps behind (step 3, with
/// its events) and its last usage records only in a `-wal`, is booted by
/// this build: the record and `usage.db` are upgraded on the way, every row,
/// secret, token, relay key, transcript, past session and usage record is
/// found, and the hub takes new commands on old rows. Stopped and started
/// again, it finds all of it again, what it was told after the upgrade
/// included. Each database passes its integrity check; `local.key` is the
/// same bytes; the secrets open under the folder's master key and under no
/// other.
#[test]
fn a_hub_with_five_live_databases_upgrades_restarts_and_keeps_them_all() {
    let _serial = serial();
    let scratch = Scratch::new("hub");
    let data = scratch.0.join("hub");
    let folder = live_folder(&scratch.0.join("left-by-the-old-release"), &data, 1);
    progress().lock().unwrap_or_else(PoisonError::into_inner).clear();

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    runtime.block_on(async {
        let clock = Arc::new(ManualClock::at(folder.state.now + HOUR));
        let hub = Hub::start(config(&data), clock.clone()).await.unwrap_or_else(|why| panic!("the hub did not start on the live folder: {why}"));
        let total = CURRENT_SCHEMA_VERSION - 1;
        let expected: Vec<Progress> = (1..=total).map(|step| Progress::Step { step, total, to: 1 + step }).collect();
        assert_eq!(steps_seen(), expected, "the hub's start said each step");
        assert_hub_holds(&hub, &folder).await;
        // The record came from before the wiki: the hub gives each project
        // the rules page it is now made with, as it starts.
        let pages = hub.record.read(|store| store.all::<WikiPage>()).await.unwrap();
        for project in &folder.state.projects {
            assert!(pages.iter().any(|p| p.project.as_ref() == Some(project) && p.slug == WIKI_RULES_SLUG), "{project} has its rules page");
        }

        let studio = hub.record.read(|store| Ok(studio_of(store))).await.unwrap();
        for (n, (actor, command)) in after_upgrade(&folder.state, &studio).into_iter().enumerate() {
            let name = command.name();
            if let Err(why) = hub.record.apply(Envelope::new(format!("hub-after-upgrade-{n}"), actor, command)).await {
                panic!("`{name}` was refused by the upgraded hub: {why}");
            }
        }
        hub.stop().await;

        // Started again: nothing to migrate, and all of it there.
        progress().lock().unwrap_or_else(PoisonError::into_inner).clear();
        let hub = Hub::start(config(&data), clock.clone()).await.unwrap_or_else(|why| panic!("the hub did not start again: {why}"));
        assert!(steps_seen().is_empty(), "nothing left to migrate");
        assert_hub_holds(&hub, &folder).await;
        let state = &folder.state;
        let (outcomes, items, pages) = hub
            .record
            .read(|store| Ok::<_, StoreError>((store.all::<Outcome>()?, store.all::<Item>()?, store.all::<WikiPage>()?)))
            .await
            .unwrap();
        assert!(outcomes.iter().any(|o| o.title == "Written after the upgrade" && o.project == state.projects[0]));
        assert!(items.iter().any(|i| i.title == "Filed after the upgrade"));
        assert!(pages.iter().any(|p| p.slug == "after-upgrade"));
        hub.stop().await;
    });
    drop(runtime);

    for name in ["record.db", "keys.db", "transcripts.db", "sessions.db", "usage.db"] {
        assert_eq!(integrity(&data.join(name)), "ok", "{name}");
    }
    // The key every local caller shows is the one the old release made:
    // a new one would shut every client out.
    assert_eq!(std::fs::read(data.join("local.key")).unwrap(), folder.local_key, "local.key is unchanged");
    // usage.db was brought from step 3 to the newest on the hub's start:
    // the key of every event it held kept apart, the cut before the oldest
    // of them said, the price rules' columns added.
    let usage = raw(&data.join("usage.db"));
    assert_eq!(user_version(&usage).unwrap(), pill_hub::usage::schema::VERSION as u32);
    assert_eq!(count(&usage, "usage_event"), folder.usage_events, "every event kept");
    let keys: Vec<String> = usage.prepare("SELECT dedupe_key FROM usage_event").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    for key in &keys {
        let seen: i64 = usage.query_row("SELECT COUNT(*) FROM usage_seen WHERE h = ?1", [&pill_hub::usage::ingest::seen_hash(key)[..]], |row| row.get(0)).unwrap();
        assert_eq!(seen, 1, "the key of event {key} is kept apart");
    }
    let (cut, oldest): (String, i64) = usage
        .query_row("SELECT (SELECT value FROM usage_meta WHERE key = 'events_cut'), (SELECT MIN(at_ms) FROM usage_event)", [], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    assert_eq!(cut, oldest.to_string(), "the cut is before the oldest event kept");
    let price_columns: Vec<String> = usage.prepare("SELECT name FROM pragma_table_info('usage_price')").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    assert!(price_columns.iter().any(|c| c == "context_tiers") && price_columns.iter().any(|c| c == "peak_windows"), "{price_columns:?}");
    drop(usage);
    // The history the old release wrote is all there, verbatim; the hub
    // only added to it.
    let record = dump(&data.join("record.db"));
    let events: BTreeSet<&String> = record["events"].iter().collect();
    for row in &folder.before.old["events"] {
        assert!(events.contains(row), "event {row}");
    }
    assert!(record["events"].len() > folder.before.old["events"].len(), "and wrote after the upgrade");
    // The sealed rows are the ones the old release wrote.
    let keys = dump(&data.join("keys.db"));
    for table in ["secret", "secret_version", "token"] {
        assert_eq!(keys.get(table), folder.keys_before.get(table), "keys.db {table}");
    }
    // The board's kept claims are the bytes the old release sealed: no
    // board command came, so nothing read them back or let them go.
    let kept: Vec<u8> = raw(&data.join("keys.db")).query_row("SELECT value FROM meta WHERE name = 'board_claims'", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, folder.board_claims.0, "keys.db meta board_claims");
    assert_eq!(dump(&data.join("transcripts.db")).remove("piece").unwrap_or_default(), folder.pieces_before, "every piece");

    // Each secret opens under the folder's master key, with its name and
    // version bound in; under any other key, nothing opens.
    let master = kek::read_file(&data.join(kek::MASTER_FILE)).unwrap();
    let other = Kek::random().unwrap();
    let conn = raw(&data.join("keys.db"));
    for (name, value, version) in &folder.secrets {
        let (sealed, kept): (Vec<u8>, i64) = conn.query_row("SELECT value, version FROM secret WHERE name = ?1", [name], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!(kept as u64, *version);
        assert_eq!(master.open(&sealed, &seal::secret_aad(name, *version)).unwrap(), value.as_bytes(), "{name}");
        assert!(master.open(&sealed, &seal::secret_aad(name, *version + 1)).is_err(), "{name} is bound to its version");
        assert!(other.open(&sealed, &seal::secret_aad(name, *version)).is_err(), "{name} opens under no other key");
    }
    let (sealed, plain) = &folder.board_claims;
    assert_eq!(&master.open(sealed, seal::BOARD_CLAIMS_AAD).unwrap(), plain, "the board's claims open as kept");
    assert!(master.open(sealed, &seal::secret_aad("board_claims", 1)).is_err(), "bound to their own row");
    assert!(other.open(sealed, seal::BOARD_CLAIMS_AAD).is_err(), "the board's claims open under no other key");
    drop(conn);
    match Keys::open_with_key(&data.join("keys.db"), &data.join("local.key"), Kek::random().unwrap()) {
        Ok(_) => panic!("keys.db opened under another master key"),
        Err(why) => assert!(why.contains("another master key"), "{why}"),
    }
}
