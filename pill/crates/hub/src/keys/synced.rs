//! Synced vault items' provenance and write-back queue in `keys.db`
//! (VS-1): beside each item a password manager source synced, its source,
//! the manager's own id and revision, the keyed fingerprint it had at its
//! last sync, whether it is read only, its sync state and when it was seen
//! gone upstream; and the write-backs owed to two-way sources. Never a
//! value: the item itself is sealed in `secret` as every secret is.

use std::collections::{BTreeSet, HashMap, HashSet};

use pill_proto::vault::{SyncState, VaultProvider};
use pill_proto::Millis;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{Keys, Typed};

/// The columns `secret_meta` gains for a synced item, with their types.
pub(crate) const PROVENANCE_COLUMNS: [(&str, &str); 12] = [
    ("source_id", "TEXT"),
    ("external_id", "TEXT"),
    ("external_hash", "TEXT"),
    ("synced_hash", "TEXT"),
    ("external_updated_at", "INTEGER"),
    ("synced_at", "INTEGER"),
    ("read_only", "INTEGER NOT NULL DEFAULT 0"),
    ("sync_state", "TEXT"),
    ("tombstoned_at", "INTEGER"),
    ("field_hashes", "TEXT"),
    ("vault", "TEXT"),
    ("upstream_meta", "TEXT"),
];

/// What `meta` notes what becomes of a disconnected source's items under,
/// before its id ([`Keys::note_disposition`]).
const DISPOSITION: &str = "vault_source_let_go:";

/// What `meta` notes a source under, before its id, once no value is kept of
/// it here but those owed or in conflict ([`Keys::note_holds_no_value`]).
const HOLDS_NO_VALUE: &str = "vault_source_holds_no_value:";

/// What `meta` notes a source under, before its id, while a value let go of it
/// may be in the file's free pages or journal ([`Keys::note_left_in_file`]).
const LEFT_IN_FILE: &str = "vault_source_left_in_file:";

/// What becomes of a source's items as the owner disconnects it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Disposition {
    /// They go with it.
    Drop,
    /// They are the owner's own from then on, but for `valueless`, which go:
    /// those with no value here to keep, and those deleted already, here or
    /// upstream, which are never kept with the rest.
    Keep { valueless: Vec<String> },
}

impl Disposition {
    /// Those of a source's items `names` that go with it.
    pub(crate) fn going<'a>(&self, names: &'a [String]) -> HashSet<&'a str> {
        let names = names.iter().map(String::as_str);
        match self {
            Disposition::Drop => names.collect(),
            Disposition::Keep { valueless } => {
                let valueless: HashSet<&str> = valueless.iter().map(String::as_str).collect();
                names.filter(|name| valueless.contains(name)).collect()
            }
        }
    }
}

/// Where a synced item came from and how its sync stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    pub source_id: String,
    pub external_id: String,
    /// The manager's revision of it as last seen (what a write-back is
    /// checked upstream against).
    pub external_hash: Option<String>,
    /// Its keyed fingerprint at its last sync: what both sides are told
    /// changed against.
    pub synced_hash: Option<String>,
    pub external_updated_at: Option<Millis>,
    pub synced_at: Option<Millis>,
    pub read_only: bool,
    pub sync_state: SyncState,
    pub tombstoned_at: Option<Millis>,
    /// Each field's keyed fingerprint at its last sync (JSON, field to
    /// fingerprint): what a write-back is told changed, field by field.
    pub field_hashes: Option<String>,
    /// The manager's vault (folder, collection) it is in, as its last pull
    /// said (VS-1R3): named on its write-backs and live fetches. None for
    /// one kept before it was noted.
    pub vault: Option<String>,
    /// While it is in conflict, upstream's side as safe metadata alone
    /// (JSON `{label, username, urls}`, never a value, VS-1R3): what the
    /// owner compares before settling it. Never kept once it is settled.
    pub upstream_meta: Option<String>,
}

impl Provenance {
    /// Whether no use of it is allowed now: gone upstream.
    pub fn tombstoned(&self) -> bool {
        self.tombstoned_at.is_some() || self.sync_state == SyncState::Tombstoned
    }
}

/// One write-back owed to a two-way source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedWriteback {
    pub source_id: String,
    pub name: String,
    /// `upsert` or `delete`.
    pub op: String,
    pub payload_hash: Option<String>,
    pub queued_at: Millis,
    pub attempts: u32,
    pub last_error: Option<String>,
}

/// A source's items, as they could be read.
#[derive(Clone, Debug, Default)]
pub(crate) struct SyncedItems {
    /// By name, sorted.
    pub items: Vec<(String, Provenance)>,
    /// Those kept that could not be read, and any whose source could not be
    /// (it may be this one).
    pub unread: Vec<UnreadItem>,
}

/// A synced item whose provenance could not be read: what is known of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnreadItem {
    pub name: String,
    /// Whether it is known to be the source's asked for.
    pub of_source: bool,
    /// The manager's id for it, where that alone could be read.
    pub external_id: Option<String>,
    /// Its fingerprint at its last sync (none where none was noted), where
    /// that alone could be read.
    pub synced_hash: Option<Option<String>>,
}

impl UnreadItem {
    /// Whether it may be of the source asked for, one of `provider`'s: an item
    /// is kept under its manager's prefix, so one whose source is not read is
    /// never another manager's.
    pub(crate) fn may_be_of(&self, provider: VaultProvider) -> bool {
        self.of_source || VaultProvider::of_name(&self.name).is_none_or(|named| named == provider)
    }
}

/// Which source synced a kept secret, by what is noted of that alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ItemSource {
    /// None did, or none has it any more: it is the owner's own.
    Own,
    Of(String),
    /// One did, but what is noted is no id: nothing tells which.
    Unknown,
}

fn item_source_of(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<ItemSource> {
    Ok(match row.get_ref(at)? {
        rusqlite::types::ValueRef::Null => ItemSource::Own,
        noted => match noted.as_str() {
            Ok("") => ItemSource::Own,
            Ok(id) => ItemSource::Of(id.to_owned()),
            Err(_) => ItemSource::Unknown,
        },
    })
}

/// Every synced item's provenance, as they could be read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Provenances {
    /// By name.
    pub items: HashMap<String, Provenance>,
    /// The name of each that could not be read, with the source it is of.
    pub unread: HashMap<String, ItemSource>,
}

/// A source's write-backs, as they could be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Writebacks {
    /// Oldest first.
    pub items: Vec<QueuedWriteback>,
    /// The name of each owed that could not be read.
    pub unread: Vec<String>,
}

/// One source's write-backs, oldest first, as [`writeback_from`] reads them,
/// and any of an item of its that notes no id of whom it is owed to.
const SELECT_WRITEBACKS: &str = "SELECT source_id, name, op, payload_hash, queued_at, attempts, last_error FROM vault_sync_queue q \
     WHERE source_id = ?1 OR (typeof(source_id) <> 'text' AND EXISTS (SELECT 1 FROM secret_meta m WHERE m.name = q.name AND m.source_id = ?1)) ORDER BY queued_at, name";

