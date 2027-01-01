//! `view_contracts.db`: the hub's private SQLite of Views' slot bindings,
//! the Kept-in-Pill rows and writes' idempotency keys. Never the record's,
//! never synced: no row of it reaches `record.rows`, a sync snapshot, a
//! frame or a URL. Bound parameters alone; no SQL is taken from anyone.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};

/// The hub's file of it, beside the record.
pub const FILE: &str = "view_contracts.db";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS view_contract_bindings (
    workspace_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    member_id TEXT NOT NULL,
    view_id TEXT NOT NULL,
    slot TEXT NOT NULL,
    contract TEXT NOT NULL,
    provider_kind TEXT NOT NULL,
    provider_ref TEXT NOT NULL,
    bound_mode TEXT NOT NULL,
    approved_bundle_sha256 TEXT NOT NULL,
    approved_catalog_digest TEXT NOT NULL,
    approved_adapter_digest TEXT NOT NULL,
    generation INTEGER NOT NULL,
    cas_rev INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, scope_key, member_id, view_id, slot)
);
CREATE TABLE IF NOT EXISTS view_contract_rows (
    workspace_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    contract TEXT NOT NULL,
    namespace TEXT NOT NULL,
    row_id TEXT NOT NULL,
    row_rev INTEGER NOT NULL,
    data_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    PRIMARY KEY (workspace_id, scope_key, contract, namespace, row_id)
);
CREATE TABLE IF NOT EXISTS view_contract_write_keys (
    workspace_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    member_id TEXT NOT NULL,
    view_id TEXT NOT NULL,
    slot TEXT NOT NULL,
    generation INTEGER NOT NULL,
    idem_key TEXT NOT NULL,
    payload_hash TEXT NOT NULL,
    result_json TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, scope_key, member_id, view_id, slot, generation, idem_key)
);
CREATE INDEX IF NOT EXISTS view_contract_write_keys_at ON view_contract_write_keys(at);
CREATE TABLE IF NOT EXISTS view_contract_intents (
    workspace_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    member_id TEXT NOT NULL,
    view_id TEXT NOT NULL,
    slot TEXT NOT NULL,
    body_json TEXT NOT NULL,
    ask_id TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    state TEXT NOT NULL,
    PRIMARY KEY (workspace_id, intent_id)
);
CREATE INDEX IF NOT EXISTS view_contract_intents_slot ON view_contract_intents(workspace_id, scope_key, member_id, view_id, slot, state);
CREATE TABLE IF NOT EXISTS view_contract_consumed_asks (
    workspace_id TEXT NOT NULL,
    ask_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, ask_id)
);
CREATE INDEX IF NOT EXISTS view_contract_rows_namespace ON view_contract_rows(workspace_id, namespace);
";

/// How long a write's key answers as before: a day.
pub const INTENT_KEEP_MS: i64 = 24 * 60 * 60 * 1000;

/// What fills a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    KeptInPill,
    IntegrationProfile,
    SyntheticTest,
    /// Let go: the row stays so its generation keeps rising.
    Unbound,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::KeptInPill => "kept_in_pill",
            ProviderKind::IntegrationProfile => "integration_profile",
            ProviderKind::SyntheticTest => "synthetic_test",
            ProviderKind::Unbound => "unbound",
        }
    }

    fn parse(text: &str) -> ProviderKind {
        match text {
            "kept_in_pill" => ProviderKind::KeptInPill,
            "integration_profile" => ProviderKind::IntegrationProfile,
            "synthetic_test" => ProviderKind::SyntheticTest,
            _ => ProviderKind::Unbound,
        }
    }
}

/// Where a binding is: one member's slot of one View on one sidebar.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BindingKey {
    pub scope_key: String,
    pub member: String,
    pub view: String,
    pub slot: String,
}

/// One slot's binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub key: BindingKey,
    pub contract: String,
    pub kind: ProviderKind,
    /// Opaque: a Kept-in-Pill store (`project_store:<ns>`,
    /// `member_store:<ns>`) or a provider's handle. Never said outside.
    pub provider_ref: String,
    pub read_write: bool,
    pub approved_bundle_sha256: String,
    pub approved_catalog_digest: String,
    pub approved_adapter_digest: String,
    pub generation: u64,
    pub cas_rev: u64,
    pub updated_at: i64,
}

/// One Kept-in-Pill row.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptRow {
    pub id: String,
    pub rev: u64,
    pub data: Map<String, Value>,
}

/// Where a Kept-in-Pill row lives.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shelf {
    pub scope_key: String,
    pub contract: String,
    pub namespace: String,
}

/// Where a write's idempotency key is kept: one member's slot of one View
/// on one sidebar, at one binding generation. A rebind or a move is another
/// place, so a key used before never answers for the new binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentKey {
    pub scope_key: String,
    pub member: String,
    pub view: String,
    pub slot: String,
    pub generation: u64,
    pub key: String,
}

/// What a compare-and-set write of a row came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Put {
    Done(KeptRow),
    /// The row is not at the revision named.
    Stale,
    /// The shelf holds its most rows already.
    Full,
}

/// How long a prepared write waits for its confirmation: five minutes.
pub const PENDING_INTENT_MS: i64 = 5 * 60 * 1000;

/// A write prepared and waiting for the host's confirmation (and, where
/// its effect asks it, the member's one-use Inbox Ask): everything it was
/// prepared under, checked again whole before it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingIntent {
    pub id: String,
    pub scope_key: String,
    pub member: String,
    pub view: String,
    pub slot: String,
    /// The binding, write and gate it was prepared for, as JSON the hub
    /// reads; of it, only the rows before and after are ever sent, to the
    /// member's own host (`view_contract.open`'s `resume`). Cleared to `{}`
    /// as it leaves pending (used, cancelled, expired, superseded).
    pub body: Value,
    /// The Inbox Ask that must be answered yes first; empty: none.
    pub ask: String,
    pub expires_at: i64,
}

/// What keeping a prepared write came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PutIntent {
    /// Kept: the Inbox Asks of the writes it took the place of, for the
    /// hub to withdraw.
    Done(Vec<String>),
    /// Kept nothing: the View has its most writes waiting on an Inbox Ask
    /// on its other slots already.
    CapReached,
}

/// What taking a pending write came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// Taken: it may run, once.
    Done,
    /// Gone, used, expired, or another member's.
    Gone,
    /// Its Inbox Ask was used for another write already.
    AskUsed,
}

/// The store, opened when first used.
pub struct Store {
    path: PathBuf,
    conn: Mutex<Option<Connection>>,
}

fn fail(err: rusqlite::Error) -> String {
    format!("view contracts: {err}")
}

impl Store {
    pub fn at(dir: &Path) -> Store {
        Store { path: dir.join(FILE), conn: Mutex::new(None) }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T, String>) -> Result<T, String> {
        let mut held = self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.is_none() {
            let conn = Connection::open(&self.path).map_err(fail)?;
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;").map_err(fail)?;
            conn.execute_batch(SCHEMA).map_err(fail)?;
            *held = Some(conn);
        }
        f(held.as_mut().expect("opened above"))
    }

