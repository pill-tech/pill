//! Stories about the record's schema version, the steps that bring an older
//! record up to date, and what the record lets go of as it ages.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{
    migrate_to, migrate_with, user_version, verify_schema, MigrateError, Migration, RecordStore,
    Retention, SqliteStore, StoreError, CURRENT_SCHEMA_VERSION, MIGRATIONS,
};
use rusqlite::Connection;

/// A folder of its own for one test, emptied first.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-schema-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}

/// Every table in the file with how many rows it holds.
fn counts(conn: &Connection) -> Vec<(String, i64)> {
    let names: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    names
        .into_iter()
        .map(|name| {
            let n: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM \"{name}\""), [], |row| {
                    row.get(0)
                })
                .unwrap();
            (name, n)
        })
        .collect()
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .unwrap()
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .any(|name| name.unwrap() == column)
}

/// A record made on an empty file carries the version of the tables this
/// build writes, and opening it again leaves it there.
#[test]
fn a_new_record_is_at_the_current_schema_version() {
    let dir = folder("fresh");
    let path = dir.join("record.db");
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    drop(store);
    assert_eq!(user_version(&raw(&path)).unwrap(), CURRENT_SCHEMA_VERSION);
    let again = SqliteStore::open(&path).unwrap();
    assert_eq!(again.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    drop(again);
    let reader = SqliteStore::open_reader(&path).unwrap();
    assert_eq!(reader.revision(), Revision::ZERO);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record a newer pill-hub wrote is not opened, for writing or reading,
/// and is left exactly as it was: this build never writes over a shape it
/// does not know.
#[test]
fn a_record_from_a_newer_hub_is_refused() {
    let dir = folder("newer");
    let path = dir.join("record.db");
    let w = World::with(SqliteStore::open(&path).unwrap());
    let rev = w.store.revision();
    drop(w);
    raw(&path)
        .pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION + 1)
        .unwrap();
    let before = counts(&raw(&path));

    let err = SqliteStore::open(&path)
        .err()
        .expect("a newer record is refused");
    assert!(
        matches!(&err, StoreError::Migrate(MigrateError::Newer { found, supported })
            if *found == CURRENT_SCHEMA_VERSION + 1 && *supported == CURRENT_SCHEMA_VERSION),
        "{err:?}"
    );
    assert!(err.to_string().contains("newer pill-hub"), "{err}");
    let err = SqliteStore::open_reader(&path)
        .err()
        .expect("a reader refuses it too");
    assert!(
        matches!(err, StoreError::Migrate(MigrateError::Newer { .. })),
        "{err:?}"
    );

    let conn = raw(&path);
    assert_eq!(user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION + 1);
    assert_eq!(counts(&conn), before);
    assert!(rev > Revision::ZERO);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a later release's first step will look like: a project gains a
/// column of its own, filled from its JSON, with an index on it.
fn project_names(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "ALTER TABLE r_project ADD COLUMN name TEXT;\
         UPDATE r_project SET name = json_extract(body, '$.name');\
         CREATE INDEX r_project_name ON r_project(name);",
    )
}

/// A step that fails halfway: its column is added, then a statement fails.
fn half_done(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "ALTER TABLE r_project ADD COLUMN later TEXT;\
         UPDATE r_project SET later = 'x';\
         INSERT INTO no_such_table VALUES (1);",
    )
}

