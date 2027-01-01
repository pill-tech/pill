//! The record's schema version, and the steps that bring an older record
//! up to it.
//!
//! SQLite keeps a number in the file's header, `PRAGMA user_version`. A
//! record says which shape of tables it holds with it:
//!
//! - `0`: nothing has been made yet (or the file predates versioning).
//! - `1..=CURRENT_SCHEMA_VERSION`: a shape this build knows. An older one is
//!   brought up one step at a time.
//! - anything above: written by a newer `pill-hub`. It is never opened, so
//!   a newer shape is never written over by code that does not know it.
//!
//! A new record (version `0` and no tables yet) is made whole at the
//! current version in one transaction: [`schema::create`] writes the tables
//! as this build declares them, and the version is set to
//! [`CURRENT_SCHEMA_VERSION`]. The steps are not run on it: `schema::create`
//! already holds what every step adds, and a step's `ALTER TABLE ... ADD
//! COLUMN` would fail on a column that is there.
//!
//! An existing record is brought up from its version with the steps. Each
//! runs in a transaction of its own (`BEGIN IMMEDIATE`), sets the version as
//! its last statement, and commits. A step that fails rolls back whole: the
//! record is left at the version it had before the step, with nothing of
//! the step in it.
//!
//! Adding a step after release: write the change (create a table, `ALTER
//! TABLE ... ADD COLUMN` with a backfill from `json_extract(body, ...)`,
//! create an index) as a new [`Migration`] at the end of [`MIGRATIONS`],
//! raise [`CURRENT_SCHEMA_VERSION`] to its `to`, and add the column or index
//! to `schema.rs` (both what `schema::create` makes and what its check
//! compares the record with on every open). A new record gets the column
//! from `schema::create`; an old one gets it from the step. The test
//! `a_record_made_new_and_one_brought_up_have_one_shape` in
//! `tests/schema_versions.rs` shows the two must end in the same shape;
//! write one like it for each new step. Step 1 makes the first shape with
//! the live `schema::create`; it runs only on a file at version 0 that
//! already has tables, which no release wrote. When a second step is added,
//! freeze step 1 to a copy of the version 1 tables so it never makes a
//! later shape.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rusqlite::{Connection, TransactionBehavior};

use crate::schema;

/// How a migration is going, for whoever watches the hub start
/// (`pill-watchdog`'s phase heartbeats): a step begun, and a tick each time
/// SQLite has done more work inside a step. A step that is advancing ticks;
/// one that is stuck stops ticking. Nothing here decides a deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Step `step` of `total` (counted from 1) begins.
    Step { step: u32, total: u32, to: u32 },
    /// The step under way did more work.
    Tick { step: u32, total: u32 },
}

type Reporter = Arc<dyn Fn(Progress) + Send + Sync>;

static REPORTER: OnceLock<Reporter> = OnceLock::new();

/// Says where migration progress goes, once per process.
pub fn report_progress(reporter: impl Fn(Progress) + Send + Sync + 'static) {
    let _ = REPORTER.set(Arc::new(reporter));
}

/// SQLite virtual machine instructions between looks at the clock.
const OPS_PER_LOOK: i32 = 10_000;
/// At most one tick this often: a heartbeat, not a flood.
const TICK_EVERY: Duration = Duration::from_millis(100);

fn report(progress: Progress) {
    if let Some(reporter) = REPORTER.get() {
        reporter(progress);
    }
}

/// While `run` runs, every so many SQLite instructions say a tick.
fn with_ticks<T>(conn: &Connection, step: u32, total: u32, run: impl FnOnce() -> T) -> T {
    if REPORTER.get().is_none() {
        return run();
    }
    let last = Mutex::new(Instant::now());
    conn.progress_handler(
        OPS_PER_LOOK,
        Some(move || {
            let mut last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.elapsed() >= TICK_EVERY {
                *last = Instant::now();
                report(Progress::Tick { step, total });
            }
            false
        }),
    );
    let out = run();
    conn.progress_handler(0, None::<fn() -> bool>);
    out
}

