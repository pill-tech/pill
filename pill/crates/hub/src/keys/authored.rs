//! Who made each secret, and the earlier versions of the ones an agent made
//! (AVW-1, wiki `security/agent-vault-writes`).
//!
//! `secret_meta` notes whether the owner or an agent made a secret, which
//! thread of which project did, and who wrote its newest version. Every
//! write over an agent-made one, an agent's or the owner's, first moves the
//! version it takes the place of into `secret_history`, as it is sealed (it
//! is bound to its own name and version, so nothing is opened), in the same
//! transaction: at most [`SECRET_HISTORY_MOST`] of them, the oldest let go.
//! Neither is ever a value a read gives.
//!
//! What an agent may write is decided here too ([`Keys::store_agent_secret`]),
//! inside the write's own transaction: a secret the owner made, one a
//! password manager syncs, one the hub keeps and one holding a sign-in are
//! never an agent's to change, whatever was true a moment before.

use std::collections::{HashMap, HashSet};

use pill_proto::vault::SecretKind;
use pill_proto::{Millis, ProjectId, ThreadId};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::vault_lock::{backups_behind, hub_keeps_in, open_item, seal_item, vpk_of, VaultSecretKey, LOCK_CHANGED};
use super::{seal, sealed_of, Kek, Keys, SecretOwner, Typed};

/// The most earlier versions kept of one secret.
pub const SECRET_HISTORY_MOST: u32 = 20;
/// The most agent-made secrets kept at once, so a loop never fills the file.
pub const AGENT_SECRETS_MOST: u32 = 500;

/// The columns `secret_meta` gains, with their types. One with no `origin`
/// was made before they were: the owner's.
pub(crate) const AUTHOR_COLUMNS: [(&str, &str); 7] = [
    ("origin", "TEXT"),
    ("created_by_thread", "TEXT"),
    ("created_by_project", "TEXT"),
    ("created_at", "INTEGER"),
    ("updated_by_kind", "TEXT"),
    ("updated_by_thread", "TEXT"),
    ("updated_at", "INTEGER"),
];

/// The history's table and index and the authorship's columns, made in
/// `Keys::make_schema`'s one transaction.
pub(super) fn make_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS secret_history (\
            name TEXT NOT NULL, version INTEGER NOT NULL, value BLOB NOT NULL, set_at INTEGER NOT NULL,\
            vault_sealed INTEGER NOT NULL DEFAULT 0, kind TEXT, label TEXT, meta_json TEXT,\
            by_kind TEXT NOT NULL DEFAULT 'owner', by_thread TEXT, by_project TEXT,\
            PRIMARY KEY (name, version));\
         CREATE INDEX IF NOT EXISTS secret_history_name ON secret_history (name, version DESC);",
    )?;
    for (column, kind) in AUTHOR_COLUMNS {
        let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info('secret_meta') WHERE name = ?1").and_then(|mut stmt| stmt.exists([column]))?;
        if !has {
            conn.execute_batch(&format!("ALTER TABLE secret_meta ADD COLUMN {column} {kind};"))?;
        }
    }
    Ok(())
}

fn failed(err: rusqlite::Error) -> String {
    format!("keys.db: {err}")
}

/// A sealed row of the history: its secret's name, its version and its value
/// as it is kept.
type SealedVersion = (String, u64, Result<Vec<u8>, String>);

/// The rows of the history `filter` picks, sealed; `name` is its `?1`.
fn sealed_versions(conn: &Connection, filter: &str, name: Option<&str>) -> Result<Vec<SealedVersion>, String> {
    let mut stmt = conn.prepare(&format!("SELECT h.name, h.version, h.value FROM secret_history h {filter} ORDER BY h.name, h.version")).map_err(failed)?;
    let rows = stmt
        .query_map([name], |row| {
            let (name, version): (String, i64) = (row.get(0)?, row.get(1)?);
            let sealed = sealed_of(row.get_ref(2)?, &format!("secret `{name}`, version {version}"));
            Ok((name, version as u64, sealed))
        })
        .map_err(failed)?;
    rows.collect::<Result<_, _>>().map_err(failed)
}

/// Every earlier version must open under this master key, at its own name
/// and version, as every secret must (`Keys::guard`).
pub(super) fn guard(conn: &Connection, kek: &Kek) -> Result<(), String> {
    for (name, version, sealed) in sealed_versions(conn, "WHERE ?1 IS NULL", None)? {
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        kek.open(&sealed, &seal::secret_aad(&name, version)).map(drop).map_err(|err| format!("keys.db: secret `{name}`, version {version}: {err}"))?;
    }
    Ok(())
}

/// Keeps the version of `name` there is now among its earlier ones, as it is
/// sealed, before it is written over; only one an agent made has any. Who
/// wrote it goes with it.
pub(super) fn archive(conn: &Connection, name: &str) -> Result<(), String> {
    let kept = conn
        .execute(
            "INSERT OR REPLACE INTO secret_history (name, version, value, set_at, vault_sealed, kind, label, meta_json, by_kind, by_thread, by_project) \
             SELECT s.name, s.version, s.value, s.set_at, s.vault_sealed, m.kind, m.label, m.meta_json, COALESCE(m.updated_by_kind, m.origin), \
                CASE WHEN m.updated_by_kind IS NULL THEN m.created_by_thread ELSE m.updated_by_thread END, \
                CASE WHEN COALESCE(m.updated_by_kind, m.origin) = 'agent' THEN m.created_by_project END \
             FROM secret s JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1 AND m.origin = 'agent'",
            [name],
        )
        .map_err(failed)?;
    if kept > 0 {
        conn.execute(
            "DELETE FROM secret_history WHERE name = ?1 AND version NOT IN (SELECT version FROM secret_history WHERE name = ?1 ORDER BY version DESC LIMIT ?2)",
            params![name, SECRET_HISTORY_MOST],
        )
        .map_err(failed)?;
    }
    Ok(())
}

/// Lets every earlier version sealed to a vault's key go, for when there is
/// no such key: how many.
pub(super) fn drop_locked_history(conn: &Connection) -> Result<usize, String> {
    conn.execute("DELETE FROM secret_history WHERE vault_sealed != 0", []).map_err(failed)
}

/// A row as it is kept, each column by its name: put back as it was,
/// whatever columns a later hub adds.
type Row = Vec<(String, rusqlite::types::Value)>;

/// Whether a row was sealed to the vault's key.
fn row_locked(row: &Row) -> bool {
    row.iter().any(|(column, value)| column == "vault_sealed" && !matches!(value, rusqlite::types::Value::Integer(0)))
}

/// `table`'s rows of the secret `name`, whole.
fn rows_of(conn: &Connection, table: &str, name: &str) -> Result<Vec<Row>, String> {
    let mut stmt = conn.prepare(&format!("SELECT * FROM {table} WHERE name = ?1")).map_err(failed)?;
    let columns: Vec<String> = stmt.column_names().into_iter().map(str::to_owned).collect();
    let rows = stmt.query_map([name], |row| columns.iter().enumerate().map(|(at, column)| Ok((column.clone(), row.get(at)?))).collect::<rusqlite::Result<Row>>()).map_err(failed)?;
    rows.collect::<Result<_, _>>().map_err(failed)
}

/// `table`'s rows of the secret `name` made `rows`, and no other.
fn put_rows(conn: &Connection, table: &str, name: &str, rows: &[Row]) -> Result<(), String> {
    conn.execute(&format!("DELETE FROM {table} WHERE name = ?1"), [name]).map_err(failed)?;
    for row in rows {
        let columns: Vec<&str> = row.iter().map(|(column, _)| column.as_str()).collect();
        let places = vec!["?"; row.len()].join(", ");
        conn.execute(&format!("INSERT INTO {table} ({}) VALUES ({places})", columns.join(", ")), rusqlite::params_from_iter(row.iter().map(|(_, value)| value))).map_err(failed)?;
    }
    Ok(())
}

/// What there was of a secret before a write over it (none: it was new), as
/// it was sealed: its row, what was noted of it, whether it was the hub's
/// own, and every earlier version, the one that write let go for want of
/// room among them.
pub(crate) struct Before {
    /// The version the write made.
    written: u64,
    secret: Vec<Row>,
    noted: Vec<Row>,
    hubs: Vec<Row>,
    history: Vec<Row>,
    /// The vault's key then, which the rows locked by it are sealed to.
    vpk: Option<[u8; 32]>,
}

impl Before {
    /// Read in the transaction that writes `written`, before it does.
    pub(super) fn read(conn: &Connection, name: &str, written: u64) -> Result<Before, String> {
        Ok(Before { written, secret: rows_of(conn, "secret", name)?, noted: rows_of(conn, "secret_meta", name)?, hubs: rows_of(conn, "hub_secret", name)?, history: rows_of(conn, "secret_history", name)?, vpk: vpk_of(conn)? })
    }