/// A record written at the current version is brought up to a (test-only)
/// next version in place: every row is still there, the new column is
/// filled from each row's JSON and the new index is used. A step that then
/// fails is rolled back whole, and the record stays at the version before.
#[test]
fn an_older_record_is_brought_up_in_place_and_a_failed_step_rolls_back() {
    let dir = folder("migrate");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let spring = w.project("Spring launch");
    let autumn = w.project("Autumn launch");
    let outcome = w.outcome(&spring, "Figures collected");
    let rev = w.store.revision();
    drop(w);

    // At this build's version (one step ahead under `next-schema`), each
    // test step one past it.
    let now = CURRENT_SCHEMA_VERSION;
    let mut conn = raw(&path);
    assert_eq!(user_version(&conn).unwrap(), now);
    let before = counts(&conn);

    let mut steps: Vec<Migration> = MIGRATIONS.to_vec();
    steps.push(Migration {
        to: now + 1,
        name: "projects keep their name beside their JSON",
        up: project_names,
    });
    assert_eq!(migrate_to(&mut conn, now + 1, &steps).unwrap(), now + 1);
    assert_eq!(user_version(&conn).unwrap(), now + 1);

    // Every row of every table is still there.
    assert_eq!(counts(&conn), before);
    let named: Vec<(String, String)> = conn
        .prepare("SELECT id, name FROM r_project WHERE gone = 0 ORDER BY name")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        named,
        vec![
            (autumn.to_string(), "Autumn launch".to_owned()),
            (spring.to_string(), "Spring launch".to_owned()),
        ]
    );
    let plan: String = conn
        .query_row(
            "EXPLAIN QUERY PLAN SELECT id FROM r_project WHERE name = 'Spring launch'",
            [],
            |row| row.get(3),
        )
        .unwrap();
    assert!(plan.contains("r_project_name"), "{plan}");

    // A step that fails leaves nothing of itself.
    steps.push(Migration {
        to: now + 2,
        name: "a step that fails halfway",
        up: half_done,
    });
    let err = migrate_to(&mut conn, now + 2, &steps).unwrap_err();
    assert!(matches!(err, MigrateError::Failed { to, .. } if to == now + 2), "{err}");
    assert_eq!(user_version(&conn).unwrap(), now + 1);
    assert!(!has_column(&conn, "r_project", "later"));
    assert!(has_column(&conn, "r_project", "name"));
    assert_eq!(counts(&conn), before);
    drop(conn);

    // This build stops at its own version, so it refuses the record it
    // cannot write without losing the new column.
    assert!(matches!(
        SqliteStore::open(&path).err(),
        Some(StoreError::Migrate(MigrateError::Newer { found, .. })) if found == now + 1
    ));

    // Put back at this build's version, it reads the record as it was.
    let conn = raw(&path);
    conn.pragma_update(None, "user_version", now).unwrap();
    conn.execute_batch("DROP INDEX r_project_name; ALTER TABLE r_project DROP COLUMN name;")
        .unwrap();
    drop(conn);
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.revision(), rev);
    assert!(store
        .row(&RowRef::new(RowKind::Outcome, outcome.as_str()))
        .unwrap()
        .is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every table's columns (name, type, not null, default, key) and every
/// index's table and columns: the shape of a file, without its rows.
fn shape(conn: &Connection) -> Vec<String> {
    let mut out = Vec::new();
    let objects: Vec<(String, String, String)> = conn
        .prepare(
            "SELECT type, name, tbl_name FROM sqlite_master \
             WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
        )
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
                Ok((0..6)
                    .map(|n| match row.get_ref(n) {
                        Ok(value) => format!("{value:?}"),
                        Err(_) => String::new(),
                    })
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        out.push(format!("{kind} {name} on {table}: {}", cols.join("; ")));
    }
    out
}

/// Whether the file has any table or index whose name holds `like`.
fn has_any(conn: &Connection, like: &str) -> bool {
    conn.prepare("SELECT name FROM sqlite_master WHERE name LIKE ?1")
        .unwrap()
        .exists([format!("%{like}%")])
        .unwrap()
}

/// A record made new at version 23, one written at version 1 (before the
/// wiki), one at version 2 (before the Assistant), one at version 3
/// (before the wiki's pictures), one at version 4 (before Memory's curated
/// tier), one at version 5 (before outward actions), one at version 6
/// (before the hub's skills and MCP servers), one at version 7 (before
/// sidebar pages), one at version 8 (before integrations' profiles),
/// one at version 9 (before deliverables), one at version 10 (before a
/// row may name a view), one at version 11 (before contact wikis), one at
/// version 12 (before the decision ledger), one at version 13 (before
/// retention provenance), one at version 15 (before shared assistant
/// notes), one at version 18 (before the composer's snippets and drafts),
/// one at version 19 (before a job's thread and state stood beside its
/// body), one at version 20 (before a View's approvals said what they
/// were given for), one at version 21 (before a sandbox's RAM could be a
/// fraction of a GiB) and one at version 22 (before read aloud's row), each
/// brought up, end in one shape. The new one is made whole by `schema::create` and runs
/// no step; each old one runs the steps it lacks. Each keeps every row it
/// had and takes new rows after, and the curated tier is filled from the
/// rows it had.
#[test]
fn a_record_made_new_and_one_brought_up_have_one_shape() {
    let dir = folder("parity");

    // New at this build's version (23; 24 under `next-schema`).
    let fresh_path = dir.join("fresh.db");
    drop(SqliteStore::open(&fresh_path).unwrap());
    let fresh = raw(&fresh_path);
    assert_eq!(user_version(&fresh).unwrap(), CURRENT_SCHEMA_VERSION);

    // Written at version 1, as a build before the wiki wrote it, at
    // version 2, as a build before the Assistant wrote it, at version 3,
    // before the wiki kept pictures, at version 4, before the curated
    // tier, at version 5, before outward actions, at version 6, before
    // the hub's skills and MCP servers, at version 7, before sidebar
    // pages, at version 8, before integrations' profiles, at version 9,
    // before deliverables, at version 10, before a row may name a view,
    // at version 11, before contact wikis, at version 12, before the
    // decision ledger, at version 13, before retention provenance, at
    // version 15, before shared assistant notes, at version 18, before the
    // composer's snippets and drafts, at version 19, before a job's thread
    // and state stood beside its body, at version 20, before a View's
    // approvals said what they were given for, at version 21, before a
    // sandbox's RAM could be a fraction of a GiB, and at version 22, before
    // read aloud's row: each with a row.
    let mut olds = Vec::new();
    for at in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 18, 19, 20, 21, 22] {
        let path = dir.join(format!("v{at}.db"));
        let mut old = raw(&path);
        assert_eq!(migrate_to(&mut old, at, MIGRATIONS).unwrap(), at);
        assert_eq!(has_any(&old, "wiki"), at >= 2, "v{at}");
        assert_eq!(has_any(&old, "assistant"), at >= 3, "v{at}");
        for table in ["r_assistant_request", "r_preapproval", "r_audit_entry", "r_a2a_message", "r_subscription"] {
            assert_eq!(has_any(&old, table), at >= 3, "v{at} {table}");
        }
        assert_eq!(has_any(&old, "r_wiki_asset"), at >= 4, "v{at}");
        assert_eq!(has_any(&old, "curated"), at >= 5, "v{at}");
        assert_eq!(has_any(&old, "r_outward_action"), at >= 6, "v{at}");
        assert_eq!(has_any(&old, "r_skill") || has_any(&old, "r_mcp_server"), at >= 7, "v{at}");
        assert_eq!(has_any(&old, "sidebar_page"), at >= 8, "v{at}");
        assert_eq!(has_any(&old, "r_integration_"), at >= 9, "v{at}");
        assert_eq!(has_any(&old, "r_deliverable"), at >= 10, "v{at}");
        // Contact wikis are schema 12's: no `contact` column before it.
        if at >= 2 {
            assert_eq!(has_column(&old, "r_wiki_page", "contact"), at >= 12, "v{at}");
            assert_eq!(has_column(&old, "wiki_fts", "contact"), at >= 12, "v{at}");
        }
        if at >= 4 {
            assert_eq!(has_column(&old, "r_wiki_asset", "contact"), at >= 12, "v{at}");
        }
        assert_eq!(has_any(&old, "r_decision"), at >= 13, "v{at}");
        assert_eq!(has_any(&old, "retention_prov"), at >= 14, "v{at}");
        assert_eq!(has_any(&old, "r_integration_session"), at >= 15, "v{at}");
        assert_eq!(has_any(&old, "r_assistant_note"), at >= 16, "v{at}: shared assistant notes are schema 16's");
        assert_eq!(has_any(&old, "snippet") && has_any(&old, "composer_draft"), at >= 19, "v{at}: the composer's snippets and drafts are schema 19's");
        assert_eq!([has_column(&old, "r_job", "thread"), has_column(&old, "r_job", "state"), has_any(&old, "r_job_keys")], [at >= 20; 3], "v{at}: a job's own columns are schema 20's");
        assert_eq!(has_any(&old, "r_tts"), at >= 23, "v{at}: read aloud's row is schema 23's");
        old.execute(
            "INSERT INTO r_thing (id, rev, created_rev, gone, body, key) VALUES ('kept', 1, 1, 0, '{}', 'kept')",
            [],
        )
        .unwrap();
        let before = counts(&old);
        drop(old);

        // Opened by this build: brought up by the steps it lacks.
        let mut w = World::with(SqliteStore::open(&path).unwrap());
        let project = w.project("Spring launch");
        let member = w.member();
        w.ok(member, Command::WikiWrite(WikiWrite {
            project: Some(project.clone()),
            slug: "architecture".into(),
            title: Some("Architecture".into()),
            summary: Some("How the parts fit".into()),
            body: "# Parts".into(),
            ..Default::default()
        }));
        drop(w);
        let old = raw(&path);
        assert_eq!(user_version(&old).unwrap(), CURRENT_SCHEMA_VERSION);
        assert!(has_column(&old, "r_wiki_page", "contact") && has_column(&old, "r_wiki_asset", "contact") && has_column(&old, "wiki_fts", "contact"), "v{at}");
        assert!(has_column(&old, "r_job", "thread") && has_column(&old, "r_job", "state"), "v{at}");
        // The page written once brought up is in the curated tier.
        let pages: i64 = old
            .query_row("SELECT COUNT(*) FROM curated_doc WHERE kind = 'wiki' AND path = 'architecture'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pages, 1, "v{at}");
        let kept: i64 = old
            .query_row("SELECT COUNT(*) FROM r_thing WHERE id = 'kept'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 1, "v{at} {before:?}");
        // The Assistant's Memory takes rows once brought up.
        old.execute(
            "INSERT INTO assistant_memory (thread_id, contact_id, contact_name, contact_tier, line, at, speaker, text) \
             VALUES ('th_1', 'ct_1', 'Maya', 'trusted', 'imessage', 1, 'contact', 'see you at 9')",
            [],
        )
        .unwrap();
        olds.push(old);
    }

    verify_schema(&fresh).unwrap();
    let fresh_shape = shape(&fresh);
    for line in [
        "table r_wiki_page on r_wiki_page",
        "index r_wiki_page_slug on r_wiki_page",
        "table r_assistant_request on r_assistant_request",
        "table r_subscription on r_subscription",
        "table assistant_memory on assistant_memory",
        "index idx_amem_contact_at on assistant_memory",
        "table r_wiki_asset on r_wiki_asset",
        "index r_wiki_asset_i0 on r_wiki_asset",
        "table curated_doc on curated_doc",
        "index curated_doc_scope on curated_doc",
        "table curated_fts on curated_fts",
        "table curated_state on curated_state",
        "table r_outward_action on r_outward_action",
        "index r_outward_action_i0 on r_outward_action",
        "index r_outward_action_i1 on r_outward_action",
        "index r_outward_action_rev on r_outward_action",
        "table r_skill on r_skill",
        "index r_skill_slug on r_skill",
        "table r_mcp_server on r_mcp_server",
        "index r_mcp_server_name on r_mcp_server",
        "index r_mcp_server_i0 on r_mcp_server",
        "table r_sidebar_page on r_sidebar_page",
        "index r_sidebar_page_i0 on r_sidebar_page",
        "index r_sidebar_page_i1 on r_sidebar_page",
        "index r_sidebar_page_rev on r_sidebar_page",
        "index r_sidebar_page_slug on r_sidebar_page",
        "table r_sidebar_page_entry on r_sidebar_page_entry",
        "index r_sidebar_page_entry_i0 on r_sidebar_page_entry",
        "index r_sidebar_page_entry_key on r_sidebar_page_entry",
        "table r_integration_connection on r_integration_connection",
        "index r_integration_connection_one on r_integration_connection",
        "table r_integration_profile on r_integration_profile",
        "index r_integration_profile_slug on r_integration_profile",
        "table r_integration_access on r_integration_access",
        "table r_integration_thread_grant on r_integration_thread_grant",
        "index r_integration_thread_grant_i1 on r_integration_thread_grant",
        "table r_integration_access_request on r_integration_access_request",
        "table r_deliverable on r_deliverable",
        "index r_deliverable_i0 on r_deliverable",
        "index r_deliverable_i1 on r_deliverable",
        "table r_deliverable_revision on r_deliverable_revision",
        "index r_deliverable_revision_seq on r_deliverable_revision",
        "index idx_deliverable_source_key on r_deliverable",
        "table r_deliverable_note on r_deliverable_note",
        "index r_deliverable_note_i2 on r_deliverable_note",
        "table r_deliverable_pin on r_deliverable_pin",
        "index r_wiki_page_contact on r_wiki_page",
        "index r_wiki_page_contact_slug on r_wiki_page",
        "index r_wiki_asset_contact on r_wiki_asset",
        "index r_wiki_asset_project_live on r_wiki_asset",
        "index r_wiki_asset_contact_live on r_wiki_asset",
        "index wiki_fts_contact on wiki_fts",
        "table r_decision on r_decision",
        "index r_decision_i0 on r_decision",
        "index r_decision_i1 on r_decision",
        "index r_decision_rev on r_decision",
        "table retention_provenance on retention_provenance",
        "index retention_prov_lookup on retention_provenance",
        "index retention_prov_at on retention_provenance",
        "table r_integration_session on r_integration_session",
        "table r_assistant_note on r_assistant_note",
        "index r_assistant_note_i0 on r_assistant_note",
        "index r_assistant_note_i1 on r_assistant_note",
        "index r_assistant_note_i2 on r_assistant_note",
        "index r_assistant_note_rev on r_assistant_note",
        "table r_snippet on r_snippet",
        "index r_snippet_i0 on r_snippet",
        "index r_snippet_rev on r_snippet",
        "index idx_snippet_scope_slug on r_snippet",
        "table r_composer_draft on r_composer_draft",
        "index r_composer_draft_i0 on r_composer_draft",
        "index r_composer_draft_rev on r_composer_draft",
        "index idx_composer_draft_thread on r_composer_draft",
        "index r_job_keys on r_job",
        "table r_tts on r_tts",
        "index r_tts_rev on r_tts",
    ] {
        assert!(fresh_shape.iter().any(|have| have.starts_with(line)), "{line}");
    }
    for old in &olds {
        verify_schema(old).unwrap();
        assert_eq!(fresh_shape, shape(old));
    }
    drop((fresh, olds));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record whose tables differ from what this build declares is refused
/// when it is opened, not when a query fails later.
#[test]
fn a_record_whose_tables_drifted_is_refused_on_open() {
    let dir = folder("drift");
    let path = dir.join("record.db");
    drop(SqliteStore::open(&path).unwrap());
    // An index this build declares, on other columns.
    raw(&path)
        .execute_batch("DROP INDEX r_item_i0; CREATE INDEX r_item_i0 ON r_item(state);")
        .unwrap();
    let err = SqliteStore::open(&path).err().expect("drift is refused");
    assert!(matches!(err, StoreError::Schema(_)), "{err:?}");
    assert!(err.to_string().contains("r_item_i0"), "{err}");

    // A column this build declares, gone.
    let dir = folder("drift-col");
    let path = dir.join("record.db");
    drop(SqliteStore::open(&path).unwrap());
    raw(&path)
        .execute_batch("DROP INDEX r_hold_i1; ALTER TABLE r_hold DROP COLUMN release_at;")
        .unwrap();
    let err = SqliteStore::open(&path).err().expect("drift is refused");
    assert!(err.to_string().contains("release_at"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An index this build added without a schema step (a thread's jobs by
/// thread and time, `r_job_j0`; the recalls by whether gone and time,
/// `r_recall_i1`) is made on a record that lacks it when the record opens,
/// and the record stays at its version: a live record from before them is
/// brought up in place, with no migration.
#[test]
fn an_index_a_record_lacks_is_made_when_it_opens() {
    let dir = folder("index-backfill");
    let path = dir.join("record.db");
    drop(SqliteStore::open(&path).unwrap());
    let index = |conn: &Connection, name: &str| -> Option<String> {
        conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?",
            [name],
            |row| row.get(0),
        )
        .ok()
    };
    {
        // A record as a hub from before these indexes left it.
        let conn = raw(&path);
        conn.execute_batch("DROP INDEX r_job_j0; DROP INDEX r_recall_i1;").unwrap();
        assert_eq!(index(&conn, "r_job_j0"), None);
        assert!(verify_schema(&conn).is_err(), "a record without r_job_j0 is short of this build");
        assert_eq!(user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
    }
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    drop(store);
    let conn = raw(&path);
    let job = index(&conn, "r_job_j0").expect("r_job_j0 is made on open");
    assert!(
        job.contains("json_extract(body, '$.thread'), json_extract(body, '$.at')"),
        "{job}"
    );
    let recall = index(&conn, "r_recall_i1").expect("r_recall_i1 is made on open");
    assert!(recall.contains("(\"gone\", \"at\")"), "{recall}");
    verify_schema(&conn).unwrap();
    assert_eq!(user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
    drop(conn);
    // Opened again, nothing more is made and nothing moves.
    let again = SqliteStore::open(&path).unwrap();
    assert_eq!(again.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    drop(again);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An index a later build made on the record is none of this one's: the
/// record opens with it left there, and SQLite keeps it in step with what
/// this build writes. So a build may add one with no new version, and what
/// it finds through it holds whatever an older one wrote since.
#[test]
fn an_index_a_later_build_made_is_left_and_kept_in_step() {
    let dir = folder("later-index");
    let path = dir.join("record.db");
    drop(SqliteStore::open(&path).unwrap());
    let conn = raw(&path);
    conn.execute_batch(
        "CREATE INDEX r_place_j99 ON r_place(json_extract(body, '$.name')); \
         CREATE INDEX idx_treg_hist_later ON thread_registry_history(thread_id) WHERE instr(title, 'Later') = 1;",
    )
    .unwrap();
    verify_schema(&conn).unwrap();
    drop(conn);
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    w.ok(w.member(), place_add("The office machine"));
    drop(w);
    let conn = raw(&path);
    assert!(has_any(&conn, "idx_treg_hist_later"));
    let sql = "SELECT COUNT(*) FROM r_place INDEXED BY r_place_j99 WHERE json_extract(body, '$.name') = 'The office machine'";
    assert_eq!(conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

fn place_add(name: &str) -> Command {
    Command::PlaceAdd(PlaceAdd { region: None, reach: None, 
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: name.into(),
        location: Where::Here,
        at_once: 1,
        when_full: WhenFull::Queue,
    })
}

/// Command results older than the cutoff are let go of, oldest first and
/// no more than asked, while recent ones still answer a retry and the
/// rows, the revision and the history are untouched. Then the history of
/// a row removed long ago goes, and the history of rows still there stays.
#[test]
fn old_command_results_and_the_history_of_removed_rows_are_let_go_of() {
    let mut w = World::new();
    let member = w.member();

    // Day 0: a place is added and removed again; another is added and
    // stays.
    let first = w.envelope(member.clone(), place_add("Old box"));
    let applied = w.store.apply(&first, w.now).unwrap();
    let old: PlaceId = made(&applied);
    w.pass(MINUTE);
    let second = w.envelope(
        member.clone(),
        Command::PlaceRemove(OnPlace { place: old.clone() }),
    );
    w.store.apply(&second, w.now).unwrap();
    w.pass(MINUTE);
    let third = w.envelope(member.clone(), place_add("Kept box"));
    let applied = w.store.apply(&third, w.now).unwrap();
    let kept: PlaceId = made(&applied);

    // Forty days later, a project.
    w.pass(40 * DAY);
    let fourth = w.envelope(member.clone(), place_add("New box"));
    w.store.apply(&fourth, w.now).unwrap();

    let rev = w.store.revision();
    let history = w.store.events_since(Revision::ZERO).unwrap();
    let places = w.store.rows(RowKind::Place).unwrap();

    // At most one per call: the oldest goes first.
    let cutoff = w.now - 30 * DAY;
    assert_eq!(w.store.prune_commands_before(cutoff, 1).unwrap(), 1);
    assert_eq!(w.store.prune_commands_before(cutoff, 100).unwrap(), 1);
    // Nothing older is left. The newest command before the cutoff is kept:
    // its revision is the floor every later command is at or above.
    assert_eq!(w.store.prune_commands_before(cutoff, 100).unwrap(), 0);

    // The rows, the revision and the history are as they were.
    assert_eq!(w.store.revision(), rev);
    assert_eq!(w.store.rows(RowKind::Place).unwrap(), places);
    assert_eq!(w.store.events_since(Revision::ZERO).unwrap(), history);

    // A recent command sent again is still answered from its first time.
    let again = w.store.apply(&fourth, w.now).unwrap();
    assert!(again.replayed);
    let again = w.store.apply(&third, w.now).unwrap();
    assert!(again.replayed);
    assert_eq!(w.store.revision(), rev);

    // The history of the removed place goes; the kept place's, the
    // workspace's and the latest revision's stay.
    let removed = w
        .store
        .prune(
            &Retention {
                commands_for: Some(30 * DAY),
                events_for: Some(30 * DAY),
                history_for: None,
                ..Retention::default()
            },
            w.now,
        )
        .unwrap();
    assert_eq!(removed.commands, 0);
    assert!(removed.events >= 2, "{removed:?}");
    let old_ref = RowRef::new(RowKind::Place, old.as_str());
    let kept_ref = RowRef::new(RowKind::Place, kept.as_str());
    assert!(w
        .store
        .events_of(&old_ref, EventKind::PlaceAdded)
        .unwrap()
        .is_empty());
    assert!(w
        .store
        .events_of(&old_ref, EventKind::PlaceRemoved)
        .unwrap()
        .is_empty());
    assert_eq!(
        w.store
            .events_of(&kept_ref, EventKind::PlaceAdded)
            .unwrap()
            .len(),
        1
    );
    let left = w.store.events_since(Revision::ZERO).unwrap();
    assert_eq!(left.len() as u64, history.len() as u64 - removed.events);
    assert!(left.iter().all(|event| event.row != old_ref));
    assert_eq!(left.last(), history.last());
    assert_eq!(w.store.revision(), rev);
    assert_eq!(w.store.rows(RowKind::Place).unwrap(), places);

    // The record carries on from where it was.
    let next = w.ok(member, place_add("Another box"));
    assert_eq!(next.revision, rev.next());
}

/// A backlog of expired command results larger than one call removes is
/// worked through in bounded chunks, oldest first, until only what the
/// floor keeps is left; the rows and the revision are untouched.
#[test]
fn a_backlog_larger_than_one_chunk_is_pruned_across_calls() {
    let mut w = World::new();
    let member = w.member();
    for n in 0..2_500 {
        let command = w.envelope(member.clone(), place_add(&format!("Box {n}")));
        w.store.apply(&command, w.now).unwrap();
        w.pass(MINUTE);
    }
    // Forty days later, one more: it and the newest old one are kept.
    w.pass(40 * DAY);
    let newest = w.envelope(member.clone(), place_add("New box"));
    w.store.apply(&newest, w.now).unwrap();
    let rev = w.store.revision();
    let places = w.store.rows(RowKind::Place).unwrap();

    let retention = Retention {
        commands_for: Some(30 * DAY),
        events_for: None,
        history_for: None,
        at_most: 1_000,
        ..Retention::default()
    };
    let mut chunks = Vec::new();
    loop {
        let pruned = w.store.prune(&retention, w.now).unwrap();
        chunks.push(pruned.commands);
        if pruned.commands < retention.at_most as u64 {
            break;
        }
    }
    assert!(chunks.len() >= 3, "{chunks:?}");
    assert!(chunks[..chunks.len() - 1].iter().all(|n| *n == 1_000), "{chunks:?}");
    assert!(chunks.iter().sum::<u64>() >= 2_499, "{chunks:?}");
    assert_eq!(w.store.prune(&retention, w.now).unwrap().commands, 0);
    assert_eq!(w.store.revision(), rev);
    assert_eq!(w.store.rows(RowKind::Place).unwrap(), places);
    assert!(w.store.apply(&newest, w.now).unwrap().replayed);
}

/// A row changed many times keeps its newest history and everything recent;
/// its older churn is compacted away. The rows, the removal markers, the
/// revision and every catch-up (from nothing, as a cold boot reads, and from
/// any revision in the middle) are exactly what they were, and a retried
/// command is still answered from its first time.
#[test]
fn a_long_history_is_compacted_and_every_catch_up_stays_lossless() {
    let mut w = World::new();
    let member = w.member();
    let busy: PlaceId = made(&w.ok(member.clone(), place_add("Busy box")));
    let gone: PlaceId = made(&w.ok(member.clone(), place_add("Gone box")));
    let rename = |place: &PlaceId, n: usize| -> Command {
        serde_json::from_value(serde_json::json!({ "name": "place.update", "args": { "place": place, "name": format!("Busy box {n}") } })).unwrap()
    };
    // Three hundred changes to one row, a month ago.
    let mut middle = Revision::ZERO;
    for n in 0..300 {
        let c = w.envelope(member.clone(), rename(&busy, n));
        w.store.apply(&c, w.now).unwrap();
        if n == 150 {
            middle = w.store.revision();
        }
        w.pass(MINUTE);
    }
    w.ok(member.clone(), Command::PlaceRemove(OnPlace { place: gone.clone() }));
    // Recently, a few more, and one whose result a retry may still ask for.
    w.pass(30 * DAY);
    let recent = w.envelope(member.clone(), rename(&busy, 1_000));
    w.store.apply(&recent, w.now).unwrap();
    for n in 1_001..1_005 {
        let c = w.envelope(member.clone(), rename(&busy, n));
        w.store.apply(&c, w.now).unwrap();
    }

    let busy_ref = RowRef::new(RowKind::Place, busy.as_str());
    let rev = w.store.revision();
    let before_history = w.store.events_of(&busy_ref, EventKind::PlaceUpdated).unwrap();
    assert!(before_history.len() >= 300, "{}", before_history.len());
    let whole: Vec<Vec<Change>> = SyncCollection::ALL.iter().map(|c| w.store.changes_since(*c, Revision::ZERO).unwrap()).collect();
    let from_middle: Vec<Vec<Change>> = SyncCollection::ALL.iter().map(|c| w.store.changes_since(*c, middle).unwrap()).collect();
    let places = w.store.rows(RowKind::Place).unwrap();

    let retention = Retention { history_for: Some(14 * DAY), history_per_row: 64, at_most: 100, ..Retention::default() };
    // Worked through in chunks of at most `at_most`.
    let mut compacted = 0;
    loop {
        let pruned = w.store.prune(&retention, w.now).unwrap();
        assert!(pruned.compacted <= 100);
        compacted += pruned.compacted;
        if !pruned.full(retention.at_most) {
            break;
        }
    }
    assert!(compacted >= 200, "{compacted}");
    assert_eq!(w.store.prune(&retention, w.now).unwrap().compacted, 0, "nothing left to compact");

    // The newest of the row's history, and everything recent, are kept.
    let after_history = w.store.events_of(&busy_ref, EventKind::PlaceUpdated).unwrap();
    assert!(after_history.len() >= 64 && after_history.len() < before_history.len(), "{}", after_history.len());
    assert_eq!(after_history.last(), before_history.last());
    let tail = &before_history[before_history.len() - 64..];
    assert!(tail.iter().all(|e| after_history.contains(e)), "the newest 64 are kept");
    assert!(before_history.iter().filter(|e| e.at >= w.now - 14 * DAY).all(|e| after_history.contains(e)), "everything recent is kept");

    // Nothing a client is sent changed: a cold boot and a catch-up from the middle read the same.
    assert_eq!(w.store.revision(), rev);
    assert_eq!(w.store.rows(RowKind::Place).unwrap(), places);
    let whole_after: Vec<Vec<Change>> = SyncCollection::ALL.iter().map(|c| w.store.changes_since(*c, Revision::ZERO).unwrap()).collect();
    let middle_after: Vec<Vec<Change>> = SyncCollection::ALL.iter().map(|c| w.store.changes_since(*c, middle).unwrap()).collect();
    assert_eq!(whole_after, whole, "a cold boot reads the same rows");
    assert_eq!(middle_after, from_middle, "a catch-up from an old revision reads the same rows and markers");

    // A recent command sent again is answered from its first time; the record carries on.
    assert!(w.store.apply(&recent, w.now).unwrap().replayed);
    assert_eq!(w.store.revision(), rev);
    let next = w.ok(member, place_add("Another box"));
    assert_eq!(next.revision, rev.next());
}

/// History a screen reads whole (messages sent on a line) is never compacted.
#[test]
fn history_kept_whole_is_never_compacted() {
    assert!(pill_record::HISTORY_KEPT.contains(&EventKind::ChannelSent));
    assert!(pill_record::HISTORY_KEPT.contains(&EventKind::AccountResetSpent));
}

/// When a device was paired, and each name it had, outlast the word of its
/// use written every few minutes: that is cut to its newest, they are not.
#[test]
fn a_devices_pairing_and_names_outlast_its_use() {
    let mut w = World::new();
    let member = w.member();
    let device: DeviceId = made(&w.ok(member.clone(), Command::DevicePair(DevicePair { id: None, name: "Phone".into(), public_key: format!("sha256:{}", "77".repeat(32)), node: None })));
    w.ok(member, Command::DeviceRename(DeviceRename { device: device.clone(), name: "Work phone".into() }));
    for _ in 0..200 {
        w.pass(5 * MINUTE);
        let at = w.now;
        w.hub(Command::HubDeviceSeen(DeviceSeen { device: device.clone(), at, force: false })).unwrap();
    }
    w.pass(40 * DAY);
    let retention = Retention { history_for: Some(14 * DAY), history_per_row: 64, ..Retention::default() };
    while w.store.prune(&retention, w.now).unwrap().full(retention.at_most) {}
    let row = RowRef::new(RowKind::Device, device.as_str());
    let left = |kind: EventKind| w.store.events_of(&row, kind).unwrap().len();
    assert_eq!(left(EventKind::DeviceSeen), 64, "its use, cut to the newest");
    assert_eq!((left(EventKind::DevicePaired), left(EventKind::DeviceRenamed)), (1, 1));
}

/// A machine's too, whose use is written as often.
#[test]
fn a_machines_pairing_and_names_outlast_its_use() {
    let mut w = World::new();
    let member = w.member();
    let node: NodeId = made(&w.ok(member.clone(), Command::NodePair(NodePair { id: None, name: "Mac".into(), public_key: format!("sha256:{}", "78".repeat(32)) })));
    w.ok(member, Command::NodeRename(NodeRename { node: node.clone(), name: "Studio Mac".into() }));
    for _ in 0..200 {
        w.pass(5 * MINUTE);
        let at = w.now;
        w.hub(Command::HubNodeSeen(NodeSeen { node: node.clone(), at, force: false })).unwrap();
    }
    w.pass(40 * DAY);
    let retention = Retention { history_for: Some(14 * DAY), history_per_row: 64, ..Retention::default() };
    while w.store.prune(&retention, w.now).unwrap().full(retention.at_most) {}
    let row = RowRef::new(RowKind::Node, node.as_str());
    let left = |kind: EventKind| w.store.events_of(&row, kind).unwrap().len();
    assert_eq!(left(EventKind::NodeSeen), 64, "its use, cut to the newest");
    assert_eq!((left(EventKind::NodePaired), left(EventKind::NodeRenamed)), (1, 1));
}

/// A record of schema 6 whose nodes carry their own skills and MCP servers
/// in their JSON (`r_node`, as `node.set_skills` and `node.set_mcp_servers`
/// wrote them, with fields of shapes older and newer than this build's) is
/// brought to schema 7 in place: every node opens and reads as it was, the
/// hub's own skills and MCP servers start empty beside them, and nothing of
/// a node's is moved into them.
#[test]
fn a_schema_6_record_with_nodes_own_skills_and_mcp_servers_opens_at_7_and_after() {
    let dir = folder("legacy-node-tools");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    assert_eq!(migrate_to(&mut old, 6, MIGRATIONS).unwrap(), 6);
    let node = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let body = serde_json::json!({
        "id": node, "name": "Studio", "public_key": format!("sha256:{}", "ab".repeat(32)),
        "skills": [
            { "name": "notes", "from": "~/skills/notes", "on": true, "projects": [] },
            { "name": "older", "from": "~/skills/older", "on": false }
        ],
        "mcp_servers": [
            { "name": "tracker", "target": "tracker-mcp --stdio", "on": true },
            { "name": "docs", "target": "https://docs.example/mcp", "on": true, "projects": ["prj_01ARZ3NDEKTSV4RRFFQ69G5F02"] }
        ],
        "a_field_no_build_has_yet": { "kind": "later" },
        "rev": 1, "created_rev": 1
    });
    old.execute(
        "INSERT INTO r_node (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2)",
        rusqlite::params![node, body.to_string()],
    )
    .unwrap();
    drop(old);

    let store = SqliteStore::open(&path).unwrap();
    // At 7, or one step ahead (`next-schema`, as CI runs it): no step
    // touches a node's own JSON.
    assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let row = store.find::<Node>(node).unwrap().expect("the node reads as it was");
    assert_eq!(row.name, "Studio");
    assert_eq!(row.skills.iter().map(|s| (s.name.as_str(), s.on)).collect::<Vec<_>>(), [("notes", true), ("older", false)]);
    assert_eq!(row.mcp_servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["tracker", "docs"]);
    assert_eq!(store.all::<Node>().unwrap().len(), 1);
    assert!(store.all::<SkillRow>().unwrap().is_empty(), "nothing of a node's is moved");
    assert!(store.all::<McpServerRow>().unwrap().is_empty(), "nothing of a node's is moved");
    drop(store);
    let conn = raw(&path);
    verify_schema(&conn).unwrap();
    drop(conn);

    // The same node, with its own skills and MCP servers taken out of its
    // JSON (as once they are retired): it reads, with none.
    let conn = raw(&path);
    let bare = serde_json::json!({ "id": node, "name": "Studio", "public_key": format!("sha256:{}", "ab".repeat(32)), "rev": 1, "created_rev": 1 });
    conn.execute("UPDATE r_node SET body = ?1 WHERE id = ?2", rusqlite::params![bare.to_string(), node]).unwrap();
    drop(conn);
    let store = SqliteStore::open(&path).unwrap();
    let row = store.find::<Node>(node).unwrap().unwrap();
    assert!(row.skills.is_empty() && row.mcp_servers.is_empty());
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record of schema 13, full of a project and its board, is brought to
/// schema 23 in place (or one step ahead): every row kept, retention
/// provenance made empty, and a message then tagged, found by its
/// provenance and purged as a new record's is.
#[test]
fn a_schema_13_record_takes_retention_provenance_once_brought_up() {
    let dir = folder("provenance-from-13");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    assert_eq!(migrate_to(&mut old, 13, MIGRATIONS).unwrap(), 13);
    assert!(!has_any(&old, "retention_prov"));
    old.execute("INSERT INTO r_thing (id, rev, created_rev, gone, body, key) VALUES ('kept', 1, 1, 0, '{}', 'kept')", []).unwrap();
    let before = counts(&old);
    drop(old);

    let mut w = World::with(SqliteStore::open(&path).unwrap());
    assert_eq!(w.store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let project = w.project("Spring launch");
    let worker = w.thread(Some(&project), "Read the drive");
    let source = RetentionSource { integration_id: "dev.pill.google-workspace".into(), profile_id: None, at: w.now };
    let tagged = Command::BoardPost(BoardPostArgs { channel: Some("research".into()), body: "Figures from the drive.".into(), retention_sources: vec![source], ..BoardPostArgs::default() });
    w.ok(World::agent(&worker), tagged);
    let conn = raw(&path);
    verify_schema(&conn).unwrap();
    let kept: i64 = conn.query_row("SELECT COUNT(*) FROM r_thing WHERE id = 'kept'", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 1, "{before:?}");
    let lines: i64 = conn.query_row("SELECT COUNT(*) FROM retention_provenance WHERE row_kind = 'board_post'", [], |row| row.get(0)).unwrap();
    assert_eq!(lines, 1);
    let plan: String = conn
        .query_row("EXPLAIN QUERY PLAN SELECT row_id FROM retention_provenance WHERE integration_id = 'x' AND at <= 5", [], |row| row.get(3))
        .unwrap();
    assert!(plan.contains("retention_prov"), "found by its index, never a scan: {plan}");
    drop(conn);
    let purged = w.hub(Command::HubRetentionPurge(RetentionPurge { integration_id: "dev.pill.google-workspace".into(), ..RetentionPurge::default() })).unwrap();
    assert!(matches!(purged.output, Output::Done), "{:?}", purged.output);
    drop(w);
    let conn = raw(&path);
    let lines: i64 = conn.query_row("SELECT COUNT(*) FROM retention_provenance", [], |row| row.get(0)).unwrap();
    assert_eq!(lines, 0, "its lines go with it");
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record of schema 12, full of a project, its Discussion and curated
/// rows, is brought to schema 23 in place (or one step ahead): every row
/// kept, the decision ledger made empty, and a decision then recorded,
/// superseded and indexed by Memory's curated tier as a new record's is.
#[test]
fn a_schema_12_record_takes_decisions_once_brought_up() {
    let dir = folder("decisions-from-12");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    assert_eq!(migrate_to(&mut old, 12, MIGRATIONS).unwrap(), 12);
    assert!(!has_any(&old, "r_decision"));
    drop(old);
    // Rows written at 12 (the table of decisions is not there yet).
    let conn = raw(&path);
    conn.execute("INSERT INTO r_thing (id, rev, created_rev, gone, body, key) VALUES ('kept', 1, 1, 0, '{}', 'kept')", []).unwrap();
    let before = counts(&conn);
    drop(conn);

    let mut w = World::with(SqliteStore::open(&path).unwrap());
    assert_eq!(w.store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let project = w.project("Spring launch");
    let talk = w.discussion(&project, "Database choice");
    let record = |args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": "decision.record", "args": args })).unwrap() };
    let first = w.ok(w.member(), record(serde_json::json!({ "project": project, "title": "Main database", "statement": "Use Postgres", "thread": talk })));
    let Output::Decision { id: pg, .. } = first.output else { panic!("{:?}", first.output) };
    w.ok(w.member(), record(serde_json::json!({ "project": project, "title": "Main database", "statement": "Use MySQL", "supersedes": pg })));
    drop(w);

    let conn = raw(&path);
    verify_schema(&conn).unwrap();
    let kept: i64 = conn.query_row("SELECT COUNT(*) FROM r_thing WHERE id = 'kept'", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 1, "{before:?}");
    let decisions: i64 = conn.query_row("SELECT COUNT(*) FROM r_decision WHERE gone = 0", [], |row| row.get(0)).unwrap();
    assert_eq!(decisions, 2);
    let docs: Vec<(String, Option<String>)> = conn
        .prepare("SELECT title, superseded_by FROM curated_doc WHERE kind = 'decision' ORDER BY superseded_by IS NULL")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(docs.len(), 2, "both indexed: {docs:?}");
    assert!(docs[0].1.is_some() && docs[1].1.is_none(), "the superseded one names its successor: {docs:?}");
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// LAT-C: a live record from the build before the indexes on a thread's
/// parent, on whether it is a hidden worker, and on how many items an item
/// names as overlapping (none of them on its file, its rows already
/// written) opens as it was: each index is made over the rows it holds, at
/// the same schema version and revision, and the reads through them search
/// rather than read every row. Opened again, nothing changes.
#[test]
fn a_record_from_before_gains_the_lat_c_indexes_over_its_rows() {
    let dir = folder("lat-c-indexes");
    let path = dir.join("record.db");
    let added = ["r_thread_j3", "r_thread_j4", "r_item_j0"];
    let rev = {
        let store = SqliteStore::open(&path).unwrap();
        store.revision()
    };
    let conn = raw(&path);
    let version = user_version(&conn).unwrap();
    for index in added {
        conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO r_thread (id, rev, created_rev, body, state) VALUES \
           ('thr_helper', 1, 1, json_object('parent', json_object('thread', 'thr_parent', 'as', 'helper')), 'warm'), \
           ('thr_hidden', 1, 1, json_object('origin', json_object('kind', 'hub', 'hidden', json('true'))), 'asleep'); \
         INSERT INTO r_thread (id, rev, created_rev, gone, body, state) VALUES \
           ('thr_hidden_removed', 1, 1, 1, json_object('origin', json_object('kind', 'hub', 'hidden', json('true'))), 'asleep'); \
         INSERT INTO r_item (id, rev, created_rev, body, state) VALUES \
           ('itm_a', 1, 1, json_object('overlaps', json_array(json_object('other', 'itm_b'))), 'open');",
    )
    .unwrap();
    assert!(verify_schema(&conn).is_err(), "a record without the indexes has drifted");
    drop(conn);
    for _ in 0..2 {
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.revision(), rev);
        drop(store);
        let conn = raw(&path);
        verify_schema(&conn).unwrap();
        assert_eq!(user_version(&conn).unwrap(), version);
        for index in added {
            assert!(has_any(&conn, index), "{index} is made on open");
        }
        let reads = [
            (
                "SELECT id FROM r_thread WHERE gone = 0 AND (json_extract(body, '$.parent.thread') = 'thr_parent' \
                 AND json_extract(body, '$.parent.as') = 'helper' AND state != 'archived')",
                "r_thread_j3",
                "thr_helper",
            ),
            (
                "SELECT id FROM r_thread WHERE gone = 0 AND (json_extract(body, '$.origin.hidden') = 1 AND state IN ('warm', 'asleep'))",
                "r_thread_j4 (<expr>=? AND gone=? AND state=?)",
                "thr_hidden",
            ),
            (
                "SELECT id FROM r_item WHERE gone = 0 AND (json_array_length(body, '$.overlaps') > 0 AND id != 'itm_b' \
                 AND EXISTS (SELECT 1 FROM json_each(body, '$.overlaps') o WHERE json_extract(o.value, '$.other') = 'itm_b'))",
                "r_item_j0",
                "itm_a",
            ),
        ];
        for (sql, index, id) in reads {
            let plan: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let plan = plan.join("; ");
            // `USING INDEX`, or `USING COVERING INDEX` once all a read
            // wants is in the index (`id` and `gone` in `r_thread_j4`).
            assert!(plan.contains(&format!("INDEX {index}")), "{sql}: {plan}");
            assert!(!plan.split("; ").any(|step| step.starts_with("SCAN ") && !step.contains("VIRTUAL TABLE")), "{sql}: {plan}");
            let found: Vec<String> = conn
                .prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(found, [id], "{sql}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A live record from the build before the check-in digest's indexes (a
/// project's items of a state and its threads by when they were written,
/// and the items that say a wait on a hold) opens as it was: each is made
/// over the rows it holds, at the same schema version and revision, and
/// what a hold holds is found through its own. Opened again, nothing
/// changes.
#[test]
fn a_record_from_before_gains_the_check_in_indexes_over_its_rows() {
    let dir = folder("check-in-indexes");
    let path = dir.join("record.db");
    let added = ["r_item_j3", "r_item_j4", "r_thread_j9"];
    let rev = {
        let store = SqliteStore::open(&path).unwrap();
        store.revision()
    };
    let conn = raw(&path);
    let version = user_version(&conn).unwrap();
    for index in added {
        conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO r_item (id, rev, created_rev, body, state) VALUES \
           ('itm_held', 1, 1, json_object('waits_on', json_array(json_object('on', json_object('kind', 'hold', 'hold', 'hld_1')))), 'open'), \
           ('itm_was_held', 1, 1, json_object('waits_on', json_array(json_object('on', json_object('kind', 'hold', 'hold', 'hld_1'), 'resolved', json_object('at', 1)))), 'closed'), \
           ('itm_says_so', 1, 1, json_object('title', '\"kind\":\"hold\"', 'waits_on', json_array()), 'open'); \
         INSERT INTO r_item (id, rev, created_rev, gone, body, state) VALUES \
           ('itm_removed', 1, 1, 1, json_object('waits_on', json_array(json_object('on', json_object('kind', 'hold', 'hold', 'hld_1')))), 'open');",
    )
    .unwrap();
    assert!(verify_schema(&conn).is_err(), "a record without the indexes has drifted");
    drop(conn);
    for _ in 0..2 {
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.revision(), rev);
        let mut held = store.hold_waiters().unwrap();
        held.sort();
        assert_eq!(held, [("hld_1".to_owned(), "itm_held".to_owned()), ("hld_1".to_owned(), "itm_was_held".to_owned())], "open and resolved waits alike, never a removed item's nor a title's words");
        drop(store);
        let conn = raw(&path);
        verify_schema(&conn).unwrap();
        assert_eq!(user_version(&conn).unwrap(), version);
        for index in added {
            assert!(has_any(&conn, index), "{index} is made on open");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// LAT-C2: a live record from the build before the indexes on a thread's
/// queue, on an item's waits and on a board task's reservation (none of
/// them on its file, its rows already written) opens as it was: each index
/// is made over the rows it holds, at the same schema version and
/// revision, LAT-C's left as they were, and the reads through them search
/// rather than read every row, finding what they found before. Opened
/// again, nothing changes.
#[test]
fn a_record_from_before_gains_the_lat_c2_indexes_over_its_rows() {
    let dir = folder("lat-c2-indexes");
    let path = dir.join("record.db");
    let added = ["r_thread_j5", "r_item_j1", "r_board_post_j0"];
    let lat_c = ["r_thread_j3", "r_thread_j4", "r_item_j0"];
    let index_sql = |conn: &Connection, name: &str| -> Option<String> {
        conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?", [name], |row| row.get(0)).ok()
    };
    let rev = {
        let store = SqliteStore::open(&path).unwrap();
        store.revision()
    };
    let conn = raw(&path);
    let version = user_version(&conn).unwrap();
    let lat_c_sql: Vec<Option<String>> = lat_c.iter().map(|i| index_sql(&conn, i)).collect();
    assert!(lat_c_sql.iter().all(Option::is_some), "{lat_c_sql:?}");
    for index in added {
        conn.execute_batch(&format!("DROP INDEX {index};")).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO r_thread (id, rev, created_rev, body, state) VALUES \
           ('thr_queued', 1, 1, json_object('queued', json_array(json_object('id', 'board:wake:7:01ABC', 'text', 'a wake'))), 'warm'), \
           ('thr_idle', 1, 1, json_object('title', 'board:wake:7:', 'queued', json_array()), 'warm'); \
         INSERT INTO r_thread (id, rev, created_rev, gone, body, state) VALUES \
           ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAV', 1, 1, 1, json_object('origin', json_object('kind', 'hub', 'hidden', json('true')), 'queued', json_array()), 'archived'), \
           ('thr_01ARZ3NDEKTSV4RRFFQ69G5FAW', 1, 1, 1, json_object('origin', json_object('kind', 'hub', 'hidden', json('1')), 'queued', json_array()), 'archived'); \
         INSERT INTO r_item (id, rev, created_rev, body, state) VALUES \
           ('itm_waits', 1, 1, json_object('waits_on', json_array(json_object('on', json_object('kind', 'hold', 'hold', 'hld_1')))), 'open'), \
           ('itm_none', 1, 1, json_object('title', '\"hold\"', 'waits_on', json_array()), 'open'); \
         INSERT INTO r_board_post (id, rev, created_rev, body, project, seq, task_state) VALUES \
           ('bpo_for', 1, 1, json_object('task', json_object('for_thread', 'thr_t')), 'prj_a', 1, 'ready'), \
           ('bpo_done', 1, 1, json_object('task', json_object('for_thread', 'thr_d')), 'prj_a', 2, 'done');",
    )
    .unwrap();
    assert!(verify_schema(&conn).is_err(), "a record without the indexes has drifted");
    drop(conn);
    for _ in 0..2 {
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.revision(), rev);
        let removed: Vec<String> = store.removed_hidden_workers().unwrap().iter().map(ToString::to_string).collect();
        assert_eq!(removed, ["thr_01ARZ3NDEKTSV4RRFFQ69G5FAV"], "only a removed worker of the hub that says `\"hidden\":true`");
        assert_eq!(store.hold_waiters().unwrap(), [("hld_1".to_owned(), "itm_waits".to_owned())]);
        drop(store);
        let conn = raw(&path);
        verify_schema(&conn).unwrap();
        assert_eq!(user_version(&conn).unwrap(), version);
        for index in added {
            assert!(has_any(&conn, index), "{index} is made on open");
        }
        let now: Vec<Option<String>> = lat_c.iter().map(|i| index_sql(&conn, i)).collect();
        assert_eq!(now, lat_c_sql, "LAT-C's indexes are left as they were");
        let reads = [
            (
                "SELECT id FROM r_thread WHERE gone = 0 AND (json_array_length(body, '$.queued') > 0 AND state != 'archived' \
                 AND EXISTS (SELECT 1 FROM json_each(body, '$.queued') q \
                             WHERE instr(json_extract(q.value, '$.text'), 'never said') > 0 OR instr(json_extract(q.value, '$.id'), 'board:wake:7:') > 0))",
                "SEARCH r_thread USING INDEX r_thread_j5 (<expr>>?)",
                "thr_queued",
            ),
            (
                "SELECT id FROM r_item WHERE gone = 0 AND (json_array_length(body, '$.waits_on') > 0)",
                "SEARCH r_item USING INDEX r_item_j1 (<expr>>?)",
                "itm_waits",
            ),
            (
                "SELECT json_extract(body, '$.task.for_thread') FROM r_board_post WHERE gone = 0 \
                 AND (json_extract(body, '$.task.for_thread') >= '' AND task_state IN ('waiting', 'ready', 'claimed', 'blocked'))",
                "SEARCH r_board_post USING INDEX r_board_post_j0 (<expr>>?)",
                "thr_t",
            ),
        ];
        for (sql, step, id) in reads {
            let plan: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |row| row.get(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            // Each needs the table (`gone`, `state`, the body): `USING
            // INDEX`, never `USING COVERING INDEX`.
            assert!(plan.iter().any(|s| s == step), "{sql}: {plan:?}");
            assert!(!plan.iter().any(|s| s.starts_with("SCAN ") && !s.contains("VIRTUAL TABLE")), "{sql}: {plan:?}");
            let found: Vec<String> = conn
                .prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(found, [id], "{sql}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record of schema 18, full of a project and its thread, is brought to
/// schema 23 in place (or one step ahead): every row kept, the composer's
/// tables made empty, and a snippet and a draft then kept as a new
/// record's are. A partial index that lost its `WHERE`, or the slugs' index
/// its place, is drift: refused on open, never left to let two through.
#[test]
fn a_schema_18_record_takes_snippets_and_drafts_once_brought_up() {
    let dir = folder("composer-from-18");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    assert_eq!(migrate_to(&mut old, 18, MIGRATIONS).unwrap(), 18);
    assert!(!has_any(&old, "snippet") && !has_any(&old, "composer_draft"));
    old.execute("INSERT INTO r_thing (id, rev, created_rev, gone, body, key) VALUES ('kept', 1, 1, 0, '{}', 'kept')", []).unwrap();
    drop(old);

    let mut w = World::with(SqliteStore::open(&path).unwrap());
    assert_eq!(w.store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let project = w.project("Spring launch");
    let thread = w.thread(Some(&project), "Print run");
    let member = w.member();
    w.ok(member.clone(), Command::SnippetSave(SnippetSave { project: Some(project.clone()), title: "Weekly".into(), slug: Some("weekly".into()), body: "Report".into(), ..Default::default() }));
    w.ok(member, Command::ComposerDraftPut(ComposerDraftPut { target: thread.to_string(), words: "Half a".into(), client_updated_at: 1, ..Default::default() }));
    drop(w);
    let conn = raw(&path);
    verify_schema(&conn).unwrap();
    let count = |table: &str| -> i64 { conn.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE gone = 0"), [], |row| row.get(0)).unwrap() };
    assert_eq!((count("r_snippet"), count("r_composer_draft")), (1, 1));
    let kept: i64 = conn.query_row("SELECT COUNT(*) FROM r_thing WHERE id = 'kept'", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 1);
    let of: (String, String) = conn.query_row("SELECT thread, target FROM r_composer_draft", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(of, (thread.to_string(), thread.to_string()));

    for (index, without) in [
        ("idx_composer_draft_thread", "CREATE INDEX idx_composer_draft_thread ON r_composer_draft(thread, gone)"),
        ("idx_snippet_scope_slug", "CREATE UNIQUE INDEX idx_snippet_scope_slug ON r_snippet(project, slug) WHERE gone = 0 AND slug != ''"),
    ] {
        let made: String = conn.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [index], |row| row.get(0)).unwrap();
        conn.execute_batch(&format!("DROP INDEX {index}; {without};")).unwrap();
        assert!(verify_schema(&conn).unwrap_err().to_string().contains(index), "{index}");
        conn.execute_batch(&format!("DROP INDEX {index}; {made};")).unwrap();
        verify_schema(&conn).unwrap();
    }
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

// --------------------------------------- a sandbox's fraction of a GiB

/// A record of schema 21 is brought to 22, which changes no table, and then
/// keeps what E2B's plugin says of its sizes: a default of half a GiB. The
/// schema 21 build reads `ram_gb` as a whole number alone, so it could read
/// no workspace that holds one: it refuses the record by its version, to
/// migrate or to make, and leaves every byte of it as it was.
#[test]
fn a_record_with_a_fraction_of_a_gib_is_refused_untouched_by_the_schema_21_build() {
    let dir = folder("fractional-ram");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    assert_eq!(migrate_to(&mut old, 21, MIGRATIONS).unwrap(), 21);
    let tables = shape(&old);
    assert_eq!(migrate_to(&mut old, 22, MIGRATIONS).unwrap(), 22);
    assert_eq!(shape(&old), tables, "the step changes no table");
    drop(old);

    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "e2b.dev".into(), name: None, credential: Some("sandbox:e2b.dev".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true };
    w.ok(w.member(), Command::SandboxProviderAdd(add));
    let provider = |w: &World| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].clone();
    let e2b = provider(&w);
    let resources = SandboxResources { sizes: vec![SandboxSizeSpec::with_mib("default", 2, 512), SandboxSizeSpec::new("small", 1, 1)], default_vcpu: Some(2), default_ram_gb: Some(RamGb::mib(512)), ..Default::default() };
    w.hub(Command::HubSandboxDescribed(SandboxDescribed { provider: e2b.id, fields: e2b.fields, capabilities: Default::default(), resources: resources.clone() })).unwrap();
    assert_eq!(provider(&w).resources, resources, "read back as it was said");
    drop(w);

    // Back at 22: the steps after it are this build's own.
    let conn = raw(&path);
    conn.pragma_update(None, "user_version", 22).unwrap();
    let body: String = conn.query_row("SELECT body FROM r_workspace", [], |row| row.get(0)).unwrap();
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    let kept = &body["sandbox_providers"][0]["resources"];
    assert_eq!((&kept["default_ram_gb"], &kept["sizes"][0]["ram_gb"], &kept["sizes"][1]["ram_gb"]), (&serde_json::json!(0.5), &serde_json::json!(0.5), &serde_json::json!(1)));
    assert!(serde_json::from_value::<u32>(kept["default_ram_gb"].clone()).is_err(), "no whole number, as the schema 21 build reads it");
    drop(conn);

    let bytes = std::fs::read(&path).unwrap();
    let mut before = raw(&path);
    for err in [migrate_to(&mut before, 21, &MIGRATIONS[..21]).unwrap_err(), migrate_with(&mut before, 21, None, &MIGRATIONS[..21]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { found: 22, supported: 21 }), "{err}");
    }
    assert_eq!(user_version(&before).unwrap(), 22);
    drop(before);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------- read aloud's row

/// A record of schema 22, with a row of its own, is brought to schema 23 in
/// place (or one step ahead): every row kept, `r_tts` made empty by the step
/// alone, and read aloud then set as a new record's is. The schema 22 build
/// refuses it then, untouched: an open ask may hold a `tts.*` command it
/// cannot read.
#[test]
fn a_schema_22_record_takes_read_aloud_once_brought_up() {
    let dir = folder("read-aloud-from-22");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    assert_eq!(migrate_to(&mut old, 22, MIGRATIONS).unwrap(), 22);
    assert!(!has_any(&old, "r_tts"));
    let had = shape(&old);
    old.execute("INSERT INTO r_thing (id, rev, created_rev, gone, body, key) VALUES ('kept', 1, 1, 0, '{}', 'kept')", []).unwrap();
    assert_eq!(migrate_to(&mut old, 23, MIGRATIONS).unwrap(), 23);
    let added: Vec<String> = shape(&old).into_iter().filter(|line| !had.contains(line)).collect();
    assert!(!added.is_empty() && added.iter().all(|line| line.contains(" on r_tts")), "the step adds r_tts alone: {added:?}");
    let rows: i64 = old.query_row("SELECT COUNT(*) FROM r_tts", [], |row| row.get(0)).unwrap();
    assert_eq!(rows, 0, "nothing backfilled");
    drop(old);

    let mut w = World::with(SqliteStore::open(&path).unwrap());
    assert_eq!(w.store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let set: Command = serde_json::from_value(serde_json::json!({ "name": "tts.set_config", "args": { "mode": "local", "local_model": "kokoro-82m" } })).unwrap();
    w.ok(w.member(), set);
    assert_eq!(w.store.find::<Tts>(TTS_KEY).unwrap().unwrap().config.local_model, "kokoro-82m");
    drop(w);
    let conn = raw(&path);
    verify_schema(&conn).unwrap();
    let kept: i64 = conn.query_row("SELECT COUNT(*) FROM r_thing WHERE id = 'kept'", [], |row| row.get(0)).unwrap();
    assert_eq!(kept, 1);
    drop(conn);

    let bytes = std::fs::read(&path).unwrap();
    let mut before = raw(&path);
    for err in [migrate_to(&mut before, 22, &MIGRATIONS[..22]).unwrap_err(), migrate_with(&mut before, 22, None, &MIGRATIONS[..22]).unwrap_err()] {
        assert!(matches!(err, MigrateError::Newer { supported: 22, .. }), "{err}");
    }
    drop(before);
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is not changed by a refusal");
    let _ = std::fs::remove_dir_all(&dir);
}

// --------------------------------------------- a job's thread and state

/// A job's id and thread, the `n`th of each.
fn job_id(n: usize) -> String {
    format!("job_01JD{n:022}")
}

fn thread_id(n: usize) -> String {
    format!("thr_01JD{n:022}")
}

/// Jobs as a build before schema 20 kept them, in their bodies alone: one
/// of each state, there and removed; one let go of, its body cut; and one
/// whose body names no thread and no state.
fn jobs_before_their_columns(conn: &Connection) -> i64 {
    let mut n = 0;
    let mut put = |gone: bool, body: serde_json::Value| {
        n += 1;
        let mut body = body;
        body["id"] = job_id(n).into();
        conn.execute(
            "INSERT INTO r_job (id, rev, created_rev, gone, body) VALUES (?1, ?2, ?2, ?3, ?4)",
            rusqlite::params![job_id(n), n as i64, gone, body.to_string()],
        )
        .unwrap();
    };
    for (at, state) in ["queued", "running", "done", "failed", "stopped"].into_iter().enumerate() {
        for gone in [false, true] {
            put(gone, serde_json::json!({ "thread": thread_id(at % 3), "command": "make", "state": state, "at": at, "output_tail": "x".repeat(5_000), "rev": 1, "created_rev": 1 }));
        }
    }
    put(true, serde_json::json!({ "thread": thread_id(1), "at": 1, "state": "done" }));
    put(true, serde_json::json!({}));
    n as i64
}

/// The jobs whose columns do not say what their bodies do, there or gone.
fn jobs_out_of_step(conn: &Connection) -> Vec<String> {
    conn.prepare("SELECT id FROM r_job WHERE thread IS NOT json_extract(body, '$.thread') OR state IS NOT json_extract(body, '$.state') ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn integrity(conn: &Connection) -> String {
    conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap()
}

/// Every job's row but the two columns schema 20 adds.
fn job_rows(conn: &Connection) -> Vec<(String, i64, i64, i64, String)> {
    conn.prepare("SELECT id, rev, created_rev, gone, body FROM r_job ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// `SqliteStore::job_keys` and `job_threads` say of the live jobs what
/// their bodies do, held to each state and to one id.
fn assert_keys_say_what_bodies_do(store: &SqliteStore, conn: &Connection) {
    type Key = (String, u64, Option<String>);
    let said = |cond: &str| -> Vec<Key> {
        conn.prepare(&format!("SELECT id, rev, json_extract(body, '$.thread') FROM r_job WHERE gone = 0 AND {cond} ORDER BY id"))
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u64, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let keys = |state: Option<&str>, id: Option<&str>| -> Vec<Key> { store.job_keys(state, id).unwrap().into_iter().map(|key| (key.id, key.rev, key.thread)).collect() };
    let all = said("1");
    assert_eq!(keys(None, None), all);
    for state in ["queued", "running", "done", "failed", "stopped", "Done", "no-such-state"] {
        let of = said(&format!("json_extract(body, '$.state') = '{state}'"));
        assert_eq!(keys(Some(state), None), of, "{state}");
        for (id, ..) in &all {
            let one: Vec<Key> = of.iter().filter(|key| key.0 == *id).cloned().collect();
            assert_eq!(keys(Some(state), Some(id)), one, "{state} {id}");
        }
    }
    for key in &all {
        assert_eq!(keys(None, Some(&key.0)), std::slice::from_ref(key));
    }
    let mut threads = store.job_threads().unwrap();
    threads.sort();
    assert_eq!(threads, all.into_iter().map(|(id, _, thread)| (id, thread)).collect::<Vec<_>>());
}

/// A record of schema 19 with jobs in every state, there and removed, is
/// brought to schema 20 (or one step ahead) by the steps alone and by
/// opening it: each job's thread and state stand beside its body, a removed
/// one's too, nothing else of it touched, and the jobs' keys are what the
/// bodies say.
#[test]
fn a_schema_19_record_keeps_each_jobs_thread_and_state_beside_its_body_once_brought_up() {
    let dir = folder("jobs-from-19");
    let before = |name: &str| -> (PathBuf, i64) {
        let path = dir.join(name);
        let mut old = raw(&path);
        assert_eq!(migrate_to(&mut old, 19, MIGRATIONS).unwrap(), 19);
        assert!(!has_column(&old, "r_job", "thread") && !has_column(&old, "r_job", "state"));
        let jobs = jobs_before_their_columns(&old);
        assert!(verify_schema(&old).is_err(), "short of this build");
        (path, jobs)
    };

    // By the steps alone.
    let (path, jobs) = before("steps.db");
    let mut conn = raw(&path);
    let rows = job_rows(&conn);
    assert_eq!(rows.len() as i64, jobs);
    assert_eq!(migrate_to(&mut conn, 20, MIGRATIONS).unwrap(), 20);
    assert_eq!(job_rows(&conn), rows, "every row as it was");
    assert_eq!(jobs_out_of_step(&conn), Vec::<String>::new());
    let filled: i64 = conn.query_row("SELECT COUNT(*) FROM r_job WHERE thread IS NOT NULL AND state IS NOT NULL", [], |row| row.get(0)).unwrap();
    assert_eq!(filled, jobs - 1, "all but the one whose body names neither");
    let gone: i64 = conn.query_row("SELECT COUNT(DISTINCT state) FROM r_job WHERE gone = 1", [], |row| row.get(0)).unwrap();
    assert_eq!(gone, 5, "a removed job's too");
    assert_eq!(integrity(&conn), "ok");
    drop(conn);

    // By opening it.
    let (path, _) = before("open.db");
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    let conn = raw(&path);
    verify_schema(&conn).unwrap();
    assert_eq!(job_rows(&conn), rows, "every row as it was");
    assert_eq!(jobs_out_of_step(&conn), Vec::<String>::new());
    assert_eq!(integrity(&conn), "ok");
    assert_eq!(store.job_keys(None, None).unwrap().len(), 5);
    assert_keys_say_what_bodies_do(&store, &conn);
    drop((store, conn));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Opened again, a record at this version has no job of it read or written:
/// what a column was made to say stays said. Only where a column is missing
/// are they filled, from the bodies; an index alone that is missing is made
/// over what they hold.
#[test]
fn a_records_jobs_are_filled_once_and_never_on_a_later_open() {
    let dir = folder("jobs-once");
    let path = dir.join("record.db");
    let mut old = raw(&path);
    migrate_to(&mut old, 19, MIGRATIONS).unwrap();
    jobs_before_their_columns(&old);
    drop(old);
    drop(SqliteStore::open(&path).unwrap());

    // Marks no backfill would leave.
    let marked = job_id(1);
    let mark = || assert_eq!(raw(&path).execute("UPDATE r_job SET thread = 'marked', state = 'marked' WHERE id = ?1", [&marked]).unwrap(), 1);
    mark();
    for _ in 0..2 {
        drop(SqliteStore::open(&path).unwrap());
        let conn = raw(&path);
        assert_eq!(jobs_out_of_step(&conn), [marked.as_str()], "no job is written as it opens");
        assert_eq!(integrity(&conn), "ok");
    }
    // The index alone missing: made again, the jobs left as they are.
    raw(&path).execute_batch("DROP INDEX r_job_keys;").unwrap();
    drop(SqliteStore::open(&path).unwrap());
    assert_eq!(jobs_out_of_step(&raw(&path)), [marked.as_str()]);
    verify_schema(&raw(&path)).unwrap();

    // Either column missing: both filled from the bodies.
    for col in ["thread", "state"] {
        mark();
        raw(&path).execute_batch(&format!("DROP INDEX r_job_keys; ALTER TABLE r_job DROP COLUMN {col};")).unwrap();
        drop(SqliteStore::open(&path).unwrap());
        let conn = raw(&path);
        assert_eq!(jobs_out_of_step(&conn), Vec::<String>::new(), "{col}");
        assert_eq!(integrity(&conn), "ok");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every write of a job leaves its columns saying what its body does: asked
/// for, started, ended each way, let go of once old, and cut at a start.
#[test]
fn a_jobs_columns_say_what_its_body_does_after_every_write() {
    let dir = folder("jobs-writes");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let project = w.project("Spring launch");
    let (busy, quiet) = (w.thread(Some(&project), "Busy"), w.thread(Some(&project), "Quiet"));
    let conn = raw(&path);
    let start = |w: &mut World, thread: &ThreadId| -> JobId {
        w.pass(1_000);
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: Some(false), node: None, folder: None, if_allowed: false };
        made(&w.ok(w.member(), Command::JobStart(start)))
    };
    let set = |w: &mut World, job: &JobId, state: JobState| {
        let set = JobStateSet { job: job.clone(), state, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false };
        w.hub(Command::HubJobState(set)).unwrap();
    };
    let columns = |job: &JobId| -> (Option<String>, Option<String>, bool) { conn.query_row("SELECT thread, state, gone FROM r_job WHERE id = ?1", [job.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap() };
    let is = |thread: &ThreadId, state: &str, gone: bool| (Some(thread.to_string()), Some(state.to_owned()), gone);

    let mut quiets = Vec::new();
    for (end, said) in [(None, "running"), (Some(JobState::Done), "done"), (Some(JobState::Failed), "failed"), (Some(JobState::Stopped), "stopped")] {
        let job = start(&mut w, &quiet);
        assert_eq!(columns(&job), is(&quiet, "queued", false));
        set(&mut w, &job, JobState::Running);
        assert_eq!(columns(&job), is(&quiet, "running", false));
        if let Some(end) = end {
            set(&mut w, &job, end);
        }
        assert_eq!(columns(&job), is(&quiet, said, false));
        quiets.push(job);
    }
    start(&mut w, &quiet);
    // What a state is called is what its JSON says.
    for state in [JobState::Queued, JobState::Running, JobState::Done, JobState::Failed, JobState::Stopped] {
        let said = serde_json::to_value(state).unwrap();
        assert_eq!(w.store.job_keys(said.as_str(), None).unwrap().len(), 1, "{state:?}");
    }

    // Past what is kept of a thread: let go of, its body cut.
    let mut busies = Vec::new();
    for _ in 0..105 {
        let job = start(&mut w, &busy);
        set(&mut w, &job, JobState::Running);
        set(&mut w, &job, JobState::Failed);
        busies.push(job);
    }
    let pruned = w.store.prune(&Retention::default(), w.now).unwrap();
    assert_eq!(pruned.retired_jobs, 5);
    assert_eq!(columns(&busies[0]), is(&busy, "failed", true));
    assert_eq!(columns(&busies[104]), is(&busy, "failed", false));
    assert_eq!(jobs_out_of_step(&conn), Vec::<String>::new());

    // Cut as the hub starts, one there and one removed (`write_body`).
    for job in [&quiets[1], &busies[0]] {
        conn.execute("UPDATE r_job SET body = json_set(body, '$.command', 'curl https://h/?_token=pv-s3cr3t-key-01') WHERE id = ?1", [job.as_str()]).unwrap();
    }
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    let whole: i64 = conn.query_row("SELECT COUNT(*) FROM r_job WHERE body LIKE '%s3cr3t%'", [], |row| row.get(0)).unwrap();
    assert_eq!(whole, 0, "the premise: both were written again");
    assert_eq!((columns(&quiets[1]), columns(&busies[0])), (is(&quiet, "done", false), is(&busy, "failed", true)));

    assert_eq!(jobs_out_of_step(&conn), Vec::<String>::new());
    assert_keys_say_what_bodies_do(&w.store, &conn);
    drop((w, conn));
    let _ = std::fs::remove_dir_all(&dir);
}