/// The write-back of `?2` owed to `?1`, and one that notes no id of whom it is
/// owed to: an item is one source's alone.
const WRITEBACK_OF: &str = "name = ?2 AND (source_id = ?1 OR typeof(source_id) <> 'text')";

/// Whatever is owed for `name` let go, with the secret kept under it.
pub(super) fn forget_writebacks(conn: &Connection, name: &str) -> Result<(), String> {
    conn.execute("DELETE FROM vault_sync_queue WHERE name = ?1", [name]).map(|_| ()).map_err(|err| err.to_string())
}

fn writeback_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedWriteback> {
    Ok(QueuedWriteback {
        source_id: row.get(0)?,
        name: row.get(1)?,
        op: row.get(2)?,
        payload_hash: row.get(3)?,
        queued_at: row.get(4)?,
        attempts: row.get::<_, i64>(5)?.max(0) as u32,
        last_error: row.get(6)?,
    })
}

const SELECT_PROVENANCE: &str = "m.source_id, m.external_id, m.external_hash, m.synced_hash, m.external_updated_at, m.synced_at, m.read_only, m.sync_state, m.tombstoned_at, m.field_hashes, m.vault, m.upstream_meta";

/// One not known is not read, never taken for `synced`.
fn sync_state_of(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<SyncState> {
    let Some(state) = row.get::<_, Option<String>>(at)? else { return Ok(SyncState::default()) };
    SyncState::parse(&state).ok_or_else(|| rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, format!("no sync state `{state}` is known").into()))
}

fn provenance_of(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Provenance> {
    Ok(Provenance {
        source_id: row.get::<_, Option<String>>(at)?.unwrap_or_default(),
        external_id: row.get::<_, Option<String>>(at + 1)?.unwrap_or_default(),
        external_hash: row.get(at + 2)?,
        synced_hash: row.get(at + 3)?,
        external_updated_at: row.get(at + 4)?,
        synced_at: row.get(at + 5)?,
        read_only: row.get::<_, Option<i64>>(at + 6)?.unwrap_or(0) != 0,
        sync_state: sync_state_of(row, at + 7)?,
        tombstoned_at: row.get(at + 8)?,
        field_hashes: row.get(at + 9)?,
        vault: row.get(at + 10)?,
        upstream_meta: row.get(at + 11)?,
    })
}

fn owe_writeback(conn: &Connection, source_id: &str, name: &str, op: &str, payload_hash: Option<&str>, now: Millis) -> Result<(), String> {
    // One owed already to nobody known is replaced too.
    conn.execute("DELETE FROM vault_sync_queue WHERE name = ?1 AND typeof(source_id) <> 'text'", [name]).map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT INTO vault_sync_queue (source_id, name, op, payload_hash, queued_at, attempts, last_error) VALUES (?1, ?2, ?3, ?4, ?5, 0, NULL) \
         ON CONFLICT(source_id, name) DO UPDATE SET op = excluded.op, payload_hash = excluded.payload_hash, queued_at = excluded.queued_at, attempts = 0, last_error = NULL",
        params![source_id, name, op, payload_hash, now],
    )
    .map(|_| ())
    .map_err(|err| err.to_string())
}

fn note_provenance(conn: &Connection, name: &str, prov: &Provenance) -> Result<(), String> {
    conn.execute(
        "INSERT INTO secret_meta (name, source_id, external_id, external_hash, synced_hash, external_updated_at, synced_at, read_only, sync_state, tombstoned_at, field_hashes, vault, upstream_meta) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
         ON CONFLICT(name) DO UPDATE SET source_id = excluded.source_id, external_id = excluded.external_id, external_hash = excluded.external_hash, \
         synced_hash = excluded.synced_hash, external_updated_at = excluded.external_updated_at, synced_at = excluded.synced_at, \
         read_only = excluded.read_only, sync_state = excluded.sync_state, tombstoned_at = excluded.tombstoned_at, field_hashes = excluded.field_hashes, vault = excluded.vault, upstream_meta = excluded.upstream_meta",
        params![
            name,
            (!prov.source_id.is_empty()).then_some(prov.source_id.as_str()),
            prov.external_id,
            prov.external_hash,
            prov.synced_hash,
            prov.external_updated_at,
            prov.synced_at,
            i64::from(prov.read_only),
            prov.sync_state.as_str(),
            prov.tombstoned_at,
            prov.field_hashes,
            prov.vault,
            // Settled, it is let go: kept only while in conflict.
            prov.upstream_meta.as_deref().filter(|_| prov.sync_state == SyncState::Conflict)
        ],
    )
    .map(|_| ())
    .map_err(|err| err.to_string())
}

/// Whether source `id` is noted as keeping no value but what it owes, with no
/// item left unread ([`Keys::note_holds_no_value`]).
pub(super) fn noted_holding_none(conn: &Connection, id: &str) -> Result<bool, String> {
    let noted: Option<String> = conn.query_row("SELECT value FROM meta WHERE name = ?1", [format!("{HOLDS_NO_VALUE}{id}")], |row| row.get(0)).optional().map_err(|err| format!("keys.db: {err}"))?;
    Ok(noted.and_then(|noted| serde_json::from_str::<BTreeSet<String>>(&noted).ok()).is_some_and(|unread| unread.is_empty()))
}

/// Notes that nothing let go is left in the file, of any source: it was
/// written anew whole.
pub(super) fn note_none_left(conn: &Connection) {
    if let Err(err) = conn.execute("DELETE FROM meta WHERE name GLOB ?1", [format!("{LEFT_IN_FILE}*")]) {
        eprintln!("pill-hub: that keys.db was written anew was not noted, and it is done again: {err}");
    }
}

impl Keys {
    /// Keeps a synced item: its sealed value, what is noted of it and its
    /// provenance, in one write, for the workspace. Its version. With a
    /// Vault password on, sealed to the vault's key, nothing opened.
    pub(crate) fn put_synced_secret(&self, name: &str, value: &str, now: Millis, typed: &Typed, prov: &Provenance) -> Result<u64, String> {
        self.keep_synced(name, value, now, typed, prov, false)
    }

    /// An item whose provenance could not be read, taken again from its
    /// manager under the name it has: kept as [`Keys::put_synced_secret`]
    /// does, over every part of it, with whatever was owed for it let go in
    /// the same write. One owed a deletion would otherwise be deleted in the
    /// manager by the next sync.
    pub(crate) fn retake_synced_secret(&self, name: &str, value: &str, now: Millis, typed: &Typed, prov: &Provenance) -> Result<u64, String> {
        self.keep_synced(name, value, now, typed, prov, true)
    }