    pub(crate) fn written(&self) -> u64 {
        self.written
    }

    /// Whether the secret written over was locked by the Vault password: put
    /// back only while the vault's key is the one it is sealed to.
    pub(crate) fn locked(&self) -> bool {
        self.secret.iter().any(row_locked)
    }

    /// Takes in what another write of the same change made over this one's:
    /// undone, both are. One made over something else's is undone alone.
    pub(crate) fn and_then(&mut self, next: Before) {
        if next.secret.first().is_some_and(|row| row.iter().any(|(column, value)| column == "version" && *value == rusqlite::types::Value::Integer(self.written as i64))) {
            self.written = next.written;
        } else {
            *self = next;
        }
    }
}

/// Lets every earlier version of `name` go, with the secret itself.
pub(super) fn forget(conn: &Connection, name: &str) -> Result<(), String> {
    conn.execute("DELETE FROM secret_history WHERE name = ?1", [name]).map(drop).map_err(failed)
}

/// Notes that an agent-made secret was written over by the owner, or by the
/// hub for him. Any other is left as it is.
pub(super) fn note_rewritten(conn: &Connection, name: &str, now: Millis) -> Result<(), String> {
    conn.execute("UPDATE secret_meta SET updated_by_kind = 'owner', updated_by_thread = NULL, updated_at = ?2 WHERE name = ?1 AND origin = 'agent'", params![name, now]).map(drop).map_err(failed)
}

/// Notes a secret the owner kept: his own when new, and written over by him
/// when one was there (`existed`). Who made it never changes.
pub(super) fn note_owners(conn: &Connection, name: &str, existed: bool, now: Millis) -> Result<(), String> {
    if existed {
        return conn.execute("UPDATE secret_meta SET updated_by_kind = 'owner', updated_by_thread = NULL, updated_at = ?2 WHERE name = ?1", params![name, now]).map(drop).map_err(failed);
    }
    forget(conn, name)?;
    conn.execute(
        "UPDATE secret_meta SET origin = 'owner', created_by_thread = NULL, created_by_project = NULL, created_at = ?2, updated_by_kind = NULL, updated_by_thread = NULL, updated_at = NULL WHERE name = ?1",
        params![name, now],
    )
    .map(drop)
    .map_err(failed)
}

/// Who made a kept secret, and who wrote its newest version. Never a value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Author {
    /// An agent made it (`secret.store`); else the owner did.
    pub agent: bool,
    pub created_by_thread: Option<String>,
    /// The project whose agent made it; none for Home's, and where what is
    /// kept is no project's id (`project_unread`).
    pub created_by_project: Option<ProjectId>,
    /// A project is noted, and cannot be read: nobody's, never Home's.
    pub project_unread: bool,
    pub created_at: Option<Millis>,
    /// `agent` or `owner`, once a version was written over the first.
    pub updated_by_kind: Option<String>,
    pub updated_by_thread: Option<String>,
    pub updated_at: Option<Millis>,
}

impl Author {
    /// Whether an agent of `project` (none: of Home) made it.
    pub fn made_by(&self, project: Option<&ProjectId>) -> bool {
        self.agent && !self.project_unread && self.created_by_project.as_ref() == project
    }
}

const SELECT_AUTHOR: &str = "m.origin, m.created_by_thread, m.created_by_project, m.created_at, m.updated_by_kind, m.updated_by_thread, m.updated_at";

fn author_of(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Author> {
    let project: Option<String> = row.get(at + 2)?;
    let created_by_project = project.as_deref().and_then(|id| ProjectId::parse(id).ok());
    Ok(Author {
        agent: row.get::<_, Option<String>>(at)?.as_deref() == Some("agent"),
        created_by_thread: row.get(at + 1)?,
        project_unread: project.is_some() && created_by_project.is_none(),
        created_by_project,
        created_at: row.get(at + 3)?,
        updated_by_kind: row.get(at + 4)?,
        updated_by_thread: row.get(at + 5)?,
        updated_at: row.get(at + 6)?,
    })
}

/// One earlier version, as the owner is told of it. Never its value.
#[derive(Clone, Debug, PartialEq)]
pub struct EarlierVersion {
    pub version: u64,
    pub set_at: Millis,
    pub typed: Typed,
    /// `agent` or `owner`: who wrote it.
    pub by_kind: String,
    pub by_thread: Option<String>,
    pub by_project: Option<String>,
}

/// A secret an agent keeps, checked for its kind already (`crate::vault`).
pub(crate) struct AgentWrite<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub typed: &'a Typed,
    pub thread: &'a ThreadId,
    /// The project it works for; none for Home.
    pub project: Option<&'a ProjectId>,
    /// Who a new one is kept for.
    pub owner: &'a SecretOwner,
    pub replace: bool,
    /// Whether none was kept under the name when the rest of it was settled
    /// (its policy): it is written only while that holds.
    pub new: bool,
    /// The names rows of the record sign in with now, while a Vault password
    /// is on ([`Keys::put_typed_secret_as`]).
    pub infra: Option<&'a HashSet<String>>,
    pub now: Millis,
}

/// What became of an agent's write.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AgentWrote {
    /// Kept, as what is noted of it now, and whether it is a new secret.
    Kept { version: u64, new: bool, typed: Typed },
    Refused(AgentRefused),
}

/// Why an agent's write was not made. Nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentRefused {
    /// A payment card, or one that holds a sign-in: never an agent's.
    NeverAgents,
    /// One is kept under the name, and `replace` was not said.
    Exists,
    /// The owner's, a password manager's or the hub's own.
    NotAgentMade,
    /// Made by the agents of another project, or of Home.
    AnotherScope,
    /// Kept as another kind.
    AnotherKind(SecretKind),
    /// One was kept, or let go, since the write was settled.
    Changed,
    /// [`AGENT_SECRETS_MOST`] are kept.
    Full,
}

/// The sealed value and the version of a row of `secret`.
fn plain_row<'a>(row: &'a Row, name: &str) -> Result<(&'a [u8], u64), String> {
    use rusqlite::types::Value;
    let of = |wanted: &str| row.iter().find(|(column, _)| column == wanted).map(|(_, value)| value);
    match (of("value"), of("version")) {
        (Some(Value::Blob(sealed)), Some(Value::Integer(version))) => Ok((sealed, *version as u64)),
        _ => Err(format!("keys.db: secret `{name}` is not as it is kept")),
    }
}

impl Keys {
    /// Keeps a secret an agent sent: a new one for `owner`, or, with
    /// `replace`, a new version of one an agent of the same project (or of
    /// Home) made, of the same kind, the version before kept. Every check of
    /// what is there is made in the write's own transaction. With a Vault
    /// password on, it is sealed to the vault's key with nothing opened.
    pub(crate) fn store_agent_secret(&self, write: &AgentWrite<'_>) -> Result<AgentWrote, String> {
        let AgentWrite { name, value, typed, thread, project, owner, replace, new, infra, now } = *write;
        if name.trim().is_empty() || value.is_empty() {
            return Err("a secret needs a name and a value".into());
        }
        let refused = |why| Ok(AgentWrote::Refused(why));
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(failed)?;
        // A card, whatever asked for it, and a value the hub would read as a
        // sign-in of its own, or a name it keeps for itself.
        if typed.kind == SecretKind::Card || hub_keeps_in(&tx, name, value)? {
            return refused(AgentRefused::NeverAgents);
        }
        struct There {
            typed: Typed,
            held: Option<i64>,
            source: Option<String>,
            author: Author,
        }
        let there: Option<There> = tx
            .query_row(&format!("SELECT m.kind, m.label, m.meta_json, m.held, m.source_id, {SELECT_AUTHOR} FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1"), [name], |row| {
                Ok(There { typed: Typed::read(row.get(0)?, row.get(1)?, row.get(2)?)?, held: row.get(3)?, source: row.get(4)?, author: author_of(row, 5)? })
            })
            .optional()
            .map_err(failed)?;
        let mut noted = typed.clone();
        if there.is_none() && !new {
            return refused(AgentRefused::Changed);
        }
        match &there {
            None => {
                let made: u32 = tx.query_row("SELECT COUNT(*) FROM secret s JOIN secret_meta m ON m.name = s.name WHERE m.origin = 'agent'", [], |row| row.get(0)).map_err(failed)?;
                if made >= AGENT_SECRETS_MOST {
                    return refused(AgentRefused::Full);
                }
            }
            Some(_) if !replace => return refused(AgentRefused::Exists),
            Some(there) => {
                // Unsaid (`held` never noted) is read as held: an agent's
                // own always says.
                if !there.author.agent || there.held != Some(0) || there.source.as_deref().is_some_and(|source| !source.is_empty()) {
                    return refused(AgentRefused::NotAgentMade);
                }
                if !there.author.made_by(project) {
                    return refused(AgentRefused::AnotherScope);
                }
                if new {
                    return refused(AgentRefused::Changed);
                }
                if there.typed.kind == SecretKind::Card {
                    return refused(AgentRefused::NeverAgents);
                }
                if there.typed.kind != typed.kind {
                    return refused(AgentRefused::AnotherKind(there.typed.kind));
                }
                if noted.label.is_none() {
                    noted.label = there.typed.label.clone();
                }
                archive(&tx, name)?;
            }
        }
        let version = self.write_version(&tx, name, value, &noted, infra, now)?;
        if new {
            forget(&tx, name)?;
            tx.execute(
                "UPDATE secret_meta SET owner = ?2, origin = 'agent', created_by_thread = ?3, created_by_project = ?4, created_at = ?5, updated_by_kind = NULL, updated_by_thread = NULL, updated_at = NULL WHERE name = ?1",
                params![name, owner.text(), thread.as_str(), project.map(ProjectId::as_str), now],
            )
            .map_err(failed)?;
        } else {
            tx.execute("UPDATE secret_meta SET updated_by_kind = 'agent', updated_by_thread = ?2, updated_at = ?3 WHERE name = ?1", params![name, thread.as_str(), now]).map_err(failed)?;
        }
        tx.commit().map_err(failed)?;
        drop(conn);
        self.secret_changed(name);
        Ok(AgentWrote::Kept { version, new, typed: noted })
    }