    pub fn binding(&self, key: &BindingKey) -> Result<Option<Binding>, String> {
        self.with(|conn| {
            conn.query_row(
                "SELECT contract, provider_kind, provider_ref, bound_mode, approved_bundle_sha256, approved_catalog_digest, approved_adapter_digest, generation, cas_rev, updated_at
                 FROM view_contract_bindings WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5",
                params![pill_proto::WORKSPACE_KEY, key.scope_key, key.member, key.view, key.slot],
                |row| {
                    Ok(Binding {
                        key: key.clone(),
                        contract: row.get(0)?,
                        kind: ProviderKind::parse(&row.get::<_, String>(1)?),
                        provider_ref: row.get(2)?,
                        read_write: row.get::<_, String>(3)? == "read_write",
                        approved_bundle_sha256: row.get(4)?,
                        approved_catalog_digest: row.get(5)?,
                        approved_adapter_digest: row.get(6)?,
                        generation: row.get::<_, i64>(7)? as u64,
                        cas_rev: row.get::<_, i64>(8)? as u64,
                        updated_at: row.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(fail)
        })
    }

    /// Sets a slot's binding (or lets it go, `kind: Unbound`) by
    /// compare-and-set on its revision: its generation one higher than
    /// before. The binding now.
    #[allow(clippy::too_many_arguments)]
    pub fn put_binding(&self, key: &BindingKey, contract: &str, kind: ProviderKind, provider_ref: &str, read_write: bool, bundle: &str, catalog: &str, adapter: &str, now: i64) -> Result<Binding, String> {
        self.with(|conn| {
            let tx = conn.transaction().map_err(fail)?;
            let had: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT generation, cas_rev FROM view_contract_bindings WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5",
                    params![pill_proto::WORKSPACE_KEY, key.scope_key, key.member, key.view, key.slot],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(fail)?;
            let (generation, cas_rev) = had.map_or((1, 1), |(g, c)| (g + 1, c + 1));
            tx.execute(
                "INSERT INTO view_contract_bindings (workspace_id, scope_key, member_id, view_id, slot, contract, provider_kind, provider_ref, bound_mode, approved_bundle_sha256, approved_catalog_digest, approved_adapter_digest, generation, cas_rev, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT (workspace_id, scope_key, member_id, view_id, slot) DO UPDATE SET
                    contract = excluded.contract, provider_kind = excluded.provider_kind, provider_ref = excluded.provider_ref, bound_mode = excluded.bound_mode,
                    approved_bundle_sha256 = excluded.approved_bundle_sha256, approved_catalog_digest = excluded.approved_catalog_digest,
                    approved_adapter_digest = excluded.approved_adapter_digest, generation = excluded.generation, cas_rev = excluded.cas_rev, updated_at = excluded.updated_at",
                params![
                    pill_proto::WORKSPACE_KEY,
                    key.scope_key,
                    key.member,
                    key.view,
                    key.slot,
                    contract,
                    kind.as_str(),
                    provider_ref,
                    if read_write { "read_write" } else { "read_only" },
                    bundle,
                    catalog,
                    adapter,
                    generation,
                    cas_rev,
                    now
                ],
            )
            .map_err(fail)?;
            tx.commit().map_err(fail)?;
            Ok(Binding {
                key: key.clone(),
                contract: contract.to_owned(),
                kind,
                provider_ref: provider_ref.to_owned(),
                read_write,
                approved_bundle_sha256: bundle.to_owned(),
                approved_catalog_digest: catalog.to_owned(),
                approved_adapter_digest: adapter.to_owned(),
                generation: generation as u64,
                cas_rev: cas_rev as u64,
                updated_at: now,
            })
        })
    }

    /// Lets go of a View's every binding kept under another sidebar than
    /// `scope_key` (a View moved): each one generation higher, unbound, so a
    /// move back finds nothing bound. How many.
    pub fn unbind_elsewhere(&self, view: &str, scope_key: &str, now: i64) -> Result<usize, String> {
        self.with(|conn| {
            let gone = conn
                .execute(
                    "UPDATE view_contract_bindings SET provider_kind = 'unbound', provider_ref = '', bound_mode = 'read_only', generation = generation + 1, cas_rev = cas_rev + 1, updated_at = ?4
                     WHERE workspace_id = ?1 AND view_id = ?2 AND scope_key <> ?3 AND provider_kind <> 'unbound'",
                    params![pill_proto::WORKSPACE_KEY, view, scope_key, now],
                )
                .map_err(fail)?;
            Ok(gone)
        })
    }

    /// Lets go of a View's every binding under one sidebar (`scope_key`), a
    /// View moved away from it: each one generation higher, unbound, whatever
    /// sidebar the View sits on now. Bindings under every other sidebar
    /// stay. How many.
    pub fn unbind_scope(&self, view: &str, scope_key: &str, now: i64) -> Result<usize, String> {
        self.with(|conn| {
            let gone = conn
                .execute(
                    "UPDATE view_contract_bindings SET provider_kind = 'unbound', provider_ref = '', bound_mode = 'read_only', generation = generation + 1, cas_rev = cas_rev + 1, updated_at = ?4
                     WHERE workspace_id = ?1 AND view_id = ?2 AND scope_key = ?3 AND provider_kind <> 'unbound'",
                    params![pill_proto::WORKSPACE_KEY, view, scope_key, now],
                )
                .map_err(fail)?;
            Ok(gone)
        })
    }

    /// Removes every Kept-in-Pill row kept under `namespace`, in every
    /// sidebar, member's store and contract (a View deleted: its own
    /// namespace). How many.
    pub fn purge_namespace(&self, namespace: &str) -> Result<usize, String> {
        self.with(|conn| conn.execute("DELETE FROM view_contract_rows WHERE workspace_id = ?1 AND namespace = ?2", params![pill_proto::WORKSPACE_KEY, namespace]).map_err(fail))
    }

    /// One page of a shelf's rows past `after`, by id: at most `limit`, and
    /// whether more follow.
    pub fn rows(&self, shelf: &Shelf, after: Option<&str>, limit: usize) -> Result<(Vec<KeptRow>, bool), String> {
        self.with(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT row_id, row_rev, data_json FROM view_contract_rows
                     WHERE workspace_id = ?1 AND scope_key = ?2 AND contract = ?3 AND namespace = ?4 AND row_id > ?5
                     ORDER BY row_id LIMIT ?6",
                )
                .map_err(fail)?;
            let mut rows: Vec<KeptRow> = stmt
                .query_map(params![pill_proto::WORKSPACE_KEY, shelf.scope_key, shelf.contract, shelf.namespace, after.unwrap_or(""), (limit + 1) as i64], |row| {
                    let data: String = row.get(2)?;
                    Ok(KeptRow { id: row.get(0)?, rev: row.get::<_, i64>(1)? as u64, data: serde_json::from_str(&data).unwrap_or_default() })
                })
                .map_err(fail)?
                .collect::<Result<_, _>>()
                .map_err(fail)?;
            let more = rows.len() > limit;
            rows.truncate(limit);
            Ok((rows, more))
        })
    }

    pub fn row(&self, shelf: &Shelf, id: &str) -> Result<Option<KeptRow>, String> {
        self.with(|conn| {
            conn.query_row(
                "SELECT row_rev, data_json FROM view_contract_rows WHERE workspace_id = ?1 AND scope_key = ?2 AND contract = ?3 AND namespace = ?4 AND row_id = ?5",
                params![pill_proto::WORKSPACE_KEY, shelf.scope_key, shelf.contract, shelf.namespace, id],
                |row| {
                    let data: String = row.get(1)?;
                    Ok(KeptRow { id: id.to_owned(), rev: row.get::<_, i64>(0)? as u64, data: serde_json::from_str(&data).unwrap_or_default() })
                },
            )
            .optional()
            .map_err(fail)
        })
    }

    /// Writes a row by compare-and-set: `expected` its revision now (0: not
    /// there yet).
    pub fn put_row(&self, shelf: &Shelf, id: &str, expected: u64, data: &Map<String, Value>, by: &str, now: i64) -> Result<Put, String> {
        let text = serde_json::to_string(data).map_err(|err| err.to_string())?;
        self.with(|conn| {
            let tx = conn.transaction().map_err(fail)?;
            let had: Option<i64> = tx
                .query_row(
                    "SELECT row_rev FROM view_contract_rows WHERE workspace_id = ?1 AND scope_key = ?2 AND contract = ?3 AND namespace = ?4 AND row_id = ?5",
                    params![pill_proto::WORKSPACE_KEY, shelf.scope_key, shelf.contract, shelf.namespace, id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(fail)?;
            if had.unwrap_or(0) as u64 != expected {
                return Ok(Put::Stale);
            }
            if had.is_none() {
                let count: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM view_contract_rows WHERE workspace_id = ?1 AND scope_key = ?2 AND contract = ?3 AND namespace = ?4",
                        params![pill_proto::WORKSPACE_KEY, shelf.scope_key, shelf.contract, shelf.namespace],
                        |row| row.get(0),
                    )
                    .map_err(fail)?;
                if count as usize >= pill_proto::view_contracts::VIEW_CONTRACT_KEPT_ROWS_MOST {
                    return Ok(Put::Full);
                }
            }
            let rev = expected + 1;
            tx.execute(
                "INSERT INTO view_contract_rows (workspace_id, scope_key, contract, namespace, row_id, row_rev, data_json, updated_at, updated_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (workspace_id, scope_key, contract, namespace, row_id) DO UPDATE SET
                    row_rev = excluded.row_rev, data_json = excluded.data_json, updated_at = excluded.updated_at, updated_by = excluded.updated_by",
                params![pill_proto::WORKSPACE_KEY, shelf.scope_key, shelf.contract, shelf.namespace, id, rev as i64, text, now, by],
            )
            .map_err(fail)?;
            tx.commit().map_err(fail)?;
            Ok(Put::Done(KeptRow { id: id.to_owned(), rev, data: data.clone() }))
        })
    }

    /// Removes a row by compare-and-set: whether it was there at `expected`.
    pub fn remove_row(&self, shelf: &Shelf, id: &str, expected: u64) -> Result<bool, String> {
        self.with(|conn| {
            let gone = conn
                .execute(
                    "DELETE FROM view_contract_rows WHERE workspace_id = ?1 AND scope_key = ?2 AND contract = ?3 AND namespace = ?4 AND row_id = ?5 AND row_rev = ?6",
                    params![pill_proto::WORKSPACE_KEY, shelf.scope_key, shelf.contract, shelf.namespace, id, expected as i64],
                )
                .map_err(fail)?;
            Ok(gone == 1)
        })
    }

    /// A write's key, as kept: its payload's hash and what it answered.
    pub fn intent(&self, at: &IntentKey, now: i64) -> Result<Option<(String, Value)>, String> {
        self.with(|conn| {
            conn.execute("DELETE FROM view_contract_write_keys WHERE at < ?1", params![now - INTENT_KEEP_MS]).map_err(fail)?;
            conn.query_row(
                "SELECT payload_hash, result_json FROM view_contract_write_keys
                 WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5 AND generation = ?6 AND idem_key = ?7",
                params![pill_proto::WORKSPACE_KEY, at.scope_key, at.member, at.view, at.slot, at.generation as i64, at.key],
                |row| {
                    let text: String = row.get(1)?;
                    Ok((row.get(0)?, serde_json::from_str(&text).unwrap_or(Value::Null)))
                },
            )
            .optional()
            .map_err(fail)
        })
    }

    /// Reserves a write's key before it runs: false when it was taken
    /// meanwhile (a second send of the same key racing the first).
    pub fn reserve_intent(&self, at: &IntentKey, hash: &str, now: i64) -> Result<bool, String> {
        self.with(|conn| {
            let made = conn
                .execute(
                    "INSERT OR IGNORE INTO view_contract_write_keys (workspace_id, scope_key, member_id, view_id, slot, generation, idem_key, payload_hash, result_json, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![pill_proto::WORKSPACE_KEY, at.scope_key, at.member, at.view, at.slot, at.generation as i64, at.key, hash, "{\"ok\":false,\"code\":\"unknown_outcome\"}", now],
                )
                .map_err(fail)?;
            Ok(made == 1)
        })
    }

    /// What a reserved key's write answered.
    pub fn settle_intent(&self, at: &IntentKey, result: &Value) -> Result<(), String> {
        let text = serde_json::to_string(result).map_err(|err| err.to_string())?;
        self.with(|conn| {
            conn.execute(
                "UPDATE view_contract_write_keys SET result_json = ?8
                 WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5 AND generation = ?6 AND idem_key = ?7",
                params![pill_proto::WORKSPACE_KEY, at.scope_key, at.member, at.view, at.slot, at.generation as i64, at.key, text],
            )
            .map_err(fail)?;
            Ok(())
        })
    }

    /// Lets go of a reserved key whose write never ran (refused before it
    /// reached the store or provider for a passing reason): the same key
    /// is tried afresh once it can run.
    pub fn release_intent(&self, at: &IntentKey) -> Result<(), String> {
        self.with(|conn| {
            conn.execute(
                "DELETE FROM view_contract_write_keys WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5 AND generation = ?6 AND idem_key = ?7",
                params![pill_proto::WORKSPACE_KEY, at.scope_key, at.member, at.view, at.slot, at.generation as i64, at.key],
            )
            .map_err(fail)?;
            Ok(())
        })
    }
}

impl Store {
    /// Keeps a prepared write, letting go of any other still pending for
    /// the same member's slot of the same View (one at a time): the Inbox
    /// Asks of those let go, for the hub to withdraw.
    #[cfg(test)]
    pub fn put_intent(&self, intent: &PendingIntent) -> Result<Vec<String>, String> {
        match self.put_intent_capped(intent, None, 0)? {
            PutIntent::Done(superseded) => Ok(superseded),
            PutIntent::CapReached => Err("no cap was asked for".into()),
        }
    }

    /// `put_intent`, held to `max_open_asks` (m3): with one, in the
    /// same transaction as the write is kept, a View whose member has that
    /// many writes waiting on an Inbox Ask (unexpired at `now`) on its
    /// other slots already keeps nothing (`CapReached`). The slot's own
    /// pending write is not counted: this one takes its place.
    pub fn put_intent_capped(&self, intent: &PendingIntent, max_open_asks: Option<usize>, now: i64) -> Result<PutIntent, String> {
        let body = serde_json::to_string(&intent.body).map_err(|err| err.to_string())?;
        self.with(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(fail)?;
            if let Some(most) = max_open_asks {
                let open = Self::count_open_asks_other_slots(&tx, &intent.member, &intent.scope_key, &intent.view, &intent.slot, now)?;
                if open >= most {
                    return Ok(PutIntent::CapReached);
                }
            }
            let superseded: Vec<String> = {
                let mut stmt = tx
                    .prepare("SELECT ask_id FROM view_contract_intents WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5 AND state = 'pending' AND ask_id <> ''")
                    .map_err(fail)?;
                let asks = stmt.query_map(params![pill_proto::WORKSPACE_KEY, intent.scope_key, intent.member, intent.view, intent.slot], |row| row.get(0)).map_err(fail)?.collect::<Result<Vec<String>, _>>().map_err(fail)?;
                asks
            };
            tx.execute(
                "UPDATE view_contract_intents SET state = 'superseded', body_json = '{}' WHERE workspace_id = ?1 AND scope_key = ?2 AND member_id = ?3 AND view_id = ?4 AND slot = ?5 AND state = 'pending'",
                params![pill_proto::WORKSPACE_KEY, intent.scope_key, intent.member, intent.view, intent.slot],
            )
            .map_err(fail)?;
            tx.execute(
                "INSERT INTO view_contract_intents (workspace_id, intent_id, scope_key, member_id, view_id, slot, body_json, ask_id, expires_at, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending')",
                params![pill_proto::WORKSPACE_KEY, intent.id, intent.scope_key, intent.member, intent.view, intent.slot, body, intent.ask, intent.expires_at],
            )
            .map_err(fail)?;
            tx.commit().map_err(fail)?;
            Ok(PutIntent::Done(superseded))
        })
    }

    fn count_open_asks_other_slots(conn: &Connection, member: &str, scope_key: &str, view: &str, slot: &str, now: i64) -> Result<usize, String> {
        conn.query_row(
            "SELECT COUNT(*) FROM view_contract_intents WHERE workspace_id = ?1 AND member_id = ?2 AND view_id = ?3 AND state = 'pending' AND expires_at > ?4 AND ask_id <> ''
             AND NOT (scope_key = ?5 AND slot = ?6)",
            params![pill_proto::WORKSPACE_KEY, member, view, now, scope_key, slot],
            |row| row.get::<_, i64>(0),
        )
        .map(|n| n as usize)
        .map_err(fail)
    }

    /// How many prepared writes of a member's on one View wait on an Inbox
    /// Ask now on any slot but `(scope_key, slot)` (a prepare there takes
    /// the place of the one waiting).
    pub fn open_asks_other_slots(&self, member: &str, scope_key: &str, view: &str, slot: &str, now: i64) -> Result<usize, String> {
        self.with(|conn| Self::count_open_asks_other_slots(conn, member, scope_key, view, slot, now))
    }

    /// Every pending write past its time at `now`, `(intent, ask)` (ask
    /// empty: none), still pending: nothing changed. The hub takes their
    /// Asks back first and only then marks them expired
    /// ([`Self::mark_intents_expired`]), so a sweep cut short between the two
    /// finds them again. None of them can be taken or counted meanwhile:
    /// both read `expires_at > now`.
    pub fn expired_pending_intents(&self, now: i64) -> Result<Vec<(String, String)>, String> {
        self.with(|conn| {
            // Writes let go a day ago and more: gone, on a quiet hub too.
            // Never one still pending: its Ask is taken back first, below.
            conn.execute("DELETE FROM view_contract_intents WHERE expires_at < ?1 AND state <> 'pending'", params![now - INTENT_KEEP_MS]).map_err(fail)?;
            let mut stmt = conn.prepare_cached("SELECT intent_id, ask_id FROM view_contract_intents WHERE workspace_id = ?1 AND state = 'pending' AND expires_at <= ?2 ORDER BY intent_id").map_err(fail)?;
            let rows = stmt.query_map(params![pill_proto::WORKSPACE_KEY, now], |row| Ok((row.get(0)?, row.get(1)?))).map_err(fail)?.collect::<Result<Vec<(String, String)>, _>>().map_err(fail);
            rows
        })
    }

    /// Marks these pending writes expired, if they are still pending and
    /// past their time at `now`. How many.
    pub fn mark_intents_expired(&self, intents: &[String], now: i64) -> Result<usize, String> {
        if intents.is_empty() {
            return Ok(0);
        }
        self.with(|conn| {
            let tx = conn.transaction().map_err(fail)?;
            let mut marked = 0;
            for id in intents {
                marked += tx
                    .execute("UPDATE view_contract_intents SET state = 'expired', body_json = '{}' WHERE workspace_id = ?1 AND intent_id = ?2 AND state = 'pending' AND expires_at <= ?3", params![pill_proto::WORKSPACE_KEY, id, now])
                    .map_err(fail)?;
            }
            tx.commit().map_err(fail)?;
            Ok(marked)
        })
    }

    /// How many prepared writes of a member's on one View wait on an Inbox
    /// Ask now.
    pub fn open_asks(&self, member: &str, view: &str, now: i64) -> Result<usize, String> {
        self.with(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM view_contract_intents WHERE workspace_id = ?1 AND member_id = ?2 AND view_id = ?3 AND state = 'pending' AND expires_at > ?4 AND ask_id <> ''",
                params![pill_proto::WORKSPACE_KEY, member, view, now],
                |row| row.get::<_, i64>(0),
            )
            .map(|n| n as usize)
            .map_err(fail)
        })
    }