/// The shape of the tables this build writes.
#[cfg(not(feature = "next-schema"))]
pub const CURRENT_SCHEMA_VERSION: u32 = 23;
/// A build one step ahead, for the upgrade tests (the `next-schema` feature).
#[cfg(feature = "next-schema")]
pub const CURRENT_SCHEMA_VERSION: u32 = 24;

/// Makes a record's tables whole at one version, on an empty file.
pub type Create = fn(&Connection) -> rusqlite::Result<()>;

/// One step from the version before `to` to `to`.
#[derive(Clone, Copy)]
pub struct Migration {
    /// The version the record is at once the step has run.
    pub to: u32,
    /// What the step does, for errors.
    pub name: &'static str,
    /// The step. Runs inside the step's transaction; it must not begin or
    /// end one of its own.
    pub up: fn(&Connection) -> rusqlite::Result<()>,
}

impl std::fmt::Debug for Migration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Migration")
            .field("to", &self.to)
            .field("name", &self.name)
            .finish()
    }
}

/// The steps of the record, oldest first. Version 1 is the first shape,
/// frozen (`schema::create_first`: every table but the wiki's and the
/// Assistant's); version 2 adds a project's wiki, its revisions, its Hive
/// Review schedule and the search over its pages; version 3 adds the
/// Assistant's requests, pre-approvals, audit, agent-to-agent messages,
/// subscriptions and stored Memory; version 4 adds the pictures a
/// project's wiki keeps. Each of those adds only new tables, so nothing is
/// backfilled. Version 5 adds Memory's curated tier (`curated_doc` and its
/// search, `curated_fts`), backfilled from every live rule, answered ask,
/// wiki page, outcome, role and board post. Version 6 adds the outward
/// actions threads record, a new table with nothing to backfill.
/// Version 7 adds the skills and MCP servers the hub keeps (new tables,
/// nothing backfilled).
/// Version 8 adds the pages agents make for a sidebar and their
/// entries, new tables with nothing to backfill. Version 9 adds
/// integrations' connections, named profiles, places' access, Allow once
/// grants and access requests (new tables; Git accounts move by a command,
/// not here). Version 10 adds deliverables, their revisions, the notes
/// anchored on them and what notices and asks pin (new tables, nothing
/// backfilled). Version 11 changes no table: from it a row may name a
/// Sidebar Page (a View) as who did something (`Actor::Page`) and where a
/// thread came from (`ThreadOrigin::Page`), which a build before cannot
/// read, so a record that may hold them is refused by one untouched.
/// Version 12 adds contact wikis: a `contact` column (indexed) on wiki
/// pages, wiki pictures and the wiki's search rows, every row there is a
/// project's, so nothing is backfilled.
/// Version 13 adds the decision ledger (`r_decision`, a new table with
/// nothing to backfill).
/// Version 14 adds retention provenance (`retention_provenance`: which
/// wiki pages, revisions, board messages and decisions took words from a
/// retention-bound integration), a new table with nothing to backfill.
/// Version 15 adds the metered integration sessions the hub supervises
/// (`r_integration_session`, NI-P4: a new table with nothing to backfill).
/// Version 16 adds the notes the owner's assistant and the conversations
/// that share its hive mind keep for one another (`r_assistant_note`,
/// Assistant Hive Mind S1: a new table with nothing to backfill).
/// Version 17 changes no table: from it a folder a project sends with its
/// work may name its machine (`SentFolder`), which a build before cannot
/// read, so a record that may hold one is refused by one untouched.
/// Version 18 changes no table: from it a record may say which folders
/// threads read and write on the machines, which a build before would drop
/// unread, opening every folder again.
/// Version 19 adds the composer's prompt snippets (`r_snippet`, C12) and
/// the drafts members have not sent (`r_composer_draft`, C13), new tables
/// with nothing to backfill.
/// Version 20 keeps a job's thread and state beside its JSON (`thread` and
/// `state` on `r_job`, backfilled from every job's body, a removed one's
/// too), and an index over them that lists the jobs without their bodies.
/// Version 21 changes no table: from it an open ask may carry a View's
/// request for more folders (`sidebar_page.allow_paths`), which a build
/// before cannot read, and a View's approvals say which rules and which
/// schedule they were given for, which one would drop unread, running a
/// script on a schedule nobody approved.
/// Version 22 changes no table: from it a sandbox provider's sizes may hold
/// a fraction of a GiB (E2B's default, `0.5`), which a build before cannot
/// read, so a record that may hold one is refused by one untouched.
/// Version 23 adds how replies are read aloud (`r_tts`, Hub-Served TTS), a
/// new table with nothing to backfill; from it an open ask may hold a
/// `tts.*` command, which a build before cannot read either.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        to: 1,
        name: "the first shape of the record",
        up: schema::create_first,
    },
    Migration {
        to: 2,
        name: "a project's wiki",
        up: schema::create_wiki,
    },
    Migration {
        to: 3,
        name: "the Assistant's requests, pre-approvals, audit, agent-to-agent messages, subscriptions and memory",
        up: schema::create_assistant,
    },
    Migration {
        to: 4,
        name: "the pictures a project's wiki keeps",
        up: schema::create_wiki_assets,
    },
    Migration {
        to: 5,
        name: "Memory's curated tier, backfilled from every live curated row",
        up: schema::create_curated,
    },
    Migration {
        to: 6,
        name: "structured outward actions recorded by threads",
        up: schema::create_outward_actions,
    },
    Migration {
        to: 7,
        name: "the skills and MCP servers the hub keeps",
        up: schema::create_skills_mcp,
    },
    Migration {
        to: 8,
        name: "the pages agents make for a project's sidebar or Home's, and their entries",
        up: schema::create_sidebar_pages,
    },
    Migration {
        to: 9,
        name: "integrations' profiles, places' access, Allow once grants and access requests",
        up: schema::create_integrations,
    },
    Migration {
        to: 10,
        name: "deliverables, their revisions, anchored notes and pins",
        up: schema::create_deliverables,
    },
    Migration {
        to: 11,
        name: "rows that name a view as who did something or where a thread came from",
        up: schema::mark_page_actors,
    },
    Migration {
        to: 12,
        name: "contact wikis: a contact's pages, pictures and search rows",
        up: schema::create_contact_wikis,
    },
    Migration {
        to: 13,
        name: "the decisions a project's conversations settled",
        up: schema::create_decisions,
    },
    Migration {
        to: 14,
        name: "where durable rows took words from a retention-bound integration",
        up: schema::create_retention_provenance,
    },
    Migration {
        to: 15,
        name: "the metered integration sessions the hub supervises",
        up: schema::create_integration_sessions,
    },
    Migration {
        to: 16,
        name: "the notes the assistant's hive mind shares",
        up: schema::create_assistant_notes,
    },
    Migration {
        to: 17,
        name: "folders a project sends with its work that name their machine",
        up: schema::mark_sent_folder_nodes,
    },
    Migration {
        to: 18,
        name: "which folders threads read and write on the workspace's machines",
        up: schema::mark_folder_access,
    },
    Migration {
        to: 19,
        name: "the composer's prompt snippets and drafts not sent",
        up: schema::create_composer,
    },
    Migration {
        to: 20,
        name: "a job's thread and state beside its JSON, backfilled and indexed",
        up: schema::create_job_columns,
    },
    Migration {
        to: 21,
        name: "Views' requests for folders, and what their approvals were given for",
        up: schema::mark_view_consent,
    },
    Migration {
        to: 22,
        name: "fractional_ram_gb",
        up: schema::mark_fractional_ram_gb,
    },
    Migration {
        to: 23,
        name: "how replies are read aloud",
        up: schema::create_tts,
    },
    #[cfg(feature = "next-schema")]
    Migration {
        to: 24,
        name: "every event's kind, backfilled and indexed (the upgrade tests' step)",
        up: schema::create_next,
    },
];

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error(
        "the record's schema is version {found}, written by a newer pill-hub; this build reads up \
         to version {supported}. Upgrade pill-hub to open it. The file was not changed."
    )]
    Newer { found: u32, supported: u32 },
    #[error("no step brings the record from schema version {from} to {to}")]
    Missing { from: u32, to: u32 },
    #[error("the step to schema version {to} ({name}) failed and was rolled back: {error}")]
    Failed {
        to: u32,
        name: &'static str,
        error: rusqlite::Error,
    },
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),
}