    /// Writes the next version of `name` with what is noted of it, inside a
    /// transaction, its earlier versions locked with it where it is. Its
    /// version.
    fn write_version(&self, tx: &Connection, name: &str, value: &str, typed: &Typed, infra: Option<&HashSet<String>>, now: Millis) -> Result<u64, String> {
        let version = Self::next_version(tx, name)?;
        let (sealed, locked) = self.sealed_for_vault(tx, name, version, value, infra)?;
        tx.execute(
            "INSERT INTO secret (name, value, version, set_at, vault_sealed) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(name) DO UPDATE SET value = excluded.value, version = excluded.version, set_at = excluded.set_at, vault_sealed = excluded.vault_sealed",
            params![name, sealed, version as i64, now, i64::from(locked)],
        )
        .map_err(failed)?;
        Self::note_version(tx, name, version)?;
        Self::note_held(tx, name, value)?;
        Self::note_typed(tx, name, typed)?;
        self.history_follows(tx, name)?;
        Ok(version)
    }

    /// Puts an earlier version of `name` back as its newest, the one there
    /// is kept beside the others, in one write: its version now and what is
    /// noted of it. None when that version is not kept. `vsk`: the vault's
    /// key, needed for one the Vault password locks. One the vault had before
    /// (changed while this waited) opens nothing, and is told as locked, as
    /// [`Keys::open_vault_secret`] tells it. `infra`: as
    /// [`Keys::put_typed_secret_as`]'s.
    pub(crate) fn restore_secret_version(&self, name: &str, version: u64, vsk: Option<&VaultSecretKey>, infra: Option<&HashSet<String>>, now: Millis) -> Result<Option<(u64, Typed)>, String> {
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(failed)?;
        let row = tx
            .query_row(
                "SELECT h.value, h.vault_sealed, h.kind, h.label, h.meta_json FROM secret_history h JOIN secret s ON s.name = h.name WHERE h.name = ?1 AND h.version = ?2",
                params![name, version as i64],
                |row| Ok((sealed_of(row.get_ref(0)?, &format!("secret `{name}`, version {version}")), row.get::<_, i64>(1)? != 0, Typed::read(row.get(2)?, row.get(3)?, row.get(4)?)?)),
            )
            .optional()
            .map_err(failed)?;
        let Some((sealed, locked, typed)) = row else { return Ok(None) };
        let vsk = match (locked, vsk) {
            (false, _) => None,
            (true, Some(vsk)) if vpk_of(&tx)? == Some(vsk.public()) => Some(vsk),
            (true, _) => return Err(super::vault_lock::vault_locked_err(name)),
        };
        let value = self.opened(&sealed.map_err(|err| format!("keys.db: {err}"))?, name, version, vsk)?;
        archive(&tx, name)?;
        let next = self.write_version(&tx, name, &value, &typed, infra, now)?;
        note_rewritten(&tx, name, now)?;
        tx.commit().map_err(failed)?;
        drop(conn);
        self.secret_changed(name);
        Ok(Some((next, typed)))
    }

    /// Undoes a write a refused change made over `name`, in one write of its
    /// own: the value, what was noted of it (who wrote it and when among it)
    /// and every earlier version are as they were before it, and what it
    /// wrote is kept nowhere (it was never the owner's word). Only while that
    /// write is still the newest: one made since stands, and false is
    /// answered, the refused value let go from among its earlier versions.
    ///
    /// A value the Vault password locks goes back at its own version, which
    /// its seal is bound to. Any other goes back as a newer version, as every
    /// change of one is ([`Keys::put_secret`]): what took the refused one up
    /// takes only a newer. The address pill-router's key was given for goes
    /// with it. One that does not open is as it was, too, and still does not.
    ///
    /// A locked one is refused ([`LOCK_CHANGED`]) where the vault has another
    /// key by now, or none: whoever may have written over one holds
    /// [`Keys::vault_rekey`] from before the write until it is settled.
    pub(crate) fn undo_write(&self, name: &str, before: &Before) -> Result<bool, String> {
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(failed)?;
        let now: Option<i64> = tx.query_row("SELECT version FROM secret WHERE name = ?1", [name], |row| row.get(0)).optional().map_err(failed)?;
        if now != Some(before.written as i64) {
            tx.execute("DELETE FROM secret_history WHERE name = ?1 AND version = ?2", params![name, before.written as i64]).map_err(failed)?;
            tx.commit().map_err(failed)?;
            return Ok(false);
        }
        // The password turned off, or on anew, in between: what was sealed
        // to a key that is gone opens no more, so it is not put back.
        let vpk = vpk_of(&tx)?;
        let gone = |row: &Row| row_locked(row) && vpk != before.vpk;
        if before.secret.iter().any(gone) {
            return Err(LOCK_CHANGED.into());
        }
        // An earlier version sealed to a key that is gone is kept as it was
        // sealed anew since ([`Keys::rekey_history`]), never as it was.
        let version_of = |row: &Row| row.iter().find(|(column, _)| column == "version").map(|(_, value)| value.clone());
        let since = rows_of(&tx, "secret_history", name)?;
        let history: Vec<Row> = before.history.iter().filter_map(|row| if gone(row) { since.iter().find(|now| version_of(now) == version_of(row)).cloned() } else { Some(row.clone()) }).collect();
        // Read before it is written over: whether it is locked now says
        // whether what goes back is.
        let open = !before.locked();
        // None was kept before it: what was written of it is let go whole.
        if before.secret.is_empty() {
            super::let_go::note_refused(&tx, name)?;
        }
        put_rows(&tx, "hub_secret", name, &before.hubs)?;
        let value = match before.secret.first() {
            Some(row) if open => {
                let (sealed, version) = plain_row(row, name)?;
                match self.opened(sealed, name, version, None) {
                    Ok(value) => {
                        let next = Self::next_version(&tx, name)?;
                        Some((version, next, self.sealed_for_vault(&tx, name, next, &value, None)?))
                    }
                    Err(_) => None,
                }
            }
            _ => None,
        };
        put_rows(&tx, "secret", name, &before.secret)?;
        put_rows(&tx, "secret_meta", name, &before.noted)?;
        if let Some((was, next, (sealed, locked))) = value {
            tx.execute("UPDATE secret SET value = ?2, version = ?3, vault_sealed = ?4 WHERE name = ?1", params![name, sealed, next as i64, i64::from(locked)]).map_err(failed)?;
            Self::note_version(&tx, name, next)?;
            // What was noted of that version alone is this one's now.
            tx.execute("UPDATE secret_meta SET bound_version = ?3 WHERE name = ?1 AND bound_version = ?2", params![name, was as i64, next as i64]).map_err(failed)?;
        }
        put_rows(&tx, "secret_history", name, &history)?;
        self.history_follows(&tx, name)?;
        tx.commit().map_err(failed)?;
        drop(conn);
        self.secret_changed(name);
        Ok(true)
    }

    /// Who made the secret kept under `name`. None when none is kept.
    pub fn secret_author(&self, name: &str) -> Option<Author> {
        self.conn().query_row(&format!("SELECT {SELECT_AUTHOR} FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1"), [name], |row| author_of(row, 0)).optional().ok().flatten()
    }