    /// Every write of a member's on one View (in one sidebar) still waiting
    /// on its Inbox Ask at `now`: pending, unexpired, its Ask never used.
    /// What a new lease on the View resumes; nothing is taken.
    pub fn waiting_on_asks(&self, member: &str, scope_key: &str, view: &str, now: i64) -> Result<Vec<PendingIntent>, String> {
        self.with(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT i.intent_id, i.slot, i.body_json, i.ask_id, i.expires_at FROM view_contract_intents i
                     WHERE i.workspace_id = ?1 AND i.member_id = ?2 AND i.scope_key = ?3 AND i.view_id = ?4 AND i.state = 'pending' AND i.expires_at > ?5 AND i.ask_id <> ''
                     AND NOT EXISTS (SELECT 1 FROM view_contract_consumed_asks c WHERE c.workspace_id = i.workspace_id AND c.ask_id = i.ask_id)
                     ORDER BY i.slot, i.intent_id",
                )
                .map_err(fail)?;
            let rows = stmt
                .query_map(params![pill_proto::WORKSPACE_KEY, member, scope_key, view, now], |row| {
                    let body: String = row.get(2)?;
                    Ok(PendingIntent { id: row.get(0)?, scope_key: scope_key.to_owned(), member: member.to_owned(), view: view.to_owned(), slot: row.get(1)?, body: serde_json::from_str(&body).unwrap_or(Value::Null), ask: row.get(3)?, expires_at: row.get(4)? })
                })
                .map_err(fail)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(fail);
            rows
        })
    }

    /// A pending write by its id, if it is `member`'s, still pending and
    /// not expired at `now`. Nothing is taken.
    pub fn pending_intent(&self, id: &str, member: &str, now: i64) -> Result<Option<PendingIntent>, String> {
        self.with(|conn| {
            conn.execute("DELETE FROM view_contract_intents WHERE expires_at < ?1 AND state <> 'pending'", params![now - INTENT_KEEP_MS]).map_err(fail)?;
            conn.query_row(
                "SELECT scope_key, view_id, slot, body_json, ask_id, expires_at FROM view_contract_intents
                 WHERE workspace_id = ?1 AND intent_id = ?2 AND member_id = ?3 AND state = 'pending' AND expires_at > ?4",
                params![pill_proto::WORKSPACE_KEY, id, member, now],
                |row| {
                    let body: String = row.get(3)?;
                    Ok(PendingIntent { id: id.to_owned(), scope_key: row.get(0)?, member: member.to_owned(), view: row.get(1)?, slot: row.get(2)?, body: serde_json::from_str(&body).unwrap_or(Value::Null), ask: row.get(4)?, expires_at: row.get(5)? })
                },
            )
            .optional()
            .map_err(fail)
        })
    }

    /// Takes a pending write, once, and with it its Inbox Ask, once ever:
    /// both or neither, in one transaction.
    pub fn take_intent(&self, id: &str, member: &str, now: i64) -> Result<Taken, String> {
        self.with(|conn| {
            let tx = conn.transaction().map_err(fail)?;
            let ask: Option<String> = tx
                .query_row(
                    "SELECT ask_id FROM view_contract_intents WHERE workspace_id = ?1 AND intent_id = ?2 AND member_id = ?3 AND state = 'pending' AND expires_at > ?4",
                    params![pill_proto::WORKSPACE_KEY, id, member, now],
                    |row| row.get(0),
                )
                .optional()
                .map_err(fail)?;
            let Some(ask) = ask else { return Ok(Taken::Gone) };
            if !ask.is_empty() {
                let made = tx.execute("INSERT OR IGNORE INTO view_contract_consumed_asks (workspace_id, ask_id, intent_id, at) VALUES (?1, ?2, ?3, ?4)", params![pill_proto::WORKSPACE_KEY, ask, id, now]).map_err(fail)?;
                if made != 1 {
                    return Ok(Taken::AskUsed);
                }
            }
            let taken = tx.execute("UPDATE view_contract_intents SET state = 'used', body_json = '{}' WHERE workspace_id = ?1 AND intent_id = ?2 AND state = 'pending'", params![pill_proto::WORKSPACE_KEY, id]).map_err(fail)?;
            if taken != 1 {
                return Ok(Taken::Gone);
            }
            tx.commit().map_err(fail)?;
            Ok(Taken::Done)
        })
    }

    /// The View of an intent of `member`'s that waited on an Inbox Ask and
    /// was taken (run, or tried) already: none for one never gated, still
    /// pending, let go unrun, or another member's.
    pub fn used_inbox_intent_view(&self, id: &str, member: &str) -> Result<Option<String>, String> {
        self.with(|conn| {
            conn.query_row(
                "SELECT view_id FROM view_contract_intents WHERE workspace_id = ?1 AND intent_id = ?2 AND member_id = ?3 AND state = 'used' AND ask_id <> ''",
                params![pill_proto::WORKSPACE_KEY, id, member],
                |row| row.get(0),
            )
            .optional()
            .map_err(fail)
        })
    }

    /// Lets go of a pending write unrun (cancelled): never taken after.
    /// Its Inbox Ask (empty: none) when it was pending; none otherwise.
    pub fn cancel_intent(&self, id: &str, member: &str) -> Result<Option<String>, String> {
        self.with(|conn| {
            let tx = conn.transaction().map_err(fail)?;
            let ask: Option<String> = tx
                .query_row("SELECT ask_id FROM view_contract_intents WHERE workspace_id = ?1 AND intent_id = ?2 AND member_id = ?3 AND state = 'pending'", params![pill_proto::WORKSPACE_KEY, id, member], |row| row.get(0))
                .optional()
                .map_err(fail)?;
            if ask.is_some() {
                tx.execute("UPDATE view_contract_intents SET state = 'cancelled', body_json = '{}' WHERE workspace_id = ?1 AND intent_id = ?2", params![pill_proto::WORKSPACE_KEY, id]).map_err(fail)?;
            }
            tx.commit().map_err(fail)?;
            Ok(ask)
        })
    }

    /// Whether an Inbox Ask was used for a write already.
    pub fn ask_used(&self, ask: &str) -> Result<bool, String> {
        self.with(|conn| {
            conn.query_row("SELECT 1 FROM view_contract_consumed_asks WHERE workspace_id = ?1 AND ask_id = ?2", params![pill_proto::WORKSPACE_KEY, ask], |_| Ok(()))
                .optional()
                .map(|found| found.is_some())
                .map_err(fail)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-view-contracts-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_binding_rises_in_generation_and_rows_are_compare_and_set() {
        let dir = temp();
        let store = Store::at(&dir);
        let key = BindingKey { scope_key: "project:prj_1".into(), member: "mem_1".into(), view: "spg_1".into(), slot: "tasks".into() };
        assert_eq!(store.binding(&key).unwrap(), None);
        let one = store.put_binding(&key, "work.items@1", ProviderKind::KeptInPill, "project_store:default", true, "sha256:a", "sha256:c", "", 1).unwrap();
        let two = store.put_binding(&key, "work.items@1", ProviderKind::Unbound, "", false, "sha256:a", "sha256:c", "", 2).unwrap();
        assert_eq!((one.generation, two.generation), (1, 2));
        assert_eq!(store.binding(&key).unwrap().unwrap().kind, ProviderKind::Unbound);
        let shelf = Shelf { scope_key: "project:prj_1".into(), contract: "work.items@1".into(), namespace: "default".into() };
        let data: Map<String, Value> = json!({ "title": "Ship", "state": "open" }).as_object().unwrap().clone();
        let Put::Done(row) = store.put_row(&shelf, "w1", 0, &data, "thr_1", 1).unwrap() else { panic!("made") };
        assert_eq!(row.rev, 1);
        assert_eq!(store.put_row(&shelf, "w1", 0, &data, "thr_1", 1).unwrap(), Put::Stale, "made already: 0 no longer holds");
        assert!(matches!(store.put_row(&shelf, "w1", 1, &data, "mem_1", 2).unwrap(), Put::Done(_)));
        assert!(matches!(store.put_row(&shelf, "a0", 0, &data, "thr_1", 1).unwrap(), Put::Done(_)));
        let (page, more) = store.rows(&shelf, None, 1).unwrap();
        assert_eq!((page[0].id.as_str(), more), ("a0", true));
        let (page, more) = store.rows(&shelf, Some("a0"), 5).unwrap();
        assert_eq!((page.len(), page[0].rev, more), (1, 2, false));
        // Another shelf reads none of it.
        let other = Shelf { scope_key: "project:prj_2".into(), ..shelf.clone() };
        assert!(store.rows(&other, None, 5).unwrap().0.is_empty());
        assert!(!store.remove_row(&shelf, "w1", 1).unwrap());
        assert!(store.remove_row(&shelf, "w1", 2).unwrap());
        // A key taken once at a generation; its answer kept; another
        // generation (a rebind) is another place for it.
        let at = IntentKey { scope_key: "project:prj_1".into(), member: "mem_1".into(), view: "spg_1".into(), slot: "tasks".into(), generation: 1, key: "k".into() };
        assert!(store.reserve_intent(&at, "h", 1).unwrap());
        assert!(!store.reserve_intent(&at, "h", 1).unwrap());
        store.settle_intent(&at, &json!({ "ok": true })).unwrap();
        assert_eq!(store.intent(&at, 2).unwrap(), Some(("h".into(), json!({ "ok": true }))));
        let next = IntentKey { generation: 2, ..at.clone() };
        assert_eq!(store.intent(&next, 2).unwrap(), None);
        assert!(store.reserve_intent(&next, "h", 2).unwrap());
        store.release_intent(&next).unwrap();
        assert_eq!(store.intent(&next, 2).unwrap(), None, "released: tried afresh");
        assert_eq!(store.intent(&at, 2 + INTENT_KEEP_MS).unwrap(), None, "a day on, let go");
        // A move lets go of the View's bindings under its old sidebar.
        assert_eq!(store.unbind_elsewhere("spg_1", "project:prj_9", 3).unwrap(), 0, "already unbound");
        store.put_binding(&key, "work.items@1", ProviderKind::KeptInPill, "project_store:default", true, "sha256:a", "sha256:c", "", 4).unwrap();
        assert_eq!(store.unbind_elsewhere("spg_1", "project:prj_1", 5).unwrap(), 0, "its own sidebar's stays");
        assert_eq!(store.unbind_elsewhere("spg_1", "project:prj_9", 5).unwrap(), 1);
        let after = store.binding(&key).unwrap().unwrap();
        assert_eq!((after.kind, after.generation), (ProviderKind::Unbound, 4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// F3: a prepared write is one member's, one at a time per slot, taken
    /// once; its Inbox Ask is used once ever, even by another intent.
    #[test]
    fn intents_are_single_use_and_their_asks_are_never_replayed() {
        let dir = temp();
        let store = Store::at(&dir);
        let intent = |id: &str, ask: &str| PendingIntent { id: id.into(), scope_key: "home".into(), member: "mem_1".into(), view: "spg_1".into(), slot: "tasks".into(), body: json!({ "op": "set_state" }), ask: ask.into(), expires_at: 100 };
        assert!(store.put_intent(&intent("vci_a", "")).unwrap().is_empty());
        assert!(store.pending_intent("vci_a", "mem_1", 10).unwrap().is_some());
        assert!(store.pending_intent("vci_a", "mem_2", 10).unwrap().is_none(), "another member's: none");
        assert!(store.pending_intent("vci_a", "mem_1", 100).unwrap().is_none(), "expired");
        // A second prepared for the same slot supersedes the first.
        assert!(store.put_intent(&intent("vci_b", "ask_1")).unwrap().is_empty(), "the one it supersedes waits on no ask");
        assert_eq!(store.take_intent("vci_a", "mem_1", 10).unwrap(), Taken::Gone);
        assert_eq!(store.take_intent("vci_b", "mem_2", 10).unwrap(), Taken::Gone, "another member's");
        assert_eq!(store.take_intent("vci_b", "mem_1", 10).unwrap(), Taken::Done);
        assert_eq!(store.take_intent("vci_b", "mem_1", 10).unwrap(), Taken::Gone, "once");
        assert!(store.ask_used("ask_1").unwrap());
        // The same ask bound to another intent is never used again.
        store.put_intent(&intent("vci_c", "ask_1")).unwrap();
        assert_eq!(store.take_intent("vci_c", "mem_1", 10).unwrap(), Taken::AskUsed);
        assert!(store.pending_intent("vci_c", "mem_1", 10).unwrap().is_some(), "refused whole: nothing taken");
        assert_eq!(store.open_asks("mem_1", "spg_1", 10).unwrap(), 1);
        assert_eq!(store.put_intent(&intent("vci_d", "ask_2")).unwrap(), vec!["ask_1".to_owned()], "superseded: its ask said, to withdraw");
        assert_eq!(store.cancel_intent("vci_c", "mem_1").unwrap(), None, "superseded already");
        assert_eq!(store.cancel_intent("vci_d", "mem_1").unwrap(), Some("ask_2".to_owned()));
        assert_eq!(store.take_intent("vci_d", "mem_1", 10).unwrap(), Taken::Gone, "cancelled: never taken");
        assert_eq!(store.open_asks("mem_1", "spg_1", 10).unwrap(), 0);
        store.put_intent(&intent("vci_e", "ask_3")).unwrap();
        assert!(store.expired_pending_intents(50).unwrap().is_empty(), "not yet");
        let due = store.expired_pending_intents(100).unwrap();
        assert_eq!(due, vec![("vci_e".to_owned(), "ask_3".to_owned())]);
        // Read, not changed: a sweep cut short here finds it again.
        assert_eq!(store.expired_pending_intents(100).unwrap(), due);
        assert_eq!(store.mark_intents_expired(&["vci_e".to_owned()], 50).unwrap(), 0, "not past its time at 50");
        assert_eq!(store.mark_intents_expired(&["vci_e".to_owned()], 100).unwrap(), 1);
        assert!(store.expired_pending_intents(100).unwrap().is_empty(), "marked: never found again");
        assert_eq!(store.mark_intents_expired(&["vci_e".to_owned()], 100).unwrap(), 0, "once");
        assert!(store.pending_intent("vci_e", "mem_1", 10).unwrap().is_none(), "expired: never taken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a new lease resumes: the member's writes on that View (in that
    /// sidebar) still waiting on an unused Inbox Ask, never one with none,
    /// expired, taken, cancelled, another member's or another View's.
    #[test]
    fn writes_waiting_on_asks_are_the_members_own_on_that_view_alone() {
        let dir = temp();
        let store = Store::at(&dir);
        let intent = |id: &str, member: &str, view: &str, slot: &str, ask: &str| PendingIntent { id: id.into(), scope_key: "home".into(), member: member.into(), view: view.into(), slot: slot.into(), body: json!({ "op": "set_state" }), ask: ask.into(), expires_at: 100 };
        store.put_intent(&intent("vci_host", "mem_1", "spg_1", "a", "")).unwrap();
        store.put_intent(&intent("vci_b", "mem_1", "spg_1", "b", "ask_b")).unwrap();
        store.put_intent(&intent("vci_c", "mem_1", "spg_1", "c", "ask_c")).unwrap();
        store.put_intent(&intent("vci_d", "mem_1", "spg_1", "d", "ask_d")).unwrap();
        store.put_intent(&intent("vci_other", "mem_2", "spg_1", "b", "ask_o")).unwrap();
        store.put_intent(&intent("vci_view", "mem_1", "spg_2", "b", "ask_v")).unwrap();
        let ids = |now: i64| store.waiting_on_asks("mem_1", "home", "spg_1", now).unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(10), ["vci_b", "vci_c", "vci_d"]);
        assert_eq!(store.waiting_on_asks("mem_1", "project:prj_1", "spg_1", 10).unwrap(), vec![], "another sidebar's: none");
        let found = store.waiting_on_asks("mem_1", "home", "spg_1", 10).unwrap();
        assert_eq!((found[0].ask.as_str(), found[0].slot.as_str(), found[0].body["op"].as_str()), ("ask_b", "b", Some("set_state")));
        assert_eq!(store.take_intent("vci_b", "mem_1", 10).unwrap(), Taken::Done);
        assert_eq!(store.cancel_intent("vci_c", "mem_1").unwrap(), Some("ask_c".to_owned()));
        assert_eq!(ids(10), ["vci_d"], "taken and cancelled: never resumed");
        // Its Ask used by another write already: never resumed either.
        store.put_intent(&intent("vci_e", "mem_1", "spg_1", "e", "ask_b")).unwrap();
        assert_eq!(ids(10), ["vci_d"]);
        assert!(ids(100).is_empty(), "past its time");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// m3: the open-ask cap counts a View's other slots alone (a prepare on
    /// a slot that waits already takes its place), the expired never, and
    /// is held inside the transaction that keeps the write.
    #[test]
    fn the_open_ask_cap_counts_other_slots_alone_and_holds_in_the_transaction() {
        let dir = temp();
        let store = Store::at(&dir);
        let intent = |id: &str, slot: &str, ask: &str, expires_at: i64| PendingIntent { id: id.into(), scope_key: "home".into(), member: "mem_1".into(), view: "spg_1".into(), slot: slot.into(), body: json!({}), ask: ask.into(), expires_at };
        for (n, slot) in ["t1", "t2", "t3"].iter().enumerate() {
            let kept = store.put_intent_capped(&intent(&format!("vci_{n}"), slot, &format!("ask_{n}"), 100), Some(3), 10).unwrap();
            assert_eq!(kept, PutIntent::Done(Vec::new()), "{slot}");
        }
        assert_eq!(store.open_asks("mem_1", "spg_1", 10).unwrap(), 3);
        assert_eq!(store.open_asks_other_slots("mem_1", "home", "spg_1", "t1", 10).unwrap(), 2, "its own slot not counted");
        assert_eq!(store.open_asks_other_slots("mem_1", "home", "spg_1", "t4", 10).unwrap(), 3);
        assert_eq!(store.open_asks_other_slots("mem_1", "project:prj_1", "spg_1", "t1", 10).unwrap(), 3, "another sidebar's slot of the same name is another slot");
        assert_eq!(store.open_asks_other_slots("mem_2", "home", "spg_1", "t4", 10).unwrap(), 0, "another member's");
        // Prepared again on a slot that waits: it takes that one's place.
        assert_eq!(store.put_intent_capped(&intent("vci_again", "t2", "ask_again", 100), Some(3), 10).unwrap(), PutIntent::Done(vec!["ask_1".to_owned()]));
        // A fourth slot: nothing kept, nothing superseded.
        assert_eq!(store.put_intent_capped(&intent("vci_4", "t4", "ask_4", 100), Some(3), 10).unwrap(), PutIntent::CapReached);
        assert!(store.pending_intent("vci_4", "mem_1", 10).unwrap().is_none(), "never kept");
        assert_eq!(store.open_asks("mem_1", "spg_1", 10).unwrap(), 3);
        // Uncapped (a write the host's sheet alone confirms) is kept.
        assert!(matches!(store.put_intent_capped(&intent("vci_5", "t5", "", 100), None, 10).unwrap(), PutIntent::Done(_)));
        // Past their time, they count for nothing.
        assert_eq!(store.open_asks_other_slots("mem_1", "home", "spg_1", "t4", 100).unwrap(), 0);
        assert!(matches!(store.put_intent_capped(&intent("vci_6", "t4", "ask_6", 200), Some(3), 100).unwrap(), PutIntent::Done(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M-C: a deleted View's own namespace goes from every sidebar, member's
    /// store and contract; the shared `default` rows and every other View's
    /// stay.
    #[test]
    fn purge_namespace_removes_one_views_rows_everywhere_and_nothing_else() {
        let dir = temp();
        let store = Store::at(&dir);
        let data: Map<String, Value> = json!({ "key": "theme", "value": "dark" }).as_object().unwrap().clone();
        let shelf = |scope: &str, contract: &str, namespace: &str| Shelf { scope_key: scope.into(), contract: contract.into(), namespace: namespace.into() };
        let mine = [
            shelf("project:prj_1", "storage.kv@1", "spg_one"),
            shelf("project:prj_1", "storage.table@1", "spg_one"),
            shelf("member:mem_1@project:prj_1", "storage.kv@1", "spg_one"),
            shelf("member:mem_2@project:prj_1", "work.items@1", "spg_one"),
            shelf("member:mem_1", "storage.kv@1", "spg_one"),
        ];
        let kept = [shelf("project:prj_1", "storage.kv@1", "spg_two"), shelf("member:mem_1@project:prj_1", "storage.kv@1", "spg_two"), shelf("project:prj_1", "work.items@1", "default"), shelf("project:prj_1", "storage.kv@1", "default")];
        for at in mine.iter().chain(kept.iter()) {
            for id in ["r1", "r2"] {
                assert!(matches!(store.put_row(at, id, 0, &data, "thr_1", 1).unwrap(), Put::Done(_)));
            }
        }
        assert_eq!(store.purge_namespace("spg_one").unwrap(), mine.len() * 2);
        for at in &mine {
            assert!(store.rows(at, None, 10).unwrap().0.is_empty(), "{at:?} purged");
        }
        for at in &kept {
            assert_eq!(store.rows(at, None, 10).unwrap().0.len(), 2, "{at:?} kept");
        }
        assert_eq!(store.purge_namespace("spg_one").unwrap(), 0, "once gone, nothing more");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M-D: a View moved away from a sidebar lets go of its bindings there
    /// alone, each one generation (and revision) higher.
    #[test]
    fn unbind_scope_unbinds_one_sidebars_bindings_of_one_view_alone() {
        let dir = temp();
        let store = Store::at(&dir);
        let key = |scope: &str, member: &str, view: &str, slot: &str| BindingKey { scope_key: scope.into(), member: member.into(), view: view.into(), slot: slot.into() };
        let bind = |k: &BindingKey| store.put_binding(k, "work.items@1", ProviderKind::KeptInPill, "project_store:default", true, "sha256:a", "sha256:c", "", 1).unwrap();
        let a1 = key("project:prj_a", "mem_1", "spg_1", "tasks");
        let a2 = key("project:prj_a", "mem_2", "spg_1", "notes");
        let b1 = key("project:prj_b", "mem_1", "spg_1", "tasks");
        let other = key("project:prj_a", "mem_1", "spg_2", "tasks");
        for k in [&a1, &a2, &b1, &other] {
            bind(k);
        }
        bind(&a1);
        assert_eq!(store.binding(&a1).unwrap().unwrap().generation, 2);
        assert_eq!(store.unbind_scope("spg_1", "project:prj_a", 7).unwrap(), 2);
        let after = store.binding(&a1).unwrap().unwrap();
        assert_eq!((after.kind, after.generation, after.cas_rev, after.updated_at, after.read_write, after.provider_ref.as_str()), (ProviderKind::Unbound, 3, 3, 7, false, ""));
        assert_eq!(store.binding(&a2).unwrap().unwrap().kind, ProviderKind::Unbound);
        for k in [&b1, &other] {
            let kept = store.binding(k).unwrap().unwrap();
            assert_eq!((kept.kind, kept.generation), (ProviderKind::KeptInPill, 1), "{k:?} kept");
        }
        assert_eq!(store.unbind_scope("spg_1", "project:prj_a", 8).unwrap(), 0, "already unbound: no generation spent");
        assert_eq!(store.binding(&a1).unwrap().unwrap().generation, 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M3: a write's rows (`before`/`after` in its body) are kept only while
    /// it is pending: cleared as it is used, cancelled, expired or
    /// superseded; and a write let go a day ago and more is purged by the
    /// sweep, on a quiet hub too. P2-1: a used Inbox write is found by its
    /// own member alone, never a host-confirmed or cancelled one.
    #[test]
    fn a_writes_rows_live_while_it_is_pending_and_old_writes_are_purged() {
        let dir = temp();
        let store = Store::at(&dir);
        let body = json!({ "op": "set_state", "before": { "id": "I_1", "state": "open" }, "after": { "id": "I_1", "state": "done" } });
        let intent = |id: &str, slot: &str, ask: &str, expires_at: i64| PendingIntent { id: id.into(), scope_key: "home".into(), member: "mem_1".into(), view: "spg_1".into(), slot: slot.into(), body: body.clone(), ask: ask.into(), expires_at };
        let row = |id: &str| -> Option<(String, String)> {
            store
                .with(|conn| conn.query_row("SELECT state, body_json FROM view_contract_intents WHERE intent_id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(fail))
                .unwrap()
        };
        store.put_intent(&intent("vci_used", "a", "ask_a", 100)).unwrap();
        store.put_intent(&intent("vci_cancel", "b", "ask_b", 100)).unwrap();
        store.put_intent(&intent("vci_old", "c", "ask_c", 100)).unwrap();
        store.put_intent(&intent("vci_late", "d", "ask_d", 20)).unwrap();
        store.put_intent(&intent("vci_host", "e", "", 100)).unwrap();
        assert!(row("vci_used").unwrap().1.contains("\"before\""), "pending: its rows kept");
        assert_eq!(store.take_intent("vci_used", "mem_1", 10).unwrap(), Taken::Done);
        assert_eq!(store.take_intent("vci_host", "mem_1", 10).unwrap(), Taken::Done);
        store.cancel_intent("vci_cancel", "mem_1").unwrap();
        store.put_intent(&intent("vci_new", "c", "ask_n", 100)).unwrap();
        let due: Vec<String> = store.expired_pending_intents(30).unwrap().into_iter().map(|(id, _)| id).collect();
        assert_eq!(due, ["vci_late"]);
        assert_eq!(store.mark_intents_expired(&due, 30).unwrap(), 1);
        for (id, state) in [("vci_used", "used"), ("vci_cancel", "cancelled"), ("vci_old", "superseded"), ("vci_late", "expired"), ("vci_host", "used")] {
            assert_eq!(row(id), Some((state.to_owned(), "{}".to_owned())), "{id}: its rows cleared as it left pending");
        }
        assert!(row("vci_new").unwrap().1.contains("\"after\""), "still pending: kept");
        // A used Inbox write is found by its own member alone.
        assert_eq!(store.used_inbox_intent_view("vci_used", "mem_1").unwrap().as_deref(), Some("spg_1"));
        assert_eq!(store.used_inbox_intent_view("vci_used", "mem_2").unwrap(), None, "another member's");
        assert_eq!(store.used_inbox_intent_view("vci_host", "mem_1").unwrap(), None, "host-confirmed");
        assert_eq!(store.used_inbox_intent_view("vci_cancel", "mem_1").unwrap(), None, "cancelled");
        assert_eq!(store.used_inbox_intent_view("vci_new", "mem_1").unwrap(), None, "still pending");
        // The sweep a day on purges every write past its time a day ago.
        assert!(store.expired_pending_intents(100 + INTENT_KEEP_MS).unwrap().iter().any(|(id, _)| id == "vci_new"), "due: still told");
        assert_eq!(row("vci_late"), None, "purged");
        assert_eq!(row("vci_used"), Some(("used".to_owned(), "{}".to_owned())), "not yet a day past its time");
        assert_eq!(store.mark_intents_expired(&["vci_new".to_owned()], 100 + INTENT_KEEP_MS).unwrap(), 1);
        store.expired_pending_intents(101 + INTENT_KEEP_MS).unwrap();
        for id in ["vci_used", "vci_cancel", "vci_old", "vci_host", "vci_new"] {
            assert_eq!(row(id), None, "{id}: purged");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pending_write_long_past_its_time_is_told_before_it_is_purged() {
        let dir = temp();
        let store = Store::at(&dir);
        let body = json!({ "op": "set_state", "before": { "id": "I_1", "state": "open" }, "after": { "id": "I_1", "state": "done" } });
        let exists = |id: &str| -> bool {
            store.with(|conn| conn.query_row("SELECT 1 FROM view_contract_intents WHERE intent_id = ?1", params![id], |_| Ok(())).optional().map_err(fail)).unwrap().is_some()
        };
        store.put_intent(&PendingIntent { id: "vci_quiet".into(), scope_key: "home".into(), member: "mem_1".into(), view: "spg_1".into(), slot: "a".into(), body, ask: "ask_q".into(), expires_at: 100 }).unwrap();
        // A hub quiet for more than a day past its time: no read purges it.
        let late = 101 + INTENT_KEEP_MS;
        assert_eq!(store.pending_intent("vci_quiet", "mem_1", late).unwrap(), None, "past its time: not takeable");
        assert!(exists("vci_quiet"), "still pending: not purged by a read");
        assert_eq!(store.expired_pending_intents(late).unwrap(), [("vci_quiet".to_owned(), "ask_q".to_owned())], "still told, its Ask with it");
        assert!(exists("vci_quiet"), "told, not yet marked: kept");
        // Marked expired once its Ask is taken back: purged on the next sweep.
        assert_eq!(store.mark_intents_expired(&["vci_quiet".to_owned()], late).unwrap(), 1);
        assert!(store.expired_pending_intents(late).unwrap().is_empty());
        assert!(!exists("vci_quiet"), "no longer pending: purged");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