/// The record's schema version.
pub fn user_version(conn: &Connection) -> rusqlite::Result<u32> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(u32::try_from(version).unwrap_or(u32::MAX))
}

/// Refuses a record written by a newer build than this one.
pub fn refuse_newer(conn: &Connection, supported: u32) -> Result<u32, MigrateError> {
    let found = user_version(conn)?;
    if found > supported {
        return Err(MigrateError::Newer { found, supported });
    }
    Ok(found)
}

/// Brings the record up to `target` with `migrations`, one step and one
/// transaction at a time. Returns the version it is at.
///
/// A new record brought to [`CURRENT_SCHEMA_VERSION`] is made whole with
/// [`schema::create`] at once (see the module's notes); any other target
/// runs the steps from version 0.
///
/// A record above `target` is refused and not touched. The steps from the
/// record's version to `target` must all be in `migrations`, each one
/// version past the one before. A step that fails is rolled back whole and
/// its error returned; the steps before it stay committed.
pub fn migrate_to(
    conn: &mut Connection,
    target: u32,
    migrations: &[Migration],
) -> Result<u32, MigrateError> {
    let fresh: Option<Create> = (target == CURRENT_SCHEMA_VERSION).then_some(schema::create);
    migrate_with(conn, target, fresh, migrations)
}