    /// Whether an agent made the secret kept under `name`: false for one
    /// the owner made and for none, and why where the file cannot be read,
    /// which each caller settles by what hangs on it.
    pub(crate) fn agent_made(&self, name: &str) -> Result<bool, String> {
        self.conn()
            .query_row("SELECT m.origin = 'agent' FROM secret s JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1", [name], |row| row.get::<_, Option<bool>>(0))
            .optional()
            .map(|found| found.flatten().unwrap_or(false))
            .map_err(failed)
    }

    /// Who made each kept secret noted as made by someone, by name.
    pub fn secret_authors(&self) -> HashMap<String, Author> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare(&format!("SELECT m.name, {SELECT_AUTHOR} FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.origin IS NOT NULL")) else { return HashMap::new() };
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, author_of(row, 1)?)));
        rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// The earlier versions kept of `name`, newest first. Never a value.
    pub fn secret_history(&self, name: &str) -> Result<Vec<EarlierVersion>, String> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT h.version, h.set_at, h.kind, h.label, h.meta_json, h.by_kind, h.by_thread, h.by_project FROM secret_history h JOIN secret s ON s.name = h.name WHERE h.name = ?1 ORDER BY h.version DESC")
            .map_err(failed)?;
        let rows = stmt
            .query_map([name], |row| {
                Ok(EarlierVersion {
                    version: row.get::<_, i64>(0)? as u64,
                    set_at: row.get(1)?,
                    typed: Typed::read(row.get(2)?, row.get(3)?, row.get(4)?)?,
                    by_kind: row.get(5)?,
                    by_thread: row.get(6)?,
                    by_project: row.get(7)?,
                })
            })
            .map_err(failed)?;
        rows.collect::<Result<_, _>>().map_err(failed)
    }

    /// How many earlier versions are kept of each secret that has any.
    pub fn secret_history_counts(&self) -> HashMap<String, u32> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare("SELECT name, COUNT(*) FROM secret_history GROUP BY name") else { return HashMap::new() };
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?)));
        rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Says whose a kept secret is. False when none is kept, or it is that
    /// already.
    pub(crate) fn set_secret_owner(&self, name: &str, owner: &SecretOwner) -> Result<bool, String> {
        let changed = self
            .conn_to_write()?
            .execute(
                "INSERT INTO secret_meta (name, owner) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM secret WHERE name = ?1) \
                 ON CONFLICT(name) DO UPDATE SET owner = excluded.owner WHERE secret_meta.owner IS NOT excluded.owner",
                params![name, owner.text()],
            )
            .map_err(failed)?;
        if changed > 0 {
            // What runs with it may reach it no more: told at once.
            self.secret_changed(name);
        }
        Ok(changed > 0)
    }

    /// Locks every earlier version, not locked yet, of an item the Vault
    /// password locks (of `name` alone, when given): sealed to `vpk` at its
    /// own version, in the transaction that locks the item. How many.
    pub(super) fn lock_history(&self, tx: &Connection, vpk: &[u8; 32], name: Option<&str>) -> Result<u32, String> {
        let mut count = 0;
        for (name, version, sealed) in sealed_versions(tx, "JOIN secret s ON s.name = h.name WHERE h.vault_sealed = 0 AND s.vault_sealed = 1 AND (?1 IS NULL OR h.name = ?1)", name)? {
            let value = self.opened(&sealed.map_err(|err| format!("keys.db: {err}"))?, &name, version, None)?;
            let inner = seal_item(vpk, value.as_bytes(), &name, version)?;
            self.reseal_version(tx, &name, version, &inner, true)?;
            count += 1;
        }
        Ok(count)
    }

    /// The earlier versions of `name` follow it, right after it was written:
    /// one kept outside the lock until then, and locked by that write, has
    /// just left the version before among them as it was.
    pub(super) fn history_follows(&self, tx: &Connection, name: &str) -> Result<(), String> {
        let Some(vpk) = vpk_of(tx)? else { return Ok(()) };
        if self.lock_history(tx, &vpk, Some(name))? > 0 {
            backups_behind(tx)?;
        }
        Ok(())
    }

    /// Every locked earlier version sealed anew in the transaction that lets
    /// the vault's key go (`vsk`, which opens them): to `next`, the vault's
    /// new key, or with none, the Vault password turned off, under the master
    /// key alone. One sealed to another vault's key (a hub from before they
    /// were kept turned that password off, and this one on) is let go: `vsk`
    /// is the only key there is, so nothing opens it, and it never keeps the
    /// password from being changed or turned off.
    pub(super) fn rekey_history(&self, tx: &Connection, vsk: &VaultSecretKey, next: Option<&[u8; 32]>) -> Result<(), String> {
        for (name, version, sealed) in sealed_versions(tx, "WHERE h.vault_sealed = 1 AND ?1 IS NULL", None)? {
            let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
            let said = |err: String| format!("keys.db: secret `{name}`, version {version}: {err}");
            let inner = zeroize::Zeroizing::new(self.kek.open(&sealed, &seal::secret_aad(&name, version)).map_err(said)?);
            let Ok(plain) = open_item(vsk, &inner, &name, version) else {
                eprintln!("pill-hub: version {version} of `{name}` was sealed to a Vault password that is gone, and was let go");
                tx.execute("DELETE FROM secret_history WHERE name = ?1 AND version = ?2", params![name, version as i64]).map_err(failed)?;
                continue;
            };
            match next {
                Some(vpk) => self.reseal_version(tx, &name, version, &seal_item(vpk, &plain, &name, version)?, true)?,
                None => self.reseal_version(tx, &name, version, &plain, false)?,
            }
        }
        Ok(())
    }

    fn reseal_version(&self, tx: &Connection, name: &str, version: u64, inner: &[u8], locked: bool) -> Result<(), String> {
        let outer = self.kek.seal(inner, &seal::secret_aad(name, version))?;
        let changed = tx
            .execute("UPDATE secret_history SET value = ?1, vault_sealed = ?2 WHERE name = ?3 AND version = ?4", params![outer, i64::from(locked), name, version as i64])
            .map_err(failed)?;
        if changed != 1 {
            return Err(format!("keys.db: secret `{name}`, version {version}, changed while it was sealed again"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::vault_lock::{LockRow, Proof};
    use super::*;
    use crate::vault_unlock::TypedIn;

    const PASSWORD: &str = "correct horse battery";

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-authored-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opened(dir: &std::path::Path) -> Result<Keys, String> {
        Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::from_hex(&"01".repeat(32)).unwrap())
    }

    fn thread() -> ThreadId {
        ThreadId::parse("thr_01JD0000000000000000000001").unwrap()
    }

    fn project(n: u8) -> ProjectId {
        ProjectId::parse(&format!("prj_01JD000000000000000000000{n}")).unwrap()
    }

    fn typed(kind: SecretKind) -> Typed {
        Typed { kind, ..Typed::default() }
    }

    fn write(keys: &Keys, name: &str, value: &str, kind: SecretKind, of: Option<&ProjectId>, replace: bool) -> AgentWrote {
        keys.store_agent_secret(&AgentWrite { name, value, typed: &typed(kind), thread: &thread(), project: of, owner: &SecretOwner::Home, replace, new: !keys.secret_kept(name), infra: None, now: 5 }).unwrap()
    }

    fn versions(keys: &Keys, name: &str) -> Vec<u64> {
        keys.secret_history(name).unwrap().into_iter().map(|at| at.version).collect()
    }

    fn sealed(keys: &Keys, name: &str) -> Vec<(i64, bool, Vec<u8>)> {
        let conn = keys.file();
        let mut stmt = conn.prepare("SELECT version, vault_sealed, value FROM secret_history WHERE name = ?1 ORDER BY version").unwrap();
        let rows = stmt.query_map([name], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? != 0, row.get(2)?))).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    /// Every write is settled inside its own transaction, by what is there:
    /// an agent's own scope's alone, of the same kind, and nothing changed
    /// by one refused.
    #[test]
    fn an_agents_write_is_settled_by_what_is_there() {
        let keys = opened(&scratch("settled")).unwrap();
        let (a, b) = (project(1), project(2));
        let kept = write(&keys, "A", "one-value", SecretKind::ApiKey, Some(&a), false);
        assert_eq!(kept, AgentWrote::Kept { version: 1, new: true, typed: typed(SecretKind::ApiKey) });
        let refused = |wrote: AgentWrote, why: AgentRefused| assert_eq!(wrote, AgentWrote::Refused(why));
        refused(write(&keys, "A", "two-value", SecretKind::ApiKey, Some(&a), false), AgentRefused::Exists);
        refused(write(&keys, "A", "two-value", SecretKind::ApiKey, Some(&b), true), AgentRefused::AnotherScope);
        refused(write(&keys, "A", "two-value", SecretKind::ApiKey, None, true), AgentRefused::AnotherScope);
        refused(write(&keys, "A", "two-value", SecretKind::Generic, Some(&a), true), AgentRefused::AnotherKind(SecretKind::ApiKey));
        refused(write(&keys, "A", "{}", SecretKind::Card, Some(&a), true), AgentRefused::NeverAgents);
        refused(write(&keys, "NEW", "{}", SecretKind::Card, Some(&a), false), AgentRefused::NeverAgents);
        refused(write(&keys, "dictation:x", "v-123456", SecretKind::ApiKey, None, false), AgentRefused::NeverAgents);
        // The owner's, a plain one of before, a synced one, the hub's own.
        keys.put_typed_secret("OWNERS", "owners", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        keys.put_secret("LEGACY", "legacy", 1).unwrap();
        keys.put_hub_secret("bot-key", "hubs", 1).unwrap();
        let prov = super::super::synced::Provenance { source_id: "vs_a".into(), external_id: "e".into(), ..Default::default() };
        keys.put_synced_secret("pw/x", "synced", 1, &typed(SecretKind::ApiKey), &prov).unwrap();
        for name in ["OWNERS", "LEGACY", "pw/x"] {
            refused(write(&keys, name, "two-value", SecretKind::ApiKey, None, true), AgentRefused::NotAgentMade);
        }
        refused(write(&keys, "bot-key", "two-value", SecretKind::ApiKey, None, true), AgentRefused::NeverAgents);
        // Even one marked as an agent's, once a source syncs it or it holds
        // a sign-in.
        for (name, set) in [("S", "source_id = 'vs_a'"), ("H", "held = 1"), ("U", "held = NULL")] {
            write(&keys, name, "one-value", SecretKind::ApiKey, None, false);
            keys.file().execute(&format!("UPDATE secret_meta SET {set} WHERE name = ?1"), [name]).unwrap();
            refused(write(&keys, name, "two-value", SecretKind::ApiKey, None, true), AgentRefused::NotAgentMade);
        }
        // Nothing refused was written, nor kept as an earlier version.
        assert_eq!(keys.try_secret_raw("A").unwrap().unwrap(), ("one-value".to_owned(), 1));
        assert!(keys.secret_history_counts().is_empty() && keys.secret_typed("NEW").is_none());
        // The owner's have no history: only an agent's do.
        keys.put_typed_secret("OWNERS", "owners-again", 2, None, &typed(SecretKind::ApiKey), false).unwrap();
        assert!(versions(&keys, "OWNERS").is_empty());
        let author = keys.secret_author("OWNERS").unwrap();
        assert!(!author.agent && author.updated_by_kind.as_deref() == Some("owner"));
    }

    /// Every way a kept one is written over keeps the version before, and
    /// each opens under its own name and version alone.
    #[test]
    fn every_write_over_an_agents_keeps_the_version_before() {
        let dir = scratch("history");
        let keys = opened(&dir).unwrap();
        write(&keys, "A", "v1-value", SecretKind::ApiKey, None, false);
        write(&keys, "A", "v2-value", SecretKind::ApiKey, None, true);
        keys.put_secret("A", "v3-value", 6).unwrap();
        keys.put_typed_secret("A", "v4-value", 7, Some(&SecretOwner::Workspace), &typed(SecretKind::Generic), false).unwrap();
        assert_eq!(keys.put_secret_if("A", "v5-value", 4, 8).unwrap(), Some(5));
        assert_eq!(keys.put_secret_if("A", "never", 4, 8).unwrap(), None);
        assert_eq!(versions(&keys, "A"), [4, 3, 2, 1]);
        assert_eq!(keys.secret_owner("A"), Some(SecretOwner::Home), "it keeps the owner it had");
        let by: Vec<String> = keys.secret_history("A").unwrap().into_iter().map(|at| at.by_kind).collect();
        assert_eq!(by, ["owner", "owner", "agent", "agent"]);
        // Put back, by its own version; one not there is not.
        assert_eq!(keys.restore_secret_version("A", 2, None, None, 9).unwrap().unwrap().0, 6);
        assert_eq!(keys.try_secret_raw("A").unwrap().unwrap(), ("v2-value".to_owned(), 6));
        assert_eq!(keys.secret_typed("A").unwrap().kind, SecretKind::ApiKey);
        assert!(keys.restore_secret_version("A", 9, None, None, 9).unwrap().is_none() && keys.restore_secret_version("B", 1, None, None, 9).unwrap().is_none());
        // A row moved to another version does not open, and stops the start.
        drop(keys);
        let raw = Connection::open(dir.join("keys.db")).unwrap();
        raw.execute("UPDATE secret_history SET value = (SELECT value FROM secret_history WHERE name = 'A' AND version = 1) WHERE name = 'A' AND version = 3", []).unwrap();
        let why = opened(&dir).map(drop).unwrap_err();
        assert!(why.contains("version 3") && !why.contains("v1-value") && !why.contains("v3-value"), "{why}");
        raw.execute("DELETE FROM secret_history WHERE version = 3", []).unwrap();
        let keys = opened(&dir).unwrap();
        // It goes with its secret, however that is let go.
        let (_, version) = keys.try_secret_raw("A").unwrap().unwrap();
        assert!(!keys.drop_secret_if("A", version - 1).unwrap() && !versions(&keys, "A").is_empty());
        assert!(keys.drop_secret_if("A", version).unwrap());
        assert!(keys.secret_history_counts().is_empty());
        write(&keys, "A", "again-1", SecretKind::ApiKey, None, false);
        write(&keys, "A", "again-2", SecretKind::ApiKey, None, true);
        assert!(keys.drop_secret("A").unwrap() && keys.secret_history_counts().is_empty());
    }

    /// The bytes of `needle` anywhere in the store's files.
    fn on_disk(dir: &std::path::Path, needle: &[u8]) -> bool {
        ["keys.db", "keys.db-wal"].iter().any(|file| std::fs::read(dir.join(file)).is_ok_and(|bytes| bytes.windows(needle.len()).any(|part| part == needle)))
    }

    fn locked_with(keys: &Keys) -> (LockRow, VaultSecretKey) {
        let (row, vsk, _) = LockRow::make(PASSWORD, 10).unwrap();
        keys.vault_lock_enable(&row, &Default::default(), TypedIn::App).unwrap();
        (keys.vault_lock_row().unwrap().unwrap(), vsk)
    }

    /// A refused change leaves everything as it was, with all the earlier
    /// versions there may be: the value, who wrote it and when, and each
    /// earlier version as it was sealed, the oldest among them.
    #[test]
    fn a_refused_change_is_undone_whole() {
        for locks in [false, true] {
            let keys = opened(&scratch(if locks { "undone-locked" } else { "undone" })).unwrap();
            for n in 0..=SECRET_HISTORY_MOST {
                write(&keys, "A", &format!("value-{n:02}"), SecretKind::ApiKey, None, n > 0);
            }
            let vsk = locks.then(|| locked_with(&keys).1);
            let value = |keys: &Keys| match &vsk {
                Some(vsk) => keys.open_vault_secret("A", vsk).unwrap().map(|(value, version)| (value.to_string(), version)).unwrap(),
                None => keys.try_secret_raw("A").unwrap().unwrap(),
            };
            let last = u64::from(SECRET_HISTORY_MOST) + 1;
            assert_eq!(value(&keys), ("value-20".to_owned(), last));
            let (author, typed_was, history, set_at) = (keys.secret_author("A"), keys.secret_typed("A"), sealed(&keys, "A"), keys.secret_set_at("A"));
            assert_eq!(history.len() as u32, SECRET_HISTORY_MOST);
            // Twice, as an ask answered again is.
            for n in 1..=2 {
                let before = keys.put_typed_secret_over("A", "refused", 90, None, &typed(SecretKind::Generic), false, None).unwrap().unwrap();
                assert_eq!(keys.secret_author("A").unwrap().updated_by_kind.as_deref(), Some("owner"));
                assert_eq!(versions(&keys, "A").last(), Some(&2), "the oldest made room");
                assert!(keys.undo_write("A", &before).unwrap());
                // A locked one at its own version, any other at a newer.
                assert_eq!(value(&keys), ("value-20".to_owned(), if locks { last } else { last + 2 * n }));
                assert_eq!((keys.secret_author("A"), keys.secret_typed("A"), sealed(&keys, "A"), keys.secret_set_at("A")), (author.clone(), typed_was.clone(), history.clone(), set_at));
                assert_eq!(keys.vault_sealed("A"), locks);
            }
            // The next is newer than any before, the refused ones among them.
            let AgentWrote::Kept { version, .. } = write(&keys, "A", "value-next", SecretKind::ApiKey, None, true) else { panic!("refused") };
            assert_eq!(version, last + if locks { 3 } else { 5 });
            // One new is gone again, whole.
            let before = keys.put_typed_secret_over("NEW", "refused", 90, Some(&SecretOwner::Home), &typed(SecretKind::ApiKey), true, None).unwrap().unwrap();
            assert!(keys.undo_write("NEW", &before).unwrap() && !keys.secret_kept("NEW") && keys.secret_author("NEW").is_none());
        }
    }

    /// A key the hub kept for itself over the owner's own, twice in one
    /// change, is undone to the owner's own, no longer marked the hub's.
    #[test]
    fn a_key_kept_over_the_owners_own_is_his_again() {
        let keys = opened(&scratch("undone-hubs")).unwrap();
        keys.put_typed_secret("K", "owners", 1, Some(&SecretOwner::Workspace), &Typed { label: Some("Mine".into()), ..typed(SecretKind::ApiKey) }, false).unwrap();
        let (author, noted) = (keys.secret_author("K"), keys.secret_typed("K"));
        let mut before = keys.put_hub_secret_over("K", "pasted-1", 2).unwrap();
        before.and_then(keys.put_hub_secret_over("K", "pasted-2", 3).unwrap());
        assert!(keys.hub_owns("K") && before.written() == 3);
        assert!(keys.undo_write("K", &before).unwrap());
        assert_eq!(keys.try_secret_raw("K").unwrap().unwrap(), ("owners".to_owned(), 4));
        assert!(!keys.hub_owns("K"));
        assert_eq!((keys.secret_author("K"), keys.secret_typed("K"), keys.secret_owner("K")), (author, noted, Some(SecretOwner::Workspace)));
        // Another's in between stands under the second alone.
        let mut before = keys.put_secret_over("K", "pasted-3", 5).unwrap();
        keys.put_secret("K", "another", 6).unwrap();
        before.and_then(keys.put_secret_over("K", "pasted-4", 7).unwrap());
        assert!(keys.undo_write("K", &before).unwrap());
        assert_eq!(keys.try_secret_raw("K").unwrap().unwrap().0, "another");
        // One new, let go whole.
        let before = keys.put_hub_secret_over("NEW", "pasted", 8).unwrap();
        assert!(keys.undo_write("NEW", &before).unwrap() && !keys.secret_kept("NEW") && !keys.hub_owns("NEW"));
    }

    /// A version written since the refused one stands, whoever's it is, and
    /// the refused value is in neither the secret nor its history.
    #[test]
    fn undoing_a_change_never_writes_over_a_newer_one() {
        for locks in [false, true] {
            let keys = opened(&scratch(if locks { "since-locked" } else { "since" })).unwrap();
            write(&keys, "A", "v1-value", SecretKind::ApiKey, None, false);
            let vsk = locks.then(|| locked_with(&keys).1);
            let before = keys.put_typed_secret_over("A", "refused", 6, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
            let AgentWrote::Kept { version: 3, .. } = write(&keys, "A", "rotated", SecretKind::ApiKey, None, true) else { panic!("refused") };
            assert_eq!(versions(&keys, "A"), [2, 1]);
            assert!(!keys.undo_write("A", &before).unwrap());
            let now = match &vsk {
                Some(vsk) => keys.open_vault_secret("A", vsk).unwrap().unwrap().0.to_string(),
                None => keys.try_secret_raw("A").unwrap().unwrap().0,
            };
            assert_eq!((now.as_str(), versions(&keys, "A")), ("rotated", vec![1]));
            assert_eq!(keys.secret_author("A").unwrap().updated_by_kind.as_deref(), Some("agent"));
            // Let go since: it stays gone.
            let before = keys.put_typed_secret_over("A", "refused", 6, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
            assert!(keys.drop_secret("A").unwrap());
            assert!(!keys.undo_write("A", &before).unwrap() && !keys.secret_kept("A"));
        }
    }

    /// The Vault password turned on in between locks what is put back; off,
    /// what was sealed to its key opens no more, and nothing is changed.
    #[test]
    fn what_is_put_back_is_locked_as_the_vault_is_now() {
        let keys = opened(&scratch("undone-lock-on")).unwrap();
        write(&keys, "A", "v1-value", SecretKind::ApiKey, None, false);
        write(&keys, "A", "v2-value", SecretKind::ApiKey, None, true);
        let before = keys.put_typed_secret_over("A", "refused", 6, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        let (row, vsk) = locked_with(&keys);
        assert!(keys.undo_write("A", &before).unwrap());
        assert!(keys.vault_sealed("A") && sealed(&keys, "A").iter().all(|(_, locked, _)| *locked));
        assert_eq!((keys.open_vault_secret("A", &vsk).unwrap().unwrap().0.as_str(), versions(&keys, "A")), ("v2-value", vec![1]));

        let before = keys.put_typed_secret_over("A", "refused", 7, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        keys.vault_lock_disable(&row, &vsk, 30).unwrap();
        assert_eq!(keys.undo_write("A", &before).unwrap_err(), LOCK_CHANGED);
        assert!(keys.secret_kept("A") && keys.secret_history("A").is_ok());
    }

    /// A hub from before earlier versions were kept turns the password off,
    /// or on anew, and leaves them sealed to a key that is gone: the next
    /// password still goes on, and off again.
    #[test]
    fn versions_an_older_hub_left_locked_never_keep_the_password_on() {
        let dir = scratch("older-hub");
        let keys = opened(&dir).unwrap();
        for n in 0..3 {
            write(&keys, "A", &format!("v{n}-value"), SecretKind::ApiKey, None, n > 0);
        }
        let open = rows_of(&keys.file(), "secret_history", "A").unwrap();
        let (row, vsk) = locked_with(&keys);
        let stale = rows_of(&keys.file(), "secret_history", "A").unwrap();
        keys.vault_lock_disable(&row, &vsk, 20).unwrap();
        // Off, by the older hub.
        put_rows(&keys.file(), "secret_history", "A", &stale).unwrap();
        let (row, vsk) = locked_with(&keys);
        assert!(versions(&keys, "A").is_empty(), "nothing opens them");
        // Off and on anew, by the older hub, with this one's come back since.
        put_rows(&keys.file(), "secret_history", "A", &stale).unwrap();
        keys.vault_lock_disable(&row, &vsk, 30).unwrap();
        assert!(!keys.vault_lock_on() && versions(&keys, "A").is_empty());
        assert_eq!(keys.try_secret_raw("A").unwrap().unwrap().0, "v2-value");

        // On, by the older hub, which locks the secret alone: the hub's next
        // look locks its earlier versions, and leaves no plainer copy.
        let (row, vsk) = locked_with(&keys);
        put_rows(&keys.file(), "secret_history", "A", &open).unwrap();
        let blobs: Vec<Vec<u8>> = sealed(&keys, "A").into_iter().map(|(_, _, value)| value).collect();
        assert!(blobs.iter().all(|blob| on_disk(&dir, blob)), "the premise");
        assert_eq!(keys.vault_lock_strays(&Default::default(), 40).unwrap(), 0);
        assert!(sealed(&keys, "A").iter().all(|(_, locked, _)| *locked));
        assert!(!blobs.iter().any(|blob| on_disk(&dir, blob)), "what they were sealed as is still in the file");
        keys.vault_lock_disable(&row, &vsk, 50).unwrap();
        assert_eq!(keys.restore_secret_version("A", 1, None, None, 60).unwrap().unwrap().0, 4);
        assert_eq!(keys.try_secret_raw("A").unwrap().unwrap().0, "v0-value");
    }

    /// A project noted that cannot be read is nobody's: never Home's.
    #[test]
    fn a_secret_whose_project_cannot_be_read_is_nobodys() {
        let keys = opened(&scratch("unread")).unwrap();
        let a = project(1);
        for kept in ["", "not-a-project", "prj_", "PRJ_01JD0000000000000000000001"] {
            let name = format!("S{}", kept.len());
            write(&keys, &name, "one-value", SecretKind::ApiKey, Some(&a), false);
            keys.file().execute("UPDATE secret_meta SET created_by_project = ?2 WHERE name = ?1", [&name, kept]).unwrap();
            for of in [None, Some(&a)] {
                assert_eq!(write(&keys, &name, "two-value", SecretKind::ApiKey, of, true), AgentWrote::Refused(AgentRefused::AnotherScope), "{kept:?}");
                assert!(!keys.secret_author(&name).unwrap().made_by(of) && !keys.secret_authors()[&name].made_by(of), "{kept:?}");
            }
            assert_eq!(keys.try_secret_raw(&name).unwrap().unwrap().0, "one-value");
        }
        // Home's own is.
        write(&keys, "H", "one-value", SecretKind::ApiKey, None, false);
        assert!(keys.secret_author("H").unwrap().made_by(None) && !keys.secret_author("H").unwrap().made_by(Some(&a)));
    }

    /// Settled for one that is new, or for one there, a write is made only
    /// while that is so; and a file that cannot be read says so.
    #[test]
    fn a_write_settled_before_another_is_not_made() {
        let keys = opened(&scratch("changed")).unwrap();
        let of = |name: &'static str, new: bool| keys.store_agent_secret(&AgentWrite { name, value: "a-value", typed: &typed(SecretKind::ApiKey), thread: &thread(), project: None, owner: &SecretOwner::Home, replace: true, new, infra: None, now: 5 }).unwrap();
        assert_eq!(of("A", false), AgentWrote::Refused(AgentRefused::Changed));
        assert!(!keys.secret_kept("A") && matches!(of("A", true), AgentWrote::Kept { version: 1, .. }));
        assert_eq!(of("A", true), AgentWrote::Refused(AgentRefused::Changed));
        assert_eq!((keys.agent_made("A"), keys.agent_made("B")), (Ok(true), Ok(false)));
        keys.file().execute_batch("ALTER TABLE secret_meta RENAME TO gone").unwrap();
        assert!(keys.agent_made("A").is_err());
    }

    /// The Vault password locks every earlier version with its secret, in
    /// one write, and brings each back; what is written meanwhile is sealed
    /// to the vault's key with nothing opened.
    #[test]
    fn the_history_is_locked_and_unlocked_with_its_secret() {
        let dir = scratch("locked");
        let keys = opened(&dir).unwrap();
        for (n, value) in ["v1-value", "v2-value", "v3-value"].into_iter().enumerate() {
            write(&keys, "A", value, SecretKind::ApiKey, None, n > 0);
            write(&keys, "INFRA", value, SecretKind::ApiKey, None, n > 0);
        }
        let (row, vsk, _) = LockRow::make(PASSWORD, 10).unwrap();
        let locked = keys.vault_lock_enable(&row, &["INFRA".to_owned()].into(), TypedIn::App).unwrap();
        assert_eq!((locked.migrated, locked.exempt), (1, 1));
        assert!(sealed(&keys, "A").iter().all(|(_, locked, _)| *locked));
        assert!(sealed(&keys, "INFRA").iter().all(|(_, locked, _)| !*locked), "what the hub signs in with stays read, and so does its history");
        // Rotated, and a new one made, while it is locked.
        write(&keys, "A", "v4-value", SecretKind::ApiKey, None, true);
        write(&keys, "B", "b1-value", SecretKind::ApiKey, None, false);
        write(&keys, "B", "b2-value", SecretKind::ApiKey, None, true);
        assert_eq!(sealed(&keys, "A").iter().map(|(version, locked, _)| (*version, *locked)).collect::<Vec<_>>(), [(1, true), (2, true), (3, true)]);
        assert!(keys.vault_sealed("A") && keys.vault_sealed("B") && sealed(&keys, "B")[0].1);
        // Under the master key alone, each is still the vault's own seal.
        let kek = Kek::from_hex(&"01".repeat(32)).unwrap();
        for (version, _, value) in sealed(&keys, "A") {
            let inner = kek.open(&value, &seal::secret_aad("A", version as u64)).unwrap();
            assert!(inner.starts_with(super::super::vault_lock::VAULT_MAGIC));
            assert!(open_item(&vsk, &inner, "A", version as u64 + 1).is_err() && open_item(&vsk, &inner, "B", version as u64).is_err());
        }
        assert!(super::super::vault_lock::is_vault_locked_err(&keys.restore_secret_version("A", 1, None, None, 20).unwrap_err()));
        assert_eq!(keys.restore_secret_version("A", 1, Some(&vsk), None, 20).unwrap().unwrap().0, 5);
        assert!(keys.vault_sealed("A"), "put back locked");
        // It holds across a restart, and all comes back with the password.
        drop(keys);
        let keys = opened(&dir).unwrap();
        let kept = keys.vault_lock_row().unwrap().unwrap();
        let vsk = kept.open(&Proof::Password(zeroize::Zeroizing::new(PASSWORD.to_owned()))).unwrap();
        keys.vault_lock_disable(&kept, &vsk, 30).unwrap();
        assert!(sealed(&keys, "A").iter().chain(&sealed(&keys, "B")).all(|(_, locked, _)| !*locked));
        for (version, value) in [(2, "v2-value"), (4, "v4-value")] {
            keys.restore_secret_version("A", version, None, None, 40).unwrap().unwrap();
            assert_eq!(keys.try_secret_raw("A").unwrap().unwrap().0, value);
        }
        keys.restore_secret_version("B", 1, None, None, 40).unwrap().unwrap();
        assert_eq!(keys.try_secret_raw("B").unwrap().unwrap().0, "b1-value");
    }

    /// With a new recovery key the vault has a new key, and every earlier
    /// version is sealed to it with its secret, padded, one an earlier hub
    /// sealed among them: each is put back with the new key, the one before
    /// opens none, and all of them come back as the password goes (M1).
    #[test]
    fn earlier_versions_outlive_a_new_vault_key_and_the_password() {
        let dir = scratch("rekeyed");
        let keys = opened(&dir).unwrap();
        for n in 1..=4 {
            write(&keys, "A", &format!("v{n}-value"), SecretKind::ApiKey, None, n > 1);
        }
        let (row, old) = locked_with(&keys);
        // The first as a hub from before items were padded sealed it.
        let kek = Kek::from_hex(&"01".repeat(32)).unwrap();
        let inner = super::super::vault_lock::seal_item_v1(&row.vpk, b"v1-value", "A", 1);
        keys.file().execute("UPDATE secret_history SET value = ?1 WHERE version = 1", [kek.seal(&inner, &seal::secret_aad("A", 1)).unwrap()]).unwrap();
        let was: Vec<Vec<u8>> = sealed(&keys, "A").into_iter().map(|(_, _, value)| value).collect();
        let author = keys.secret_history("A").unwrap();

        let (next, told) = row.rewrap(&old, PASSWORD, true, 20).unwrap();
        assert!(told.is_some() && next.vpk != row.vpk, "the premise: another key");
        // By a key that is not its own: refused, and nothing is let go.
        let (_, not_its, _) = LockRow::make(PASSWORD, 10).unwrap();
        assert_eq!(keys.vault_lock_change(&row, &next, &not_its).unwrap_err(), LOCK_CHANGED);
        assert_eq!(sealed(&keys, "A").len(), 3);
        keys.vault_lock_change(&row, &next, &old).unwrap();
        assert_eq!(keys.secret_history("A").unwrap(), author, "no version gone, nor who wrote it");
        let row = keys.vault_lock_row().unwrap().unwrap();
        let vsk = row.open(&Proof::Password(zeroize::Zeroizing::new(PASSWORD.to_owned()))).unwrap();
        for (version, locked, value) in sealed(&keys, "A") {
            let inner = kek.open(&value, &seal::secret_aad("A", version as u64)).unwrap();
            assert!(locked && inner.starts_with(super::super::vault_lock::VAULT_MAGIC), "version {version}");
            assert!(open_item(&old, &inner, "A", version as u64).is_err());
            assert_eq!(open_item(&vsk, &inner, "A", version as u64).unwrap().as_slice(), format!("v{version}-value").as_bytes());
        }
        assert!(!was.iter().any(|blob| on_disk(&dir, blob)), "what the old key opens is still in the file");

        // A screen unlocked before the change is told it is locked, not that
        // the version is damaged; and the new key puts one back.
        let why = keys.restore_secret_version("A", 1, Some(&old), None, 30).unwrap_err();
        assert!(super::super::vault_lock::is_vault_locked_err(&why), "{why}");
        assert_eq!(keys.restore_secret_version("A", 1, Some(&vsk), None, 30).unwrap().unwrap().0, 5);
        assert_eq!(keys.open_vault_secret("A", &vsk).unwrap().unwrap().0.as_str(), "v1-value");

        keys.vault_lock_disable(&row, &vsk, 40).unwrap();
        assert_eq!(versions(&keys, "A"), [4, 3, 2, 1]);
        for version in [2, 3, 4, 1] {
            keys.restore_secret_version("A", version, None, None, 50).unwrap().unwrap();
            assert_eq!(keys.try_secret_raw("A").unwrap().unwrap().0, format!("v{version}-value"));
        }
    }

    /// pill-router's key goes back with the address it was given for, at the
    /// version it goes back as, so it is sent there still, and nowhere else;
    /// one with none noted, or that does not open, is as it was too (M2).
    #[test]
    fn pill_routers_key_is_put_back_with_its_address() {
        let keys = opened(&scratch("undone-router")).unwrap();
        let (name, one, two) = (super::super::PILL_ROUTER_SECRET_NAME, "http://127.0.0.1:1", "http://127.0.0.1:2");
        let read = |url: &str| keys.pill_router_key(url).map(|(key, version)| (key.to_string(), version));
        // None before: none after.
        let before = keys.put_pill_router_key_over("refused", two, 1).unwrap();
        assert!(keys.undo_write(name, &before).unwrap() && !keys.secret_kept(name) && keys.pill_router_key_address().is_none());

        let first = keys.put_pill_router_key("sk-one", one, 2).unwrap();
        for _ in 0..2 {
            let before = keys.put_pill_router_key_over("refused", two, 3).unwrap();
            assert_eq!((read(one), read(two).unwrap().0.as_str()), (None, "refused"));
            assert!(keys.undo_write(name, &before).unwrap());
            let (key, version) = read(one).expect("sent to its own address again");
            assert!(key == "sk-one" && version > first && read(two).is_none() && keys.hub_owns(name));
            assert_eq!(keys.pill_router_key_address().as_deref(), Some(one));
        }

        // An earlier hub's, beside an older binding: still nobody's.
        keys.put_hub_secret(name, "sk-earlier", 4).unwrap();
        let before = keys.put_pill_router_key_over("refused", two, 5).unwrap();
        assert!(keys.undo_write(name, &before).unwrap());
        assert_eq!((read(one), read(two), keys.try_secret_raw(name).unwrap().unwrap().0.as_str()), (None, None, "sk-earlier"));
        assert!(keys.bind_pill_router_key(one).unwrap() && read(one).is_some());

        // One that does not open: it, and not the refused one, is there.
        keys.file().execute("UPDATE secret SET value = x'00'", []).unwrap();
        let before = keys.put_pill_router_key_over("refused", two, 6).unwrap();
        assert!(keys.undo_write(name, &before).unwrap());
        assert!(keys.secret_kept(name) && keys.try_secret_raw(name).is_err() && read(two).is_none());
    }

    /// Earlier versions locked after the backups were brought up to the lock
    /// go from them too, though no secret was locked with them (M3).
    #[test]
    fn earlier_versions_locked_later_go_from_the_backups_too() {
        let dir = scratch("backups-history");
        let keys = opened(&dir).unwrap();
        for n in 0..2 {
            write(&keys, "A", &format!("v{n}-value"), SecretKind::ApiKey, None, n > 0);
        }
        let open = rows_of(&keys.file(), "secret_history", "A").unwrap();
        let blob = sealed(&keys, "A").remove(0).2;
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        // Its journal is copied with it, where a row just written still is.
        let holds = || std::fs::read_dir(&snap).unwrap().flatten().any(|file| std::fs::read(file.path()).unwrap().windows(blob.len()).any(|w| w == blob));
        assert!(holds(), "the premise");
        // On, by a hub from before they were kept, which locks the secret
        // alone, and the backups made again since.
        locked_with(&keys);
        put_rows(&keys.file(), "secret_history", "A", &open).unwrap();
        keys.forget_vault_backups();
        assert!(keys.vault_backups_refreshed().unwrap() && holds(), "the premise");
        assert_eq!(keys.vault_lock_strays(&Default::default(), 40).unwrap(), 0, "no secret");
        assert!(keys.vault_backups_refreshed().unwrap() && !holds());
        assert!(!keys.vault_backups_refreshed().unwrap(), "once");
        assert_eq!(keys.vault_lock_strays(&Default::default(), 50).unwrap(), 0);
        assert!(!keys.vault_backups_refreshed().unwrap(), "nothing locked: nothing to do");
    }

    /// One kept outside the lock while the hub signed in with it is locked
    /// by the next write over it once nothing does, whoever's that is, and
    /// the version it took the place of with it, at once.
    #[test]
    fn a_write_that_locks_a_secret_locks_the_version_before() {
        for owners in [false, true] {
            let keys = opened(&scratch(if owners { "follows-owner" } else { "follows" })).unwrap();
            write(&keys, "A", "v1-value", SecretKind::ApiKey, None, false);
            let (row, vsk, _) = LockRow::make(PASSWORD, 10).unwrap();
            let infra = HashSet::from(["A".to_owned()]);
            keys.vault_lock_enable(&row, &infra, TypedIn::App).unwrap();
            let put = |value: &str, infra: &HashSet<String>| {
                if owners {
                    keys.put_typed_secret_as("A", value, 20, None, &typed(SecretKind::ApiKey), false, Some(infra)).unwrap();
                } else {
                    let wrote = keys.store_agent_secret(&AgentWrite { name: "A", value, typed: &typed(SecretKind::ApiKey), thread: &thread(), project: None, owner: &SecretOwner::Home, replace: true, new: false, infra: Some(infra), now: 20 });
                    assert!(matches!(wrote, Ok(AgentWrote::Kept { .. })), "{wrote:?}");
                }
            };
            put("v2-value", &infra);
            assert!(!keys.vault_sealed("A") && !sealed(&keys, "A")[0].1, "signed in with: read day and night");
            put("v3-value", &HashSet::new());
            assert!(keys.vault_sealed("A") && sealed(&keys, "A").iter().all(|(_, locked, _)| *locked));
            assert_eq!(keys.restore_secret_version("A", 2, Some(&vsk), Some(&HashSet::new()), 30).unwrap().unwrap().0, 4);
            assert_eq!(keys.open_vault_secret("A", &vsk).unwrap().unwrap().0.as_str(), "v2-value");
        }
    }

    /// Undone over a new vault key: a secret outside the lock goes back, and
    /// its earlier versions stay as they were sealed anew, none lost and none
    /// left to a key that is gone (M4).
    #[test]
    fn what_was_sealed_anew_since_is_never_put_back_as_it_was() {
        let keys = opened(&scratch("undone-rekeyed")).unwrap();
        write(&keys, "A", "v1-value", SecretKind::ApiKey, None, false);
        let (row, old) = locked_with(&keys);
        write(&keys, "A", "v2-value", SecretKind::ApiKey, None, true);
        // Written plain, as a key the hub is to sign in with is.
        keys.put_secret("A", "v3-value", 6).unwrap();
        assert_eq!(sealed(&keys, "A").iter().map(|(version, locked, _)| (*version, *locked)).collect::<Vec<_>>(), [(1, true), (2, true)]);
        let before = keys.put_secret_over("A", "refused", 7).unwrap();
        let (next, _) = row.rewrap(&old, PASSWORD, true, 20).unwrap();
        keys.vault_lock_change(&row, &next, &old).unwrap();
        assert!(keys.undo_write("A", &before).unwrap());
        assert_eq!((keys.try_secret_raw("A").unwrap().unwrap().0.as_str(), versions(&keys, "A")), ("v3-value", vec![2, 1]));
        let row = keys.vault_lock_row().unwrap().unwrap();
        let vsk = row.open(&Proof::Password(zeroize::Zeroizing::new(PASSWORD.to_owned()))).unwrap();
        keys.vault_lock_disable(&row, &vsk, 30).unwrap();
        for version in [1, 2] {
            keys.restore_secret_version("A", version, None, None, 40).unwrap().unwrap();
            assert_eq!(keys.try_secret_raw("A").unwrap().unwrap().0, format!("v{version}-value"));
        }
    }

    /// No more than so many versions of one, nor secrets of agents' in all.
    #[test]
    fn versions_and_agent_secrets_are_bounded() {
        let keys = opened(&scratch("bounded")).unwrap();
        for n in 0..=SECRET_HISTORY_MOST + 3 {
            write(&keys, "A", &format!("value-{n}"), SecretKind::ApiKey, None, n > 0);
        }
        let kept = versions(&keys, "A");
        assert_eq!((kept.len() as u32, kept.last().copied()), (SECRET_HISTORY_MOST, Some(4)));
        {
            let conn = keys.file();
            for n in 1..AGENT_SECRETS_MOST {
                conn.execute("INSERT INTO secret (name, value, version, set_at, vault_sealed) SELECT ?1, value, version, set_at, 0 FROM secret WHERE name = 'A'", [format!("N{n}")]).unwrap();
                conn.execute("INSERT INTO secret_meta (name, origin, held) VALUES (?1, 'agent', 0)", [format!("N{n}")]).unwrap();
            }
        }
        assert_eq!(write(&keys, "ONE_MORE", "value", SecretKind::ApiKey, None, false), AgentWrote::Refused(AgentRefused::Full));
        assert!(matches!(write(&keys, "A", "value-x", SecretKind::ApiKey, None, true), AgentWrote::Kept { .. }), "one kept is still rotated");
    }
}