    fn keep_synced(&self, name: &str, value: &str, now: Millis, typed: &Typed, prov: &Provenance, forget_owed: bool) -> Result<u64, String> {
        if name.trim().is_empty() || value.is_empty() {
            return Err("a synced item needs a name and a value".into());
        }
        if prov.source_id.is_empty() {
            return Err("a synced item names its source".into());
        }
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| err.to_string())?;
        let existed: bool = tx.query_row("SELECT 1 FROM secret WHERE name = ?1", [name], |_| Ok(())).optional().map_err(|err| err.to_string())?.is_some();
        // Fetched live from now on, the value kept until now goes for good.
        if existed && crate::vault::is_jit(value) {
            self.note_value_gone(&tx, name, &prov.source_id)?;
        }
        let version = Self::next_version(&tx, name)?;
        let (sealed, locked) = self.sealed_for_vault(&tx, name, version, value, None)?;
        tx.execute(
            "INSERT INTO secret (name, value, version, set_at, vault_sealed) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(name) DO UPDATE SET value = excluded.value, version = excluded.version, set_at = excluded.set_at, vault_sealed = excluded.vault_sealed",
            params![name, sealed, version as i64, now, i64::from(locked)],
        )
        .map_err(|err| err.to_string())?;
        Self::note_version(&tx, name, version)?;
        Self::note_typed(&tx, name, typed)?;
        if !existed {
            tx.execute("INSERT INTO secret_meta (name, owner) VALUES (?1, 'workspace') ON CONFLICT(name) DO UPDATE SET owner = excluded.owner", [name]).map_err(|err| err.to_string())?;
        }
        note_provenance(&tx, name, prov)?;
        if forget_owed {
            forget_writebacks(&tx, name)?;
        }
        if !crate::vault::is_jit(value) {
            tx.execute("DELETE FROM meta WHERE name = ?1", [format!("{HOLDS_NO_VALUE}{}", prov.source_id)]).map_err(|err| err.to_string())?;
        }
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        self.secret_changed(name);
        Ok(version)
    }

    /// Sets a kept item's provenance (its value untouched). False when no
    /// secret is kept under `name`.
    pub(crate) fn set_provenance(&self, name: &str, prov: &Provenance) -> Result<bool, String> {
        let conn = self.conn_to_write()?;
        let kept = conn.query_row("SELECT 1 FROM secret WHERE name = ?1", [name], |_| Ok(())).optional().map_err(|err| err.to_string())?.is_some();
        if !kept {
            return Ok(false);
        }
        note_provenance(&conn, name, prov)?;
        // Deleted here or gone upstream, it is used no more: what was
        // unlocked of it ends with it (VP-1).
        if !prov.source_id.is_empty() && crate::vault::gone_upstream(prov) {
            self.unlocks.revoke_secret(name);
        }
        Ok(true)
    }

    /// `keys.db` itself, for a test that breaks a row of it.
    #[cfg(test)]
    pub(crate) fn test_conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.file()
    }

    /// [`Keys::try_provenance`], one not read taken for none: for tests alone,
    /// as an item taken for no synced one is used, changed and let go as the
    /// owner's own.
    #[cfg(test)]
    pub(crate) fn provenance(&self, name: &str) -> Option<Provenance> {
        self.try_provenance(name).ok().flatten()
    }

    /// A kept secret's provenance, when a source synced it, or why it could
    /// not be read.
    pub(crate) fn try_provenance(&self, name: &str) -> Result<Option<Provenance>, String> {
        let conn = self.conn();
        conn.query_row(
            &format!("SELECT {SELECT_PROVENANCE} FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.name = ?1 AND m.source_id IS NOT NULL"),
            [name],
            |row| provenance_of(row, 0),
        )
        .optional()
        .map_err(super::read_err)
    }

    /// Which source synced the secret kept under `name`, told too of one whose
    /// provenance cannot be read for something else; or why the store could
    /// not be asked, which says nothing of the item.
    pub(crate) fn try_source_of(&self, name: &str) -> Result<ItemSource, String> {
        let conn = self.conn();
        conn.query_row("SELECT m.source_id FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.name = ?1", [name], |row| {
            item_source_of(row, 0)
        })
        .optional()
        .map(|source| source.unwrap_or(ItemSource::Own))
        .map_err(|err| format!("keys.db: {err}"))
    }

    /// [`Provenance::tombstoned`] of a kept secret, by what says so alone: told
    /// too of one whose provenance cannot be read for something else. False
    /// for one no source synced.
    pub(crate) fn try_tombstoned(&self, name: &str) -> Result<bool, String> {
        let conn = self.conn();
        conn.query_row("SELECT m.tombstoned_at, m.sync_state FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.name = ?1 AND m.source_id IS NOT NULL", [name], |row| {
            Ok(row.get::<_, Option<Millis>>(0)?.is_some() || sync_state_of(row, 1)? == SyncState::Tombstoned)
        })
        .optional()
        .map(|deleted| deleted.unwrap_or(false))
        .map_err(|err| format!("keys.db: {err}"))
    }

    /// Every synced item's provenance, by name, and each whose own could not be
    /// read, with the source it is of: one of those may be deleted, and is
    /// never taken for one no source synced. Or why none could be.
    pub(crate) fn try_provenances(&self) -> Result<Provenances, String> {
        let failed = |err: rusqlite::Error| format!("keys.db: {err}");
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!("SELECT m.name, {SELECT_PROVENANCE} FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.source_id IS NOT NULL")).map_err(failed)?;
        let mut rows = stmt.query([]).map_err(failed)?;
        let mut kept = Provenances::default();
        while let Some(row) = rows.next().map_err(failed)? {
            let name: String = row.get(0).map_err(failed)?;
            match provenance_of(row, 1) {
                Ok(prov) => drop(kept.items.insert(name, prov)),
                Err(_) => drop(kept.unread.insert(name, item_source_of(row, 1).map_err(failed)?)),
            }
        }
        Ok(kept)
    }

    /// One source's synced items, by name, sorted, those that could not be
    /// read left out: never what tells that an item is not kept
    /// ([`Keys::try_synced_items`]).
    pub fn synced_items(&self, source_id: &str) -> Vec<(String, Provenance)> {
        self.try_synced_items(source_id).map(|kept| kept.items).unwrap_or_default()
    }

    /// One source's synced items, with those that could not be read, or why
    /// none could.
    pub(crate) fn try_synced_items(&self, source_id: &str) -> Result<SyncedItems, String> {
        let failed = |err: rusqlite::Error| format!("keys.db: {err}");
        let conn = self.conn();
        // Every source's, told apart here: one whose source is not read is
        // matched by none.
        let mut stmt = conn.prepare(&format!("SELECT m.name, {SELECT_PROVENANCE} FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.source_id IS NOT NULL ORDER BY m.name")).map_err(failed)?;
        let mut rows = stmt.query([]).map_err(failed)?;
        let mut kept = SyncedItems::default();
        while let Some(row) = rows.next().map_err(failed)? {
            let of_source = match row.get::<_, String>(1) {
                Ok(source) if source != source_id => continue,
                source => source.is_ok(),
            };
            let name: String = row.get(0).map_err(failed)?;
            match provenance_of(row, 1) {
                Ok(prov) => kept.items.push((name, prov)),
                Err(_) => kept.unread.push(UnreadItem { name, of_source, external_id: row.get(2).ok(), synced_hash: row.get(4).ok() }),
            }
        }
        Ok(kept)
    }

    /// Whether what is noted of any of one source's items (its kind, label or
    /// metadata) cannot be read, a kind this hub does not know among them, or
    /// why none could be.
    pub(crate) fn synced_notes_unread(&self, source_id: &str) -> Result<bool, String> {
        let failed = |err: rusqlite::Error| format!("keys.db: {err}");
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT m.kind, m.label, m.meta_json FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.source_id = ?1").map_err(failed)?;
        let mut rows = stmt.query([source_id]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let read = || Typed::read(row.get(0)?, row.get(1)?, row.get(2)?);
            if read().is_err() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The names of one source's items, or why they could not be read: for
    /// what is let go of once none is left, where "not read" is never "none"
    /// (as [`Keys::synced_items`] has it). Those are among them whose provenance
    /// cannot be read but for their source: they go, or are kept, with the rest.
    pub(crate) fn synced_names(&self, source_id: &str) -> Result<Vec<String>, String> {
        let read = || -> rusqlite::Result<Vec<String>> {
            let conn = self.conn();
            let mut stmt = conn.prepare("SELECT m.name FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.source_id = ?1 ORDER BY m.name")?;
            let names = stmt.query_map([source_id], |row| row.get(0))?;
            names.collect()
        };
        read().map_err(|err| format!("keys.db: {err}"))
    }

    /// Every source something is kept of here: its key, an item it synced, or
    /// a write-back owed to it. What notes no id of its source is none's, and
    /// hides no other.
    pub(crate) fn vault_source_ids(&self) -> Result<Vec<String>, String> {
        let read = || -> rusqlite::Result<Vec<String>> {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT substr(name, length(?1) + 1) AS id FROM secret WHERE substr(name, 1, length(?1)) = ?1 \
                 UNION SELECT m.source_id FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.source_id IS NOT NULL \
                 UNION SELECT source_id FROM vault_sync_queue ORDER BY id",
            )?;
            let mut rows = stmt.query([pill_proto::vault::VAULT_SOURCE_SECRET_PREFIX])?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next()? {
                match row.get_ref(0)?.as_str() {
                    Ok("") => {}
                    Ok(id) => ids.push(id.to_owned()),
                    Err(_) => eprintln!("pill-hub: something of a password manager is kept whose source cannot be told, and is left as it is"),
                }
            }
            Ok(ids)
        };
        read().map_err(|err| format!("keys.db: {err}"))
    }

    /// Notes, before the record lets source `id` go, what becomes of its
    /// items, either way: should the hub stop on the way, its next start knows
    /// ([`Keys::disposition`]). `None`: noted no more. It says nothing of a
    /// source the record has.
    pub(crate) fn note_disposition(&self, id: &str, disposition: Option<&Disposition>) -> Result<(), String> {
        let name = format!("{DISPOSITION}{id}");
        let done = match disposition {
            Some(disposition) => {
                let noted = serde_json::to_string(disposition).map_err(|err| err.to_string())?;
                self.conn_to_write()?.execute("INSERT INTO meta (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value", params![name, noted])
            }
            None => self.conn_to_write()?.execute("DELETE FROM meta WHERE name = ?1", [name]),
        };
        done.map(|_| ()).map_err(|err| format!("keys.db: {err}"))
    }

    /// What was to become of the items of source `id`, being let go
    /// ([`Keys::note_disposition`]); none where nobody noted it.
    pub(crate) fn disposition(&self, id: &str) -> Result<Option<Disposition>, String> {
        let noted: Option<String> = self.conn().query_row("SELECT value FROM meta WHERE name = ?1", [format!("{DISPOSITION}{id}")], |row| row.get(0)).optional().map_err(|err| format!("keys.db: {err}"))?;
        noted.map(|noted| serde_json::from_str(&noted).map_err(|err| format!("keys.db: what becomes of the items of `{id}`: {err}"))).transpose()
    }

    /// Notes that every item of source `id`, which is fetched live, is known to
    /// be kept with no value, but for those owed or in conflict, and `unread`:
    /// those (by name) whose source could not be read. One the Vault password
    /// locks does not say what it is: so noted, it is sealed over once, not at
    /// each look. A value kept of the source ([`Keys::put_synced_secret`]) ends
    /// it in the same write.
    pub(crate) fn note_holds_no_value(&self, id: &str, unread: &BTreeSet<String>) -> Result<(), String> {
        let unread = serde_json::to_string(unread).map_err(|err| err.to_string())?;
        self.conn_to_write()?
            .execute("INSERT INTO meta (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value", params![format!("{HOLDS_NO_VALUE}{id}"), unread])
            .map(|_| ())
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Notes that of source `id` no more: it is looked through again.
    pub(crate) fn may_hold_values(&self, id: &str) -> Result<(), String> {
        self.conn_to_write()?.execute("DELETE FROM meta WHERE name = ?1", [format!("{HOLDS_NO_VALUE}{id}")]).map(|_| ()).map_err(|err| format!("keys.db: {err}"))
    }

    /// Notes that a value let go of source `id` may be in the file's free pages
    /// or journal still, until the file is next scrubbed
    /// ([`Keys::written_over_scrubbed`]). Apart from whether its items hold any
    /// ([`Keys::note_holds_no_value`]): nothing need be sealed over again for it.
    pub(crate) fn note_left_in_file(&self, id: &str) -> Result<(), String> {
        self.conn_to_write()?
            .execute("INSERT INTO meta (name, value) VALUES (?1, '1') ON CONFLICT(name) DO NOTHING", [format!("{LEFT_IN_FILE}{id}")])
            .map(|_| ())
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Whether that is noted of source `id`; so too where it could not be read.
    pub(crate) fn left_in_file(&self, id: &str) -> bool {
        self.conn().query_row("SELECT 1 FROM meta WHERE name = ?1", [format!("{LEFT_IN_FILE}{id}")], |_| Ok(())).optional().map_or(true, |noted| noted.is_some())
    }

    /// Whether that is noted of source `id`, with none left unread; not where
    /// it could not be read.
    pub(crate) fn holds_no_value(&self, id: &str) -> bool {
        self.holds_no_value_but(id).is_some_and(|unread| unread.is_empty())
    }

    /// Those left unread as that was noted of source `id`; none where it was
    /// not, or could not be read.
    pub(crate) fn holds_no_value_but(&self, id: &str) -> Option<BTreeSet<String>> {
        let noted: Option<String> = self.conn().query_row("SELECT value FROM meta WHERE name = ?1", [format!("{HOLDS_NO_VALUE}{id}")], |row| row.get(0)).optional().ok()?;
        serde_json::from_str(&noted?).ok()
    }

    /// [`Keys::try_synced_name_of`], for tests.
    #[cfg(test)]
    pub(crate) fn synced_name_of(&self, source_id: &str, external_id: &str) -> Option<String> {
        self.try_synced_name_of(source_id, external_id).unwrap()
    }

    /// The name a source's item (by the manager's id) is kept under, or why
    /// that could not be read. None too for one whose source or id could not
    /// be: [`Keys::try_synced_items`] tells of those.
    pub(crate) fn try_synced_name_of(&self, source_id: &str, external_id: &str) -> Result<Option<String>, String> {
        let conn = self.conn();
        conn.query_row(
            "SELECT m.name FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.source_id = ?1 AND m.external_id = ?2 ORDER BY m.name LIMIT 1",
            params![source_id, external_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| format!("keys.db: {err}"))
    }

    /// Whether a secret is kept under `name`, whatever it is; not where that
    /// could not be read ([`Keys::try_secret_kept`]).
    pub fn secret_kept(&self, name: &str) -> bool {
        self.try_secret_kept(name).unwrap_or(false)
    }

    /// Whether a secret is kept under `name`, whatever it is, or why that
    /// could not be read: for what is written there only where none is.
    pub(crate) fn try_secret_kept(&self, name: &str) -> Result<bool, String> {
        let kept = self.conn().query_row("SELECT 1 FROM secret WHERE name = ?1", [name], |_| Ok(())).optional();
        kept.map(|kept| kept.is_some()).map_err(|err| format!("keys.db: {err}"))
    }

    /// Owes a two-way source the write-back of `name` (`upsert` or
    /// `delete`), replacing one owed already (its attempts start again).
    pub(crate) fn queue_writeback(&self, source_id: &str, name: &str, op: &str, payload_hash: Option<&str>, now: Millis) -> Result<(), String> {
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| err.to_string())?;
        owe_writeback(&tx, source_id, name, op, payload_hash, now)?;
        tx.commit().map_err(|err| err.to_string())
    }

    /// Owes the source of `prov` the value kept under `name` (an `upsert`, in
    /// place of any write-back owed of it) and sets its provenance, both or
    /// neither. False, and neither, when no secret is kept under `name`.
    pub(crate) fn owe_upsert_as(&self, name: &str, prov: &Provenance, now: Millis) -> Result<bool, String> {
        if prov.source_id.is_empty() {
            return Err("a synced item names its source".into());
        }
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| err.to_string())?;
        let kept = tx.query_row("SELECT 1 FROM secret WHERE name = ?1", [name], |_| Ok(())).optional().map_err(|err| err.to_string())?.is_some();
        if !kept {
            return Ok(false);
        }
        owe_writeback(&tx, &prov.source_id, name, "upsert", None, now)?;
        note_provenance(&tx, name, prov)?;
        tx.commit().map_err(|err| err.to_string())?;
        Ok(true)
    }

    /// The write-backs owed to a source, with those that could not be read, or
    /// why none could.
    pub(crate) fn writebacks_owed(&self, source_id: &str) -> Result<Writebacks, String> {
        let failed = |err: rusqlite::Error| format!("keys.db: {err}");
        let conn = self.conn();
        let mut stmt = conn.prepare(SELECT_WRITEBACKS).map_err(failed)?;
        let mut rows = stmt.query([source_id]).map_err(failed)?;
        let mut owed = Writebacks::default();
        while let Some(row) = rows.next().map_err(failed)? {
            match writeback_from(row) {
                Ok(queued) => owed.items.push(queued),
                Err(_) => owed.unread.push(row.get(1).unwrap_or_else(|_| "(its name is not read)".to_owned())),
            }
        }
        Ok(owed)
    }

    /// The write-backs owed to a source, oldest first; one that cannot be
    /// read is left out ([`Keys::writebacks_owed`] tells of it).
    pub fn writebacks(&self, source_id: &str) -> Vec<QueuedWriteback> {
        self.writebacks_owed(source_id).map(|owed| owed.items).unwrap_or_default()
    }

    /// [`Keys::writebacks`], or why any of them could not be read: for a
    /// caller that must never take "not read" for "none owed".
    pub(crate) fn try_writebacks(&self, source_id: &str) -> Result<Vec<QueuedWriteback>, String> {
        let Writebacks { items, unread } = self.writebacks_owed(source_id)?;
        if unread.is_empty() { Ok(items) } else { Err(format!("keys.db: what is owed for {} could not be read", unread.join(", "))) }
    }

    /// A write-back done (or owed no longer).
    pub(crate) fn writeback_done(&self, source_id: &str, name: &str) -> Result<(), String> {
        self.conn_to_write()?.execute(&format!("DELETE FROM vault_sync_queue WHERE {WRITEBACK_OF}"), params![source_id, name]).map(|_| ()).map_err(|err| err.to_string())
    }

    /// A write-back owed to a source for no item of its own (`None`: each whose
    /// name is not read) let go: by the source it notes alone, never what
    /// another source is owed for an item of that name.
    pub(crate) fn writeback_astray(&self, source_id: &str, name: Option<&str>) -> Result<(), String> {
        let conn = self.conn_to_write()?;
        match name {
            Some(name) => conn.execute("DELETE FROM vault_sync_queue WHERE source_id = ?1 AND name = ?2", params![source_id, name]),
            None => conn.execute("DELETE FROM vault_sync_queue WHERE source_id = ?1 AND typeof(name) <> 'text'", [source_id]),
        }
        .map(|_| ())
        .map_err(|err| err.to_string())
    }

    /// A write-back done only while the one owed is still the one queued at
    /// `queued_at`: a newer edit queued meanwhile stays owed. Whether it
    /// was let go.
    pub(crate) fn writeback_done_if(&self, source_id: &str, name: &str, queued_at: Millis) -> Result<bool, String> {
        self.conn_to_write()?
            .execute("DELETE FROM vault_sync_queue WHERE source_id = ?1 AND name = ?2 AND queued_at = ?3", params![source_id, name, queued_at])
            .map(|gone| gone > 0)
            .map_err(|err| err.to_string())
    }

    /// [`Keys::try_writeback_of`], for tests.
    #[cfg(test)]
    pub(crate) fn writeback_of(&self, source_id: &str, name: &str) -> Option<QueuedWriteback> {
        self.try_writeback_of(source_id, name).unwrap()
    }

    /// The write-back owed for `name` now, if any, or why it could not be
    /// read: one not read may be owed.
    pub(crate) fn try_writeback_of(&self, source_id: &str, name: &str) -> Result<Option<QueuedWriteback>, String> {
        self.conn()
            .query_row(&format!("SELECT * FROM ({SELECT_WRITEBACKS}) WHERE name = ?2"), params![source_id, name], writeback_from)
            .optional()
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Whether taking `name` again from its manager may lose a change made
    /// here: one is owed to anybody, or its sync state says so, or cannot be
    /// read and so cannot say otherwise.
    pub(crate) fn may_hold_a_change(&self, name: &str) -> Result<bool, String> {
        let conn = self.conn();
        let owed: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM vault_sync_queue WHERE name = ?1)", [name], |row| row.get(0)).map_err(|err| format!("keys.db: {err}"))?;
        if owed {
            return Ok(true);
        }
        let state = conn.query_row("SELECT sync_state FROM secret_meta WHERE name = ?1", [name], |row| Ok(sync_state_of(row, 0))).optional().map_err(|err| format!("keys.db: {err}"))?;
        Ok(!matches!(state, None | Some(Ok(SyncState::Synced | SyncState::Tombstoned))))
    }

    /// A write-back's attempts started again (the owner's own sync).
    pub(crate) fn writeback_retry(&self, source_id: &str, name: &str) -> Result<(), String> {
        self.conn_to_write()?.execute("UPDATE vault_sync_queue SET attempts = 0, last_error = NULL WHERE source_id = ?1 AND name = ?2", params![source_id, name]).map(|_| ()).map_err(|err| err.to_string())
    }

    /// A write-back that failed: its attempts so far, with the error's
    /// fixed code.
    pub(crate) fn writeback_failed(&self, source_id: &str, name: &str, code: &str) -> Result<u32, String> {
        let conn = self.conn_to_write()?;
        conn.execute("UPDATE vault_sync_queue SET attempts = attempts + 1, last_error = ?3 WHERE source_id = ?1 AND name = ?2", params![source_id, name, code]).map_err(|err| err.to_string())?;
        conn.query_row("SELECT attempts FROM vault_sync_queue WHERE source_id = ?1 AND name = ?2", params![source_id, name], |row| row.get::<_, i64>(0))
            .optional()
            .map(|n| n.unwrap_or(0).max(0) as u32)
            .map_err(|err| err.to_string())
    }

    /// A write-back the manager refused for good (read only, a request it
    /// cannot make, VS-1R3 X4): its tries used up at once, `code` noted,
    /// so it is tried again on the owner's own sync alone, never unasked.
    pub(crate) fn writeback_gave_up(&self, source_id: &str, name: &str, code: &str, tries: u32) -> Result<(), String> {
        self.conn_to_write()?.execute("UPDATE vault_sync_queue SET attempts = MAX(attempts, ?4), last_error = ?3 WHERE source_id = ?1 AND name = ?2", params![source_id, name, code, i64::from(tries)]).map(|_| ()).map_err(|err| err.to_string())
    }

    /// Every write-back owed to a source let go (a source disconnected).
    pub(crate) fn drop_writebacks(&self, source_id: &str) -> Result<usize, String> {
        self.conn_to_write()?.execute("DELETE FROM vault_sync_queue WHERE source_id = ?1", [source_id]).map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-synced-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A synced item's provenance is kept beside its sealed value in one
    /// write, read back by name, by source and by the manager's id; a
    /// write-back is owed, failed and done; and none of it holds a value.
    #[test]
    fn provenance_and_writebacks_round_trip_without_a_value() {
        let dir = scratch("round-trip");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let typed = Typed { kind: pill_proto::vault::SecretKind::Password, label: Some("GitHub".into()), meta: Some(serde_json::json!({ "username": "alice" })) };
        let prov = Provenance { source_id: "vs_a".into(), external_id: "ext-1".into(), external_hash: Some("rev-1".into()), synced_hash: Some("h1:aa".into()), synced_at: Some(5), read_only: true, ..Default::default() };
        let value = r#"{"v":2,"kind":"password","username":"alice","password":"s3cret-value"}"#;
        keys.put_synced_secret("1p/github", value, 5, &typed, &prov).unwrap();
        assert_eq!(keys.provenance("1p/github"), Some(prov.clone()));
        assert_eq!(keys.synced_name_of("vs_a", "ext-1").as_deref(), Some("1p/github"));
        assert_eq!(keys.synced_items("vs_a").len(), 1);
        assert!(keys.synced_items("vs_b").is_empty());
        assert_eq!(keys.secret_owner("1p/github"), Some(crate::keys::SecretOwner::Workspace));
        assert_eq!(keys.secret_typed("1p/github").unwrap().kind, pill_proto::vault::SecretKind::Password);
        // A plain secret has none.
        keys.put_secret("PLAIN", "v", 6).unwrap();
        assert!(keys.provenance("PLAIN").is_none());
        // Tombstoned, it is told so.
        let gone = Provenance { sync_state: SyncState::Tombstoned, tombstoned_at: Some(9), ..prov.clone() };
        assert!(keys.set_provenance("1p/github", &gone).unwrap());
        assert!(keys.provenance("1p/github").unwrap().tombstoned());
        assert!(!keys.set_provenance("nope", &gone).unwrap());
        // The queue.
        keys.queue_writeback("vs_a", "1p/github", "upsert", Some("h1:bb"), 10).unwrap();
        assert_eq!(keys.writeback_failed("vs_a", "1p/github", "provider_locked").unwrap(), 1);
        let owed = keys.writebacks("vs_a");
        assert_eq!(owed.len(), 1);
        assert_eq!((owed[0].attempts, owed[0].last_error.as_deref()), (1, Some("provider_locked")));
        keys.queue_writeback("vs_a", "1p/github", "upsert", Some("h1:cc"), 11).unwrap();
        assert_eq!(keys.writebacks("vs_a")[0].attempts, 0, "owed again, its attempts start again");
        keys.writeback_done("vs_a", "1p/github").unwrap();
        assert!(keys.writebacks("vs_a").is_empty());
        // The provenance goes with the secret.
        assert!(keys.drop_secret("1p/github").unwrap());
        assert!(keys.provenance("1p/github").is_none() && keys.synced_name_of("vs_a", "ext-1").is_none());
        // No column of `secret_meta` holds the value.
        let conn = keys.file();
        let text: String = conn.query_row("SELECT group_concat(COALESCE(meta_json, '') || COALESCE(external_hash, '') || COALESCE(synced_hash, ''), '|') FROM secret_meta", [], |row| row.get::<_, Option<String>>(0)).unwrap().unwrap_or_default();
        assert!(!text.contains("s3cret-value"), "{text}");
    }

    /// SEC-7A: what cannot be read is said so, never as none kept, none owed
    /// or `synced`.
    #[test]
    fn what_cannot_be_read_is_never_told_as_none() {
        let dir = scratch("unread");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let sql = |text: &str| assert_eq!(keys.file().execute(text, []).unwrap(), 1, "{text}");
        for (name, source, external) in [("1p/a", "vs_a", "ext-a"), ("1p/b", "vs_a", "ext-b"), ("1p/c", "vs_b", "ext-c")] {
            let prov = Provenance { source_id: source.into(), external_id: external.into(), ..Default::default() };
            keys.put_synced_secret(name, r#"{"v":2}"#, 5, &Typed::default(), &prov).unwrap();
        }
        keys.queue_writeback("vs_a", "1p/a", "upsert", None, 6).unwrap();
        let names = |source: &str| -> Vec<String> { keys.try_synced_items(source).unwrap().items.into_iter().map(|(name, _)| name).collect() };
        let unread = |source: &str| keys.try_synced_items(source).unwrap().unread;
        let one = |of_source: bool, external: Option<&str>| vec![UnreadItem { name: "1p/a".into(), of_source, external_id: external.map(str::to_owned), synced_hash: Some(None) }];
        assert_eq!((names("vs_a"), unread("vs_a")), (vec!["1p/a".to_owned(), "1p/b".to_owned()], vec![]), "the premise");

        // A state this version does not know.
        sql("UPDATE secret_meta SET sync_state = 'merging' WHERE name = '1p/a'");
        assert!(keys.try_provenance("1p/a").unwrap_err().contains("merging"));
        assert_eq!((names("vs_a"), unread("vs_a")), (vec!["1p/b".to_owned()], one(true, Some("ext-a"))));
        assert_eq!(unread("vs_b"), []);
        // Whose it is, and whether it was deleted, are told by what is read.
        assert_eq!((keys.try_source_of("1p/a"), keys.try_source_of("1p/z")), (Ok(ItemSource::Of("vs_a".into())), Ok(ItemSource::Own)));
        assert!(keys.try_tombstoned("1p/a").is_err());
        sql("UPDATE secret_meta SET tombstoned_at = 7 WHERE name = '1p/a'");
        assert_eq!((keys.try_tombstoned("1p/a"), keys.try_tombstoned("1p/b")), (Ok(true), Ok(false)));
        sql("UPDATE secret_meta SET tombstoned_at = NULL WHERE name = '1p/a'");
        // None noted is as it ever was.
        sql("UPDATE secret_meta SET sync_state = NULL WHERE name = '1p/a'");
        assert_eq!(keys.try_provenance("1p/a").unwrap().unwrap().sync_state, SyncState::Synced);
        // Nor is a kind this version does not know read.
        assert_eq!((keys.synced_notes_unread("vs_a"), keys.synced_notes_unread("vs_b")), (Ok(false), Ok(false)));
        sql("UPDATE secret_meta SET kind = 'passkey' WHERE name = '1p/a'");
        assert_eq!((keys.synced_notes_unread("vs_a"), keys.synced_notes_unread("vs_b")), (Ok(true), Ok(false)));
        sql("UPDATE secret_meta SET kind = NULL WHERE name = '1p/a'");
        // Its id, then its source: it may be any source's then.
        sql("UPDATE secret_meta SET external_id = x'ff' WHERE name = '1p/a'");
        assert_eq!((names("vs_a"), unread("vs_a")), (vec!["1p/b".to_owned()], one(true, None)));
        sql("UPDATE secret_meta SET external_id = 'ext-a', source_id = x'ff' WHERE name = '1p/a'");
        for source in ["vs_a", "vs_b"] {
            assert_eq!(unread(source), one(false, Some("ext-a")), "{source}");
        }
        assert_eq!(keys.try_source_of("1p/a"), Ok(ItemSource::Unknown));
        // But not another manager's, unless its source is read to be so.
        let item = &unread("vs_b")[0];
        assert_eq!((item.may_be_of(VaultProvider::OnePassword), item.may_be_of(VaultProvider::Bitwarden)), (true, false));
        assert!(UnreadItem { of_source: true, ..item.clone() }.may_be_of(VaultProvider::Bitwarden));
        assert!(keys.try_provenance("1p/a").is_err());

        // What it owes.
        sql("UPDATE vault_sync_queue SET op = x'ff' WHERE name = '1p/a'");
        assert!(keys.try_writeback_of("vs_a", "1p/a").is_err());
        assert_eq!(keys.try_writeback_of("vs_a", "1p/b"), Ok(None));

        // Listed with the rest, and where its source is.
        let listed = || keys.try_provenances().map(|kept| (kept.items.len(), kept.unread));
        assert_eq!(listed(), Ok((2, HashMap::from([("1p/a".to_owned(), ItemSource::Unknown)]))));
        assert_eq!(keys.vault_source_ids(), Ok(vec!["vs_a".to_owned(), "vs_b".to_owned()]), "it hides no source");
        sql("UPDATE vault_sync_queue SET source_id = x'ff' WHERE name = '1p/a'");
        assert_eq!(keys.vault_source_ids(), Ok(vec!["vs_a".to_owned(), "vs_b".to_owned()]));
        sql("UPDATE secret_meta SET source_id = 'vs_a', read_only = x'ff' WHERE name = '1p/a'");
        assert_eq!(listed(), Ok((2, HashMap::from([("1p/a".to_owned(), ItemSource::Of("vs_a".into()))]))));

        // Nothing is read at all.
        assert_eq!((keys.try_secret_kept("1p/a"), keys.try_secret_kept("1p/z")), (Ok(true), Ok(false)));
        keys.file().execute_batch("ALTER TABLE secret RENAME TO elsewhere").unwrap();
        assert!(keys.try_source_of("1p/a").is_err() && keys.try_tombstoned("1p/a").is_err());
        assert!(keys.try_provenances().is_err() && keys.vault_source_ids().is_err());
        assert!(keys.try_secret_kept("1p/a").is_err() && keys.try_synced_name_of("vs_a", "ext-b").is_err() && keys.try_synced_items("vs_a").is_err());
    }

    /// One write-back that cannot be read is said to be, never taken for none
    /// owed; [`Keys::writebacks`] leaves it out.
    #[test]
    fn a_writeback_that_cannot_be_read_is_never_none_owed() {
        let dir = scratch("unread-writeback");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        assert_eq!(keys.try_writebacks("vs_a").unwrap(), []);
        keys.queue_writeback("vs_a", "1p/one", "delete", None, 10).unwrap();
        keys.queue_writeback("vs_a", "1p/two", "upsert", Some("h1:bb"), 11).unwrap();
        keys.queue_writeback("vs_b", "1p/three", "upsert", None, 12).unwrap();
        assert_eq!(keys.try_writebacks("vs_a").unwrap(), keys.writebacks("vs_a"));
        assert_eq!(keys.writebacks("vs_a").len(), 2);
        keys.file().execute("UPDATE vault_sync_queue SET attempts = X'ff' WHERE name = '1p/one'", []).unwrap();
        assert!(keys.try_writebacks("vs_a").unwrap_err().starts_with("keys.db: "));
        assert_eq!(keys.writebacks("vs_a").len(), 1);
        assert_eq!(keys.try_writebacks("vs_b").unwrap().len(), 1, "another source's is no matter");
        let owed = keys.writebacks_owed("vs_a").unwrap();
        assert_eq!((owed.items.len(), owed.unread), (1, vec!["1p/one".to_owned()]));
        keys.file().execute("DROP TABLE vault_sync_queue", []).unwrap();
        assert!(keys.try_writebacks("vs_b").is_err() && keys.writebacks("vs_b").is_empty());
    }

    /// One owed to nobody known is replaced by what is owed next, however that
    /// is owed: left beside it, what is owed for the secret could not be read.
    #[test]
    fn what_is_owed_replaces_one_owed_to_nobody_known() {
        let dir = scratch("owed-nobody");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let prov = Provenance { source_id: "vs_a".into(), external_id: "ext".into(), ..Default::default() };
        keys.put_synced_secret("1p/one", r#"{"v":2}"#, 5, &Typed::default(), &prov).unwrap();
        for with_provenance in [false, true] {
            keys.queue_writeback("vs_a", "1p/one", "delete", None, 10).unwrap();
            keys.file().execute("UPDATE vault_sync_queue SET source_id = x'ff'", []).unwrap();
            assert!(keys.try_writeback_of("vs_a", "1p/one").is_err(), "the premise");
            if with_provenance {
                assert!(keys.owe_upsert_as("1p/one", &prov, 11).unwrap());
            } else {
                keys.queue_writeback("vs_a", "1p/one", "upsert", None, 11).unwrap();
            }
            assert_eq!(keys.try_writeback_of("vs_a", "1p/one").unwrap().unwrap().op, "upsert");
            assert_eq!(keys.file().query_row("SELECT count(*) FROM vault_sync_queue", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
        }
    }

    /// What is owed for a secret goes with it, in one write: neither goes where
    /// the other would not.
    #[test]
    fn what_a_secret_owes_goes_with_it() {
        let dir = scratch("owed-goes");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let prov = Provenance { source_id: "vs_a".into(), external_id: "ext".into(), ..Default::default() };
        let keep = || {
            keys.queue_writeback("vs_a", "1p/other", "upsert", None, 9).unwrap();
            keys.queue_writeback("vs_a", "1p/one", "delete", None, 10).unwrap();
            keys.put_synced_secret("1p/one", r#"{"v":2}"#, 5, &Typed::default(), &prov).unwrap()
        };
        let owed = || keys.writebacks("vs_a").into_iter().map(|queued| queued.name).collect::<Vec<_>>();
        for by_version in [false, true] {
            let version = keep();
            let drop_it = || if by_version { keys.drop_secret_if("1p/one", version) } else { keys.drop_secret("1p/one") };
            keys.file().execute_batch("CREATE TRIGGER stuck BEFORE DELETE ON secret_meta BEGIN SELECT RAISE(ABORT, 'stuck'); END;").unwrap();
            assert!(drop_it().is_err());
            assert!(keys.secret_kept("1p/one") && owed() == ["1p/other", "1p/one"], "as it was");
            keys.file().execute_batch("DROP TRIGGER stuck; CREATE TRIGGER stuck BEFORE DELETE ON vault_sync_queue BEGIN SELECT RAISE(ABORT, 'stuck'); END;").unwrap();
            assert!(drop_it().is_err() && keys.secret_kept("1p/one"), "nor it alone");
            keys.file().execute_batch("DROP TRIGGER stuck;").unwrap();
            assert!(!by_version || !keys.drop_secret_if("1p/one", version + 1).unwrap() && owed().len() == 2, "another version's drop lets go of nothing");
            assert!(drop_it().unwrap());
            assert_eq!((keys.secret_kept("1p/one"), owed()), (false, vec!["1p/other".to_owned()]));
        }
    }

    /// A secret taken again owes nothing of before, in one write with it, and
    /// holds no change; another's owed is left.
    #[test]
    fn a_secret_taken_again_owes_nothing() {
        let dir = scratch("retaken");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let prov = Provenance { source_id: "vs_a".into(), external_id: "ext".into(), ..Default::default() };
        keys.put_synced_secret("1p/one", r#"{"v":2}"#, 5, &Typed::default(), &prov).unwrap();
        assert!(!keys.may_hold_a_change("1p/one").unwrap() && !keys.may_hold_a_change("1p/none").unwrap());
        for state in ["x'ff'", "'pending'", "'conflict'", "'failed'"] {
            keys.file().execute(&format!("UPDATE secret_meta SET sync_state = {state} WHERE name = '1p/one'"), []).unwrap();
            assert!(keys.may_hold_a_change("1p/one").unwrap(), "{state}");
        }
        keys.queue_writeback("vs_a", "1p/other", "upsert", None, 9).unwrap();
        keys.queue_writeback("vs_a", "1p/one", "delete", None, 10).unwrap();
        keys.file().execute_batch("CREATE TRIGGER stuck BEFORE DELETE ON vault_sync_queue BEGIN SELECT RAISE(ABORT, 'stuck'); END;").unwrap();
        assert!(keys.retake_synced_secret("1p/one", r#"{"v":3}"#, 11, &Typed::default(), &prov).is_err());
        assert!(keys.try_secret_raw("1p/one").unwrap().unwrap().0.contains('2') && keys.may_hold_a_change("1p/one").unwrap(), "as it was");
        keys.file().execute_batch("DROP TRIGGER stuck;").unwrap();
        keys.retake_synced_secret("1p/one", r#"{"v":3}"#, 11, &Typed::default(), &prov).unwrap();
        assert!(keys.try_secret_raw("1p/one").unwrap().unwrap().0.contains('3') && !keys.may_hold_a_change("1p/one").unwrap());
        assert_eq!(keys.writebacks("vs_a").into_iter().map(|queued| queued.name).collect::<Vec<_>>(), ["1p/other"]);
    }

    /// The migration runs again on a store that has it, adding nothing.
    #[test]
    fn the_migration_is_idempotent() {
        let dir = scratch("migrate");
        drop(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let conn = keys.file();
        for (column, _) in PROVENANCE_COLUMNS {
            let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info('secret_meta') WHERE name = ?1").and_then(|mut stmt| stmt.exists([column])).unwrap();
            assert!(has, "{column}");
        }
        let queue: bool = conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'vault_sync_queue'").and_then(|mut stmt| stmt.exists([])).unwrap();
        assert!(queue);
    }
}
