//! Retention provenance (schema 14): which durable rows took words from a
//! retention-bound integration, so a disconnect or the hourly
//! `derived_max_days` sweep finds what it must purge without reading any
//! other row.
//!
//! - `retention_provenance`: one row per tagged row and source
//!   (`row_kind`, `row_id`, `integration_id`, `profile_id` with `''` for
//!   none, `at`), indexed by integration, profile and time.
//!
//! Kept in step inside the transaction of every command that writes a
//! wiki page, a wiki revision, a board message (a task's too), a board
//! schedule, a decision, an ask, an item, a page (its versions' sources
//! gathered on it), a page's note, a hold, a shared assistant note or
//! a prompt snippet:
//! `Ctx::put` calls [`on_put`] with the row as stored, and a row carrying
//! `retention_sources` has them written here whole. A row is never
//! untagged but by `hub.retention_purge`, which takes its lines out itself;
//! a line left behind by a row that went another way is harmless (the
//! purge finds nothing to change there, and takes the line out).

use pill_proto::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;

use crate::ctx::R;

/// The table and its indexes: made by schema step 14, and by `create`.
pub(crate) const DDL: &str = "\
CREATE TABLE IF NOT EXISTS retention_provenance (\
  row_kind TEXT NOT NULL, row_id TEXT NOT NULL, integration_id TEXT NOT NULL, \
  profile_id TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL, \
  PRIMARY KEY (row_kind, row_id, integration_id, profile_id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS retention_prov_lookup ON retention_provenance(integration_id, profile_id, at);
CREATE INDEX IF NOT EXISTS retention_prov_at ON retention_provenance(integration_id, at);
";

/// The kinds of row that may be tagged.
pub(crate) const KINDS: &[RowKind] = &[
    RowKind::WikiPage,
    RowKind::WikiRevision,
    RowKind::BoardPost,
    RowKind::BoardSchedule,
    RowKind::Decision,
    RowKind::Ask,
    RowKind::Item,
    RowKind::Page,
    RowKind::Note,
    RowKind::AssistantNote,
    RowKind::Hold,
    RowKind::Snippet,
];

/// Whether rows of `kind` may carry sources.
pub(crate) fn tagged_kind(kind: RowKind) -> bool {
    KINDS.contains(&kind)
}

#[derive(Deserialize)]
struct Sources {
    #[serde(default)]
    retention_sources: Vec<RetentionSource>,
}

/// A row of a tagged kind was written: its sources, if it has any, are
/// written here whole. A row with none writes nothing (and needs no table:
/// a record not brought up yet never holds a tagged row).
pub(crate) fn on_put(conn: &Connection, kind: RowKind, row_id: &str, body: &str) -> R<()> {
    let sources: Sources = serde_json::from_str(body)?;
    if sources.retention_sources.is_empty() {
        return Ok(());
    }
    conn.prepare_cached("DELETE FROM retention_provenance WHERE row_kind = ?1 AND row_id = ?2")?.execute(params![kind.as_str(), row_id])?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO retention_provenance (row_kind, row_id, integration_id, profile_id, at) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (row_kind, row_id, integration_id, profile_id) DO UPDATE SET at = MIN(at, excluded.at)",
    )?;
    for source in &sources.retention_sources {
        insert.execute(params![kind.as_str(), row_id, source.integration_id, source.profile_key(), source.at])?;
    }
    Ok(())
}

/// What a purge takes: one integration, maybe one profile (with the
/// lines that name none, which could be any of its profiles), maybe only
/// what was taken in at or before a time.
#[derive(Clone, Debug)]
pub(crate) struct Scope<'a> {
    pub integration_id: &'a str,
    pub profile_id: Option<&'a str>,
    pub before: Option<Millis>,
}

impl Scope<'_> {
    fn sql(&self) -> (&'static str, Vec<rusqlite::types::Value>) {
        use rusqlite::types::Value as Sql;
        let profile = self.profile_id.map(|p| Sql::Text(p.to_owned())).unwrap_or(Sql::Null);
        let before = self.before.map(Sql::Integer).unwrap_or(Sql::Null);
        (
            "integration_id = ?1 AND (?2 IS NULL OR profile_id = ?2 OR profile_id = '') AND (?3 IS NULL OR at <= ?3)",
            vec![Sql::Text(self.integration_id.to_owned()), profile, before],
        )
    }

    /// Whether a source is one this purge takes.
    pub(crate) fn takes(&self, source: &RetentionSource) -> bool {
        source.integration_id == self.integration_id
            && self.profile_id.is_none_or(|p| source.profile_key() == p || source.profile_key().is_empty())
            && self.before.is_none_or(|before| source.at <= before)
    }
}

/// Every tagged row the purge takes: its kind and key, each once.
pub(crate) fn rows_in(conn: &Connection, scope: &Scope<'_>) -> R<Vec<(RowKind, String)>> {
    let (cond, args) = scope.sql();
    let mut stmt = conn.prepare_cached(&format!("SELECT DISTINCT row_kind, row_id FROM retention_provenance WHERE {cond} ORDER BY row_kind, row_id"))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (kind, id) = row?;
        if let Some(kind) = RowKind::parse(&kind) {
            out.push((kind, id));
        }
    }
    Ok(out)
}

/// Takes out every line the purge took.
pub(crate) fn forget(conn: &Connection, scope: &Scope<'_>) -> R<usize> {
    let (cond, args) = scope.sql();
    Ok(conn.prepare_cached(&format!("DELETE FROM retention_provenance WHERE {cond}"))?.execute(rusqlite::params_from_iter(args.iter()))?)
}

/// Whether any row is tagged at all, with whatever integration.
pub(crate) fn any(conn: &Connection) -> R<bool> {
    Ok(conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM retention_provenance)")?.query_row([], |row| row.get(0))?)
}

/// Whether anything is tagged with the purge's scope: read alone, so an
/// hourly sweep with nothing due writes nothing.
pub(crate) fn any_in(conn: &Connection, scope: &Scope<'_>) -> R<bool> {
    let (cond, args) = scope.sql();
    Ok(conn
        .prepare_cached(&format!("SELECT 1 FROM retention_provenance WHERE {cond} LIMIT 1"))?
        .query_row(rusqlite::params_from_iter(args.iter()), |_| Ok(()))
        .optional()?
        .is_some())
}