/// Whether the file holds no tables of its own yet.
fn empty(conn: &Connection) -> rusqlite::Result<bool> {
    let tables: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        [],
        |row| row.get(0),
    )?;
    Ok(tables == 0)
}

/// [`migrate_to`] with the maker of the `target` shape given: a new record
/// (version 0, no tables) is made with `fresh` and set to `target` in one
/// transaction; an existing one runs `migrations` from its version.
/// Without `fresh`, a new record runs the steps from version 0.
pub fn migrate_with(
    conn: &mut Connection,
    target: u32,
    fresh: Option<Create>,
    migrations: &[Migration],
) -> Result<u32, MigrateError> {
    let mut at = refuse_newer(conn, target)?;
    if let (0, Some(create), true) = (at, fresh, target > 0) {
        if empty(conn)? {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Another opener may have made it while this one waited for the
            // lock: look again under it.
            if user_version(&tx)? == 0 && empty(&tx)? {
                let made = create(&tx).and_then(|()| tx.pragma_update(None, "user_version", target));
                let failed = |error| MigrateError::Failed {
                    to: target,
                    name: "a new record at the current shape",
                    error,
                };
                match made {
                    Ok(()) => tx.commit().map_err(failed)?,
                    Err(error) => {
                        drop(tx);
                        return Err(failed(error));
                    }
                }
                return Ok(target);
            }
            drop(tx);
            at = refuse_newer(conn, target)?;
        }
    }
    let (first, total) = (at, target.saturating_sub(at));
    while at < target {
        let next = at + 1;
        let step = next - first;
        report(Progress::Step { step, total, to: next });
        let Some(step) = migrations.iter().find(|step| step.to == next) else {
            return Err(MigrateError::Missing {
                from: at,
                to: target,
            });
        };
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Another writer may have moved the record on while this one waited
        // for the lock: read the version again under it.
        let now = user_version(&tx)?;
        if now != at {
            drop(tx);
            at = refuse_newer(conn, target)?;
            continue;
        }
        let index = next - first;
        let ran = with_ticks(&tx, index, total, || (step.up)(&tx).and_then(|()| tx.pragma_update(None, "user_version", step.to)));
        match ran {
            Ok(()) => tx.commit().map_err(|error| MigrateError::Failed {
                to: step.to,
                name: step.name,
                error,
            })?,
            Err(error) => {
                // Dropping the transaction rolls it back.
                drop(tx);
                return Err(MigrateError::Failed {
                    to: step.to,
                    name: step.name,
                    error,
                });
            }
        }
        at = step.to;
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_note(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch("CREATE TABLE note (id INTEGER PRIMARY KEY, text TEXT)")
    }

    fn fail_halfway(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch("CREATE TABLE half (id INTEGER); INSERT INTO no_such_table VALUES (1)")
    }

    #[test]
    fn a_fresh_record_is_made_at_the_current_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert_eq!(user_version(&conn).unwrap(), 0);
        let at = migrate_to(&mut conn, CURRENT_SCHEMA_VERSION, MIGRATIONS).unwrap();
        assert_eq!(at, CURRENT_SCHEMA_VERSION);
        assert_eq!(user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
        schema::verify(&conn).unwrap();
        // Again: nothing to do.
        assert_eq!(
            migrate_to(&mut conn, CURRENT_SCHEMA_VERSION, MIGRATIONS).unwrap(),
            CURRENT_SCHEMA_VERSION
        );
    }

    /// What a later build's `schema::create` would make: the first shape
    /// with a note table already in it.
    fn create_with_note(conn: &Connection) -> rusqlite::Result<()> {
        schema::create(conn)?;
        add_note(conn)
    }

    #[test]
    fn a_new_record_is_made_at_the_target_without_running_the_steps() {
        let mut conn = Connection::open_in_memory().unwrap();
        // Step 1 is the live maker (it has the note table already); step 2
        // adds the note table again. Run in turn on a new record, step 2
        // would fail on a table that is there.
        let steps = [
            Migration { to: 1, name: "the live shape", up: create_with_note },
            Migration { to: 2, name: "a note table", up: add_note },
        ];
        assert!(matches!(
            migrate_with(&mut Connection::open_in_memory().unwrap(), 2, None, &steps).unwrap_err(),
            MigrateError::Failed { to: 2, .. }
        ));
        assert_eq!(migrate_with(&mut conn, 2, Some(create_with_note), &steps).unwrap(), 2);
        assert_eq!(user_version(&conn).unwrap(), 2);
        schema::verify(&conn).unwrap();
        // Again: nothing to do.
        assert_eq!(migrate_with(&mut conn, 2, Some(create_with_note), &steps).unwrap(), 2);
    }

    #[test]
    fn a_newer_record_is_refused_and_left_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION + 1)
            .unwrap();
        let err = migrate_to(&mut conn, CURRENT_SCHEMA_VERSION, MIGRATIONS).unwrap_err();
        assert!(matches!(err, MigrateError::Newer { found, supported }
            if found == CURRENT_SCHEMA_VERSION + 1 && supported == CURRENT_SCHEMA_VERSION));
        assert!(err.to_string().contains("newer pill-hub"), "{err}");
        assert_eq!(user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION + 1);
    }

    #[test]
    fn a_missing_step_is_named() {
        let mut conn = Connection::open_in_memory().unwrap();
        // One past the version this build makes new, so the steps run.
        let past = CURRENT_SCHEMA_VERSION + 1;
        let err = migrate_to(&mut conn, past, MIGRATIONS).unwrap_err();
        assert!(
            matches!(err, MigrateError::Missing { from, to } if from == CURRENT_SCHEMA_VERSION && to == past),
            "{err}"
        );
        // The steps that were there committed.
        assert_eq!(user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn a_failed_step_rolls_back_whole() {
        let mut conn = Connection::open_in_memory().unwrap();
        // Past the version this build makes new, so the steps run.
        let (note, fails) = (CURRENT_SCHEMA_VERSION + 1, CURRENT_SCHEMA_VERSION + 2);
        let mut steps = MIGRATIONS.to_vec();
        steps.push(Migration {
            to: note,
            name: "a note table",
            up: add_note,
        });
        steps.push(Migration {
            to: fails,
            name: "a step that fails",
            up: fail_halfway,
        });
        let err = migrate_to(&mut conn, fails, &steps).unwrap_err();
        assert!(matches!(err, MigrateError::Failed { to, .. } if to == fails), "{err}");
        assert_eq!(user_version(&conn).unwrap(), note);
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('note', 'half')",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(tables, vec!["note".to_owned()]);
    }
}
