//! What only the hub may read: each thread's token, the secrets, and the
//! key a local caller shows; and, read from the record, the nodes and
//! devices that are paired, which a hello and a client's token are checked
//! against.
//!
//! None of this can live in a row of the record, because clients hold copies
//! of those rows. It is one small SQLite file that only the hub's user can
//! open. A node's key is never kept: its row holds a digest, and a hello is
//! checked against the digest.
//!
//! Every secret and every thread's token in it is sealed at rest
//! (XChaCha20-Poly1305, see [`seal`]) under a master key that is not in the
//! file (see [`kek`]): a secret bound to its name and version, a token to its
//! thread, with the token's digest kept beside it. A plain value, a value cut
//! short, sealed under another key or moved to another row is refused, never
//! read as it is.

pub mod authored;
pub mod claims;
pub mod kek;
pub mod os_store;
pub mod seal;
pub mod synced;
pub mod vault_lock;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use pill_proto::api::PILL_ROUTER_SECRET_NAME;
use pill_proto::{DeviceId, MemberId, Millis, NodeId, PageAuthBundle, PageAuthKind, PageAuthScope, PageAuthStatus, ProjectId, SidebarPageId, ThreadId, PAGE_AUTH_PER_MEMBER_MOST};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::vault_unlock::Place;

pub use seal::Kek;

/// Who a secret kept answering a `secret` part is kept for (Track 3, R1):
/// the project that asked for it (`scope: project`, or a sealed
/// compartment's project), or the workspace outside every sealed
/// compartment (`scope: workspace`). Kept with the secret itself in
/// `keys.db` (`secret_meta`), never on the answer alone, so taking the
/// answer back never leaves the secret unowned (reached by every open
/// project and routine). Dropped with the secret.
///
/// Home is kept as a project no thread is in ([`HOME_KEPT_AS`]), never as a
/// word of its own: a hub from before Home owned any reads an owner it does
/// not know as none, and would open the secret to every open project. Put
/// back in front of this file, it keeps Home's from everyone instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretOwner {
    Workspace,
    /// Home's alone: work in no project, outside every sealed compartment
    /// (AVW-1).
    Home,
    Project(ProjectId),
}

/// Home as `keys.db` keeps it: the project of the id no project is ever
/// given (its time and its chance all zero).
const HOME_KEPT_AS: &str = "project:prj_00000000000000000000000000";

impl SecretOwner {
    /// Who it is kept for, as a refusal tells the member: `workspace`,
    /// `home`, or `project:<id>`.
    pub fn said(&self) -> String {
        match self {
            SecretOwner::Home => "home".to_owned(),
            kept => kept.text(),
        }
    }

    /// As it is kept.
    fn text(&self) -> String {
        match self {
            SecretOwner::Workspace => "workspace".to_owned(),
            SecretOwner::Home => HOME_KEPT_AS.to_owned(),
            SecretOwner::Project(project) => format!("project:{project}"),
        }
    }

    /// One kept, or named by a caller, by its words: `project:` and the id
    /// Home is kept as is no project's.
    pub(crate) fn of_project(id: &str) -> Option<SecretOwner> {
        ProjectId::parse(id).ok().map(SecretOwner::Project).filter(|owner| owner.text() != HOME_KEPT_AS)
    }

    fn read(text: &str) -> Option<SecretOwner> {
        match text {
            "workspace" => Some(SecretOwner::Workspace),
            "home" | HOME_KEPT_AS => Some(SecretOwner::Home),
            _ => text.strip_prefix("project:").and_then(SecretOwner::of_project),
        }
    }
}

/// What is noted of a typed vault secret beside its sealed value (VC-1):
/// its kind, its label and its safe metadata (a card's brand, last four
/// and expiry; never its number or code).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    pub kind: pill_proto::vault::SecretKind,
    pub label: Option<String>,
    pub meta: Option<serde_json::Value>,
}

impl Typed {
    fn read(kind: Option<String>, label: Option<String>, meta: Option<String>) -> Typed {
        Typed {
            kind: kind.as_deref().and_then(pill_proto::vault::SecretKind::parse).unwrap_or_default(),
            label,
            meta: meta.and_then(|text| serde_json::from_str(&text).ok()),
        }
    }
}

/// A node that has been paired.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Paired {
    pub id: NodeId,
    pub name: String,
    /// `sha256:` and the digest of the node's key, in hex.
    pub public_key: String,
    pub revoked: bool,
    pub paired_at: Millis,
}

/// What became of a hello.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admit {
    Yes { name: String },
    Unpaired,
    Revoked,
    WrongKey,
}

impl Admit {
    pub fn reason(&self) -> &'static str {
        match self {
            Admit::Yes { .. } => "paired",
            Admit::Unpaired => "this node is not paired",
            Admit::Revoked => "this node's access was removed",
            Admit::WrongKey => "the key is not this node's",
        }
    }
}

/// A device's push registration, opened: its token and its key, for the
/// one push being sent. Never printed.
pub struct DevicePush {
    pub device: DeviceId,
    pub member: MemberId,
    pub provider: pill_proto::notifications::PushProvider,
    pub environment: pill_proto::notifications::PushEnvironment,
    pub topic: Option<String>,
    pub push_key_id: String,
    pub token: zeroize::Zeroizing<String>,
    pub public_key: [u8; 32],
    pub updated_at: Millis,
}

impl std::fmt::Debug for DevicePush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DevicePush").field("device", &self.device).field("provider", &self.provider).field("push_key_id", &self.push_key_id).finish_non_exhaustive()
    }
}

/// A member's device that has been paired: a client of the feed.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct PairedDevice {
    pub id: DeviceId,
    pub name: String,
    /// `sha256:` and the digest of the device's token, in hex.
    pub public_key: String,
    /// The member who paired it, and whose device it is.
    pub member: MemberId,
    pub revoked: bool,
    pub paired_at: Millis,
}

pub struct Keys {
    conn: Mutex<Connection>,
    /// The record's nodes and devices, as the hub last read them: a hello
    /// and a client's token are checked against these.
    nodes: RwLock<HashMap<NodeId, Paired>>,
    devices: RwLock<HashMap<DeviceId, PairedDevice>>,
    /// Whether `nodes` and `devices` are the record's as last read: false
    /// until the first read, and again after a read that failed, when a
    /// node or a device paired since may be missing from them.
    current: AtomicBool,
    /// Held across each read of the record's nodes and devices and its
    /// store into `nodes` and `devices`: reads land in the order they
    /// began, so one begun before a pairing or a revoke never lands after
    /// the read that followed it.
    reading: tokio::sync::Mutex<()>,
    /// Held to write while pill-router's key and its address change
    /// together (`pill_router.connect` and `.update`: the key is kept here
    /// before the record takes the address, and put back where it refuses),
    /// and while a disconnect lets the key go; to read by what needs the two
    /// as one ([`crate::pill_router::connected`]) and before a key is sent.
    /// Whatever a change cut short leaves, each reader is given the key only
    /// for the address it was kept for ([`Keys::try_pill_router_key`]).
    pub(crate) pill_router_change: Arc<tokio::sync::RwLock<()>>,
    /// What this file held of pairings before the record kept them: moved
    /// into the record once, at start.
    earlier: (Vec<Paired>, Vec<PairedDevice>),
    local_key: zeroize::Zeroizing<String>,
    /// The master key every secret and token is sealed under.
    kek: Kek,
    /// Told the name of each secret kept, changed or let go, once it is
    /// written ([`Keys::on_secret_change`]). Never its value.
    secret_watchers: Mutex<Vec<SecretWatcher>>,
    /// Told each change of a member's sign-ins for Views, once it is
    /// written ([`Keys::on_page_auth_change`]), by the name each was kept
    /// under. Never a value.
    page_auth_watchers: Mutex<Vec<(&'static str, PageAuthWatcher)>>,
    /// Held to write while the Vault password is set, changed or turned off,
    /// and to read from before a locked item is written over to the change
    /// it is for being settled ([`Keys::undo_write`]): a row held over a new
    /// key opens nothing, and the item in it would be lost. A hub move takes
    /// it once its record is frozen, so no change of the password is under
    /// way as `keys.db` is copied. An ask's answer is the one such write: a
    /// key the hub keeps for itself (dictation's, a provider's,
    /// pill-router's) is never locked. What is read and written in one
    /// transaction of `keys.db` (an agent's write, an earlier version put
    /// back) needs none for the key, which is changed in one too, before it
    /// or after; those and the owner's own (`secret.save`, `secret.delete`,
    /// `secret.set_owner`) read it for the move's sake alone
    /// ([`crate::way_in::WayIn::vault_writing`]).
    /// Never taken by what may run under it (a yes finished as an ask is
    /// answered): it would wait for itself behind a change of the key.
    pub(crate) vault_rekey: tokio::sync::RwLock<()>,
    /// What the Vault password has unlocked now (VP-1): one item for one
    /// use by one thread, and Settings while it is open. In memory alone.
    pub(crate) unlocks: crate::vault_unlock::Unlocks,
}

/// What one approval was used for so far ([`Keys::approved_use`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ApprovedUse {
    /// When the first of its uses was sent, those given back apart: says
    /// nothing while `count` is 0.
    pub first_at: Millis,
    /// Its uses, each from right before it is sent: one under way as the hub
    /// stops stays counted.
    pub count: u32,
    /// The uses given back that a machine refused before anything of the
    /// value reached a page.
    pub refusals: u32,
    /// The one tab its fills go to, while any is counted.
    pub place: Option<Place>,
    /// Kept until then, at least as long as the approval itself holds.
    pub retain_until: Millis,
}

/// What is kept beside a secret, in the same write.
#[derive(Clone, Copy, Default)]
struct Beside<'a> {
    /// Who it is kept for.
    owner: Option<&'a SecretOwner>,
    /// The hub chose its name ([`Keys::hub_owns`]).
    hub: bool,
    /// The one address it may be sent to ([`Keys::try_pill_router_key`]).
    bound_to: Option<&'a str>,
}

/// What became of a look for pill-router's key ([`Keys::try_pill_router_key`]).
pub(crate) enum PillRouterKey {
    /// Kept for the address asked of: the key and its version.
    Found((zeroize::Zeroizing<String>, u64)),
    /// None is kept.
    Missing,
    /// One is kept, given for another address, or nothing says for which:
    /// not opened.
    WrongAddress,
}

/// What is told the name of a secret that changed ([`Keys::on_secret_change`]).
type SecretWatcher = Box<dyn Fn(&str) + Send>;

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Random bytes, in hex.
pub fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = zeroize::Zeroizing::new(vec![0u8; bytes]);
    getrandom::fill(&mut buf).map_err(|err| format!("no random bytes: {err}"))?;
    Ok(hex(&buf))
}

/// What a node's row holds in place of its key.
pub fn digest(key: &str) -> String {
    format!("sha256:{}", hex(&Sha256::digest(key.as_bytes())))
}

/// Compares without stopping at the first byte that differs.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A file only its owner can read, made if it is not there: mode 0600 on
/// Unix; on Windows an access list that lets its owner alone in, set before
/// anyone else can open a new one ([`os_store::private_file`]).
fn private_file(path: &Path) -> Result<std::fs::File, String> {
    os_store::private_file(path)
}

/// The key a local caller shows to speak as a member, made the first time.
///
/// One there already that others may read (put back from a copy, or by a
/// wide `chmod`) is made its owner's alone before it is used, through the
/// handle it is then read from; where that cannot be done it is refused. It
/// is kept, never made anew: this hub is told from another by it
/// (`places::hub_key_of`).
pub fn local_key(path: &Path) -> Result<zeroize::Zeroizing<String>, String> {
    use std::io::{Read, Write};
    let at = |err: std::io::Error| format!("{}: {err}", path.display());
    match std::fs::File::open(path) {
        Ok(mut file) => {
            if os_store::make_private(&file, path)? {
                eprintln!("pill-hub: warning: {} could be opened by others of this machine; it is this user's alone now", path.display());
            }
            let mut text = zeroize::Zeroizing::new(String::with_capacity(128));
            file.read_to_string(&mut text).map_err(at)?;
            if !text.trim().is_empty() {
                return Ok(zeroize::Zeroizing::new(text.trim().to_owned()));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(at(err)),
    }
    // Written through the handle that made it private, never one opened
    // before its owner-only access list was set.
    let mut file = private_file(path)?;
    let key = zeroize::Zeroizing::new(random_hex(32)?);
    file.set_len(0).map_err(|err| format!("{}: {err}", path.display()))?;
    file.write_all(key.as_bytes()).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(key)
}

/// Reads a sealed value from a row: refused when it is not a blob.
fn sealed_of(value: ValueRef<'_>, what: &str) -> Result<Vec<u8>, String> {
    match value {
        ValueRef::Blob(bytes) => Ok(bytes.to_vec()),
        ValueRef::Null => Err(format!("{what} holds nothing")),
        _ => Err(format!("{what} holds a plain value, not a sealed one: refused")),
    }
}

impl Keys {
    /// Opens the hub's `keys.db`, with the master key found as [`kek`] says,
    /// for the folder the file is in.
    pub fn open(path: &Path, local_key_path: &Path) -> Result<Keys, String> {
        Self::open_given(path, local_key_path, None)
    }

    /// [`Keys::open`], with a master key the hub took from its environment
    /// at start ahead of the others.
    pub fn open_given(path: &Path, local_key_path: &Path, given: Option<Kek>) -> Result<Keys, String> {
        let data = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        // Held from making the file to sealing it under the key found: a
        // second opener of the same fresh folder waits, then finds the
        // file sealed and the key kept, and never makes one of its own.
        let held = os_store::KeyLock::take(data)?;
        let conn = Self::connect(path)?;
        let kek = kek::resolve_held(data, Self::may_make(&conn)?, given, &held)?;
        let keys = Self::open_on(conn, path, local_key_path, kek);
        drop(held);
        keys
    }

    /// Whether a new master key may be made for the file: it keeps no check
    /// of one, and holds no secret, no token, no member's sign-in for Views
    /// and no AppDrop manage key that one sealed.
    fn may_make(conn: &Connection) -> Result<bool, String> {
        if Self::check_of(conn)?.is_some() {
            return Ok(false);
        }
        let held: i64 = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM secret) + (SELECT COUNT(*) FROM token) + (SELECT COUNT(*) FROM page_auth) + (SELECT COUNT(*) FROM appdrop_drop) + (SELECT COUNT(*) FROM meta WHERE name IN ('relay_identity', 'board_claims', 'person_key'))",
                [],
                |row| row.get(0),
            )
            .map_err(|err| format!("keys.db: {err}"))?;
        Ok(held == 0)
    }

    /// Opens it with a given master key: for tests, and callers that hold one.
    pub fn open_with_key(path: &Path, local_key_path: &Path, kek: Kek) -> Result<Keys, String> {
        let conn = Self::connect(path)?;
        Self::open_on(conn, path, local_key_path, kek)
    }

    fn connect(path: &Path) -> Result<Connection, String> {
        private_file(path)?;
        let conn = Connection::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;\
             PRAGMA synchronous = FULL;\
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|err| format!("{}: {err}", path.display()))?;
        // Its tables, and what an older file gains, in one transaction: one
        // write to the disk rather than one per statement (with
        // `synchronous = FULL`, each its own wait on the disk; many hubs
        // opening at once on a slow disk waited past their start for them),
        // and all of it or none.
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|err| format!("{}: {err}", path.display()))?;
        let made = Self::make_schema(&conn).and_then(|()| conn.execute_batch("COMMIT"));
        if let Err(err) = made {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(format!("{}: {err}", path.display()));
        }
        Ok(conn)
    }

    /// The file's tables and indexes, made or brought up to date, inside the
    /// transaction [`Keys::connect`] holds.
    fn make_schema(conn: &Connection) -> rusqlite::Result<()> {
        debug_assert!(!conn.is_autocommit(), "Keys::make_schema runs inside Keys::connect's transaction");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (name TEXT PRIMARY KEY, value BLOB NOT NULL);\
             CREATE TABLE IF NOT EXISTS node (\
                id TEXT PRIMARY KEY, name TEXT NOT NULL, public_key TEXT NOT NULL,\
                revoked INTEGER NOT NULL DEFAULT 0, paired_at INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS token (\
                thread TEXT PRIMARY KEY, digest TEXT NOT NULL UNIQUE, sealed BLOB NOT NULL, made_at INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS secret (\
                name TEXT PRIMARY KEY, value BLOB NOT NULL, version INTEGER NOT NULL, set_at INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS secret_version (\
                name TEXT PRIMARY KEY, last INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS hub_secret (\
                name TEXT PRIMARY KEY, made_at INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS secret_meta (\
                name TEXT PRIMARY KEY, held INTEGER, owner TEXT);\
             CREATE TABLE IF NOT EXISTS device (\
                id TEXT PRIMARY KEY, name TEXT NOT NULL, public_key TEXT NOT NULL UNIQUE, member TEXT NOT NULL,\
                revoked INTEGER NOT NULL DEFAULT 0, paired_at INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS reset_claim (\
                request_id TEXT PRIMARY KEY, account TEXT NOT NULL, reset_id TEXT NOT NULL, spend TEXT NOT NULL,\
                state TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '', tries INTEGER NOT NULL DEFAULT 0,\
                made_at INTEGER NOT NULL, at INTEGER NOT NULL, expect_left INTEGER);\
             CREATE INDEX IF NOT EXISTS reset_claim_of ON reset_claim (account, reset_id, state);\
             CREATE TABLE IF NOT EXISTS reset_spend (\
                account TEXT NOT NULL, spend TEXT NOT NULL, request_id TEXT NOT NULL, at INTEGER NOT NULL,\
                PRIMARY KEY (account, spend));\
             CREATE TABLE IF NOT EXISTS device_push (\
                device_id TEXT PRIMARY KEY, member_id TEXT NOT NULL, provider TEXT NOT NULL, environment TEXT NOT NULL,\
                topic TEXT, push_key_id TEXT NOT NULL, sealed_token BLOB NOT NULL, sealed_pubkey BLOB NOT NULL,\
                updated_at INTEGER NOT NULL);\
             CREATE TABLE IF NOT EXISTS page_auth (\
                member TEXT NOT NULL, scope TEXT NOT NULL, provider TEXT NOT NULL, kind TEXT NOT NULL, account_label TEXT,\
                sealed BLOB NOT NULL, version INTEGER NOT NULL, updated_at INTEGER NOT NULL, expires_at INTEGER,\
                PRIMARY KEY (member, scope, provider));\
             CREATE TABLE IF NOT EXISTS page_auth_version (\
                member TEXT NOT NULL, scope TEXT NOT NULL, provider TEXT NOT NULL, last INTEGER NOT NULL,\
                PRIMARY KEY (member, scope, provider));\
             CREATE TABLE IF NOT EXISTS appdrop_drop (\
                scope TEXT NOT NULL, bundle_id TEXT NOT NULL, platform TEXT NOT NULL, drop_id TEXT NOT NULL,\
                share_url TEXT NOT NULL, app_name TEXT NOT NULL, latest_version TEXT, latest_build TEXT NOT NULL,\
                revision INTEGER NOT NULL, artifact_type TEXT NOT NULL, has_icon INTEGER NOT NULL, size_bytes INTEGER NOT NULL,\
                sealed_manage_key BLOB NOT NULL,\
                key_version INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,\
                active INTEGER NOT NULL DEFAULT 1,\
                PRIMARY KEY (scope, drop_id));\
             CREATE UNIQUE INDEX IF NOT EXISTS appdrop_drop_active ON appdrop_drop (scope, bundle_id, platform) WHERE active = 1;\
             CREATE TABLE IF NOT EXISTS secret_intake_token (\
                digest TEXT PRIMARY KEY, spec TEXT NOT NULL, made_at INTEGER NOT NULL, expires_at INTEGER NOT NULL,\
                minter TEXT NOT NULL DEFAULT '');\
             CREATE TABLE IF NOT EXISTS vault_approved_use (\
                kind TEXT NOT NULL, ask TEXT NOT NULL, part TEXT NOT NULL, first_at INTEGER NOT NULL, count INTEGER NOT NULL,\
                node TEXT, target TEXT, retain_until INTEGER NOT NULL, refusals INTEGER NOT NULL DEFAULT 0,\
                PRIMARY KEY (kind, ask, part));",
        )?;
        // A store made before refused fills were given back.
        let has_refusals: bool = conn.prepare("SELECT 1 FROM pragma_table_info('vault_approved_use') WHERE name = 'refusals'").and_then(|mut stmt| stmt.exists([]))?;
        if !has_refusals {
            conn.execute_batch("ALTER TABLE vault_approved_use ADD COLUMN refusals INTEGER NOT NULL DEFAULT 0;")?;
        }
        // A store made before claims kept what each was to leave.
        let has_expect: bool = conn.prepare("SELECT 1 FROM pragma_table_info('reset_claim') WHERE name = 'expect_left'").and_then(|mut stmt| stmt.exists([]))?;
        if !has_expect {
            conn.execute_batch("ALTER TABLE reset_claim ADD COLUMN expect_left INTEGER;")?;
        }
        // A store made before typed vault secrets (VC-1): an intake token's
        // minter, and each secret's kind, label and safe metadata beside it,
        // added once, in this same transaction.
        let has_minter: bool = conn.prepare("SELECT 1 FROM pragma_table_info('secret_intake_token') WHERE name = 'minter'").and_then(|mut stmt| stmt.exists([]))?;
        if !has_minter {
            conn.execute_batch("ALTER TABLE secret_intake_token ADD COLUMN minter TEXT NOT NULL DEFAULT '';")?;
        }
        for column in ["kind", "label", "meta_json"] {
            let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info('secret_meta') WHERE name = ?1").and_then(|mut stmt| stmt.exists([column]))?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE secret_meta ADD COLUMN {column} TEXT;"))?;
            }
        }
        // A store made before pill-router's key was kept with the address it
        // was given for: that address, and the version of the secret it was
        // said of. A key put by a hub from before this has a newer version,
        // so what an earlier one was kept for is never taken as its own.
        for (column, kind) in [("bound_to", "TEXT"), ("bound_version", "INTEGER")] {
            let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info('secret_meta') WHERE name = ?1").and_then(|mut stmt| stmt.exists([column]))?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE secret_meta ADD COLUMN {column} {kind};"))?;
            }
        }
        // A store made before password manager sync (VS-1): each synced
        // item's provenance beside it (its source, the manager's id and
        // revision, the fingerprint at its last sync, whether it is read
        // only, its sync state and when it was seen gone), and the queue of
        // its write-backs, added once, in this same transaction.
        for (column, kind) in synced::PROVENANCE_COLUMNS {
            let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info('secret_meta') WHERE name = ?1").and_then(|mut stmt| stmt.exists([column]))?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE secret_meta ADD COLUMN {column} {kind};"))?;
            }
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS vault_sync_queue (\
                source_id TEXT NOT NULL, name TEXT NOT NULL, op TEXT NOT NULL, payload_hash TEXT,\
                queued_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT,\
                PRIMARY KEY (source_id, name));\
             CREATE INDEX IF NOT EXISTS secret_meta_source ON secret_meta (source_id, external_id);",
        )?;
        // The optional Vault password (VP-1): its lock, which items it
        // seals, and an unlock link's tries.
        vault_lock::make_schema(conn)?;
        // Who made each secret, and the earlier versions of an agent's
        // (AVW-1).
        authored::make_schema(conn)
    }

    /// The sealed check that a master key is this file's, if one is kept.
    fn check_of(conn: &Connection) -> Result<Option<Vec<u8>>, String> {
        conn.query_row("SELECT value FROM meta WHERE name = 'kek_check'", [], |row| row.get::<_, Vec<u8>>(0))
            .optional()
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Refuses a file sealed under another master key, or holding anything
    /// plain; keeps the check on a file that has none yet.
    fn guard(conn: &Connection, kek: &Kek) -> Result<(), String> {
        match Self::check_of(conn)? {
            Some(check) => {
                let plain = kek
                    .open(&check, seal::CHECK_AAD)
                    .map_err(|_| "keys.db was sealed under another master key: refused".to_owned())?;
                if plain != seal::CHECK_PLAIN {
                    return Err("keys.db was sealed under another master key: refused".into());
                }
            }
            None => {
                conn.execute(
                    "INSERT INTO meta (name, value) VALUES ('kek_check', ?1)",
                    params![kek.seal(seal::CHECK_PLAIN, seal::CHECK_AAD)?],
                )
                .map_err(|err| format!("keys.db: {err}"))?;
            }
        }
        // A token table from before tokens were sealed holds them plain.
        let columns: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(token)").map_err(|err| err.to_string())?;
            let names = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(|err| err.to_string())?;
            names.collect::<Result<_, _>>().map_err(|err| err.to_string())?
        };
        if columns.iter().any(|name| name == "token") || !columns.iter().any(|name| name == "sealed") {
            return Err("keys.db holds thread tokens unsealed (from an earlier version): refused".into());
        }
        // Every secret must open, under its own name and version.
        let rows: Vec<(String, Result<Vec<u8>, String>, i64)> = {
            let mut stmt = conn.prepare("SELECT name, value, version FROM secret").map_err(|err| err.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    let name: String = row.get(0)?;
                    let sealed = sealed_of(row.get_ref(1)?, &format!("secret `{name}`"));
                    Ok((name, sealed, row.get::<_, i64>(2)?))
                })
                .map_err(|err| err.to_string())?;
            rows.collect::<Result<_, _>>().map_err(|err| err.to_string())?
        };
        for (name, sealed, version) in rows {
            let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
            kek.open(&sealed, &seal::secret_aad(&name, version as u64)).map(zeroize::Zeroizing::new).map_err(|err| format!("keys.db: secret `{name}`: {err}"))?;
        }
        // So must every earlier version kept of one.
        authored::guard(conn, kek)?;
        // The hub's relay seed, when it has one, must open and be a seed.
        Self::relay_seed_of(conn, kek)?;
        Ok(())
    }

    /// The hub's relay seed kept in `meta`, opened; None when none is kept.
    /// Refused when it does not open under this master key, or is not 32
    /// bytes: a row put there by hand or moved from another file.
    fn relay_seed_of(conn: &Connection, kek: &Kek) -> Result<Option<zeroize::Zeroizing<[u8; 32]>>, String> {
        let row = conn
            .query_row("SELECT value FROM meta WHERE name = 'relay_identity'", [], |row| Ok(sealed_of(row.get_ref(0)?, "the relay key")))
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        let Some(sealed) = row else { return Ok(None) };
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        let plain = zeroize::Zeroizing::new(kek.open(&sealed, seal::RELAY_IDENTITY_AAD).map_err(|err| format!("keys.db: the relay key: {err}"))?);
        let mut seed = zeroize::Zeroizing::new([0u8; 32]);
        if plain.len() != seed.len() {
            return Err("keys.db: the relay key is not a 32-byte seed: refused".into());
        }
        seed.copy_from_slice(&plain);
        Ok(Some(seed))
    }

    fn open_on(conn: Connection, path: &Path, local_key_path: &Path, kek: Kek) -> Result<Keys, String> {
        Self::guard(&conn, &kek).map_err(|err| format!("{}: {err}", path.display()))?;
        let mut nodes = HashMap::new();
        {
            let mut stmt = conn
                .prepare("SELECT id, name, public_key, revoked, paired_at FROM node")
                .map_err(|err| err.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|err| err.to_string())?;
            for row in rows {
                let (id, name, public_key, revoked, paired_at) = row.map_err(|err| err.to_string())?;
                let Ok(id) = NodeId::parse(&id) else { continue };
                nodes.insert(id.clone(), Paired { id, name, public_key, revoked: revoked != 0, paired_at });
            }
        }
        let mut devices = HashMap::new();
        {
            let mut stmt = conn
                .prepare("SELECT id, name, public_key, member, revoked, paired_at FROM device")
                .map_err(|err| err.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })
                .map_err(|err| err.to_string())?;
            for row in rows {
                let (id, name, public_key, member, revoked, paired_at) = row.map_err(|err| err.to_string())?;
                let (Ok(id), Ok(member)) = (DeviceId::parse(&id), MemberId::parse(&member)) else { continue };
                devices.insert(id.clone(), PairedDevice { id, name, public_key, member, revoked: revoked != 0, paired_at });
            }
        }
        Ok(Keys {
            conn: Mutex::new(conn),
            nodes: RwLock::new(HashMap::new()),
            devices: RwLock::new(HashMap::new()),
            current: AtomicBool::new(false),
            reading: tokio::sync::Mutex::new(()),
            pill_router_change: Arc::default(),
            earlier: (nodes.into_values().collect(), devices.into_values().collect()),
            local_key: local_key(local_key_path)?,
            kek,
            secret_watchers: Mutex::new(Vec::new()),
            page_auth_watchers: Mutex::new(Vec::new()),
            vault_rekey: tokio::sync::RwLock::default(),
            unlocks: crate::vault_unlock::Unlocks::default(),
        })
    }

    /// Tells `watch` the name of each secret kept, changed or let go from
    /// now on, once it is written: what runs with a secret's value (a
    /// routine's watcher) takes the new one, or stops, at once. It only
    /// hands the name on, and never blocks.
    pub fn on_secret_change(&self, watch: impl Fn(&str) + Send + 'static) {
        self.secret_watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Box::new(watch));
    }

    /// A secret kept anew, changed or let go: what was unlocked of the one
    /// before ends with it (VP-1), and whoever watches is told.
    fn secret_changed(&self, name: &str) {
        self.unlocks.revoke_secret(name);
        self.secret_told(name);
    }

    fn secret_told(&self, name: &str) {
        for watch in self.secret_watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
            watch(name);
        }
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn local_key(&self) -> &str {
        &self.local_key
    }

    /// Whether `shown` is the key a local caller must show.
    pub fn is_local_key(&self, shown: &str) -> bool {
        same(&digest(shown), &digest(&self.local_key))
    }

    // ---------------------------------------------------------------- nodes

    /// The pairings this file held before the record kept them.
    pub fn earlier(&self) -> &(Vec<Paired>, Vec<PairedDevice>) {
        &self.earlier
    }

    /// Takes the record's nodes and devices as they are now. A device with
    /// no member is let in by nobody.
    pub fn mirror(&self, nodes: &[pill_proto::Node], devices: &[pill_proto::Device]) {
        let nodes = nodes
            .iter()
            .map(|node| {
                let paired = Paired {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    public_key: node.public_key.clone(),
                    revoked: node.revoked,
                    paired_at: 0,
                };
                (node.id.clone(), paired)
            })
            .collect();
        let devices = devices
            .iter()
            .filter_map(|device| {
                let paired = PairedDevice {
                    id: device.id.clone(),
                    name: device.name.clone(),
                    public_key: device.public_key.clone(),
                    member: device.member.clone()?,
                    revoked: device.revoked,
                    paired_at: 0,
                };
                Some((device.id.clone(), paired))
            })
            .collect();
        *self.nodes.write().unwrap_or_else(std::sync::PoisonError::into_inner) = nodes;
        *self.devices.write().unwrap_or_else(std::sync::PoisonError::into_inner) = devices;
        self.current.store(true, Ordering::Release);
    }

    /// Whether the nodes and devices held are the record's as last read.
    /// While not, a node or a token none of them has says nothing: it may
    /// be one paired since, so it is told to dial again, never that it is
    /// not paired (`node_admitted`, `clients::paired_device`).
    pub fn current(&self) -> bool {
        self.current.load(Ordering::Acquire)
    }

    /// Marks what is held as not the record's: a read of it failed.
    pub fn stale(&self) {
        self.current.store(false, Ordering::Release);
    }

    /// The turn to read the record's nodes and devices and store them,
    /// one reader at a time (see `crate::mirror`).
    pub async fn reading(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.reading.lock().await
    }

    pub fn device(&self, id: &DeviceId) -> Option<PairedDevice> {
        self.devices.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned()
    }

    pub fn devices(&self) -> Vec<PairedDevice> {
        let mut all: Vec<PairedDevice> =
            self.devices.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    /// The paired device a token is, if it is one's and it has its access.
    pub fn device_of(&self, token: &str) -> Option<PairedDevice> {
        let shown = digest(token);
        let devices = self.devices.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Every device is looked at, so the time taken says nothing of
        // which one a token came near.
        let mut found = None;
        for device in devices.values() {
            if same(&shown, &device.public_key) && !device.revoked {
                found = Some(device.clone());
            }
        }
        found
    }

    /// Whether a hello is a paired node's, as the nodes held say. Only
    /// what was last read: `crate::node_admitted` checks a `Yes` against
    /// the record itself.
    pub fn admits(&self, id: &NodeId, key: &str) -> Admit {
        let nodes = self.nodes.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        match nodes.get(id) {
            None => Admit::Unpaired,
            Some(node) if node.revoked => Admit::Revoked,
            Some(node) if same(&digest(key), &node.public_key) => Admit::Yes { name: node.name.clone() },
            Some(_) => Admit::WrongKey,
        }
    }

    /// Whether a hello is a paired node's, as the record's own row of the
    /// node says (`None`: the record has no such node).
    pub fn admits_row(row: Option<&pill_proto::Node>, key: &str) -> Admit {
        match row {
            None => Admit::Unpaired,
            Some(node) if node.revoked => Admit::Revoked,
            Some(node) if same(&digest(key), &node.public_key) => Admit::Yes { name: node.name.clone() },
            Some(_) => Admit::WrongKey,
        }
    }

    pub fn node(&self, id: &NodeId) -> Option<Paired> {
        self.nodes.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned()
    }

    pub fn nodes(&self) -> Vec<Paired> {
        let mut all: Vec<Paired> =
            self.nodes.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    // --------------------------------------------------------------- tokens

    /// Every thread's token, opened. Fails closed: a token that does not
    /// open, or whose digest is not its own, stops the hub rather than be
    /// passed over.
    pub(crate) fn tokens(&self) -> Result<Vec<(ThreadId, String)>, String> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT thread, digest, sealed FROM token").map_err(|err| err.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let thread: String = row.get(0)?;
                let sealed = sealed_of(row.get_ref(2)?, &format!("the token of thread {thread}"));
                Ok((thread, row.get::<_, String>(1)?, sealed))
            })
            .map_err(|err| err.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (thread, kept_digest, sealed) = row.map_err(|err| err.to_string())?;
            let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
            let plain = self
                .kek
                .open(&sealed, &seal::token_aad(&thread))
                .map_err(|err| format!("keys.db: the token of thread {thread}: {err}"))?;
            let token = String::from_utf8(plain).map_err(|_| format!("keys.db: the token of thread {thread} is not text"))?;
            if !same(&digest(&token), &kept_digest) {
                return Err(format!("keys.db: the token of thread {thread} is not the one its digest names"));
            }
            if let Ok(thread) = ThreadId::parse(&thread) {
                out.push((thread, token));
            }
        }
        Ok(out)
    }

    /// Keeps a thread's token sealed, bound to its thread, with its digest.
    pub(crate) fn put_token(&self, thread: &ThreadId, token: &str, now: Millis) -> Result<(), String> {
        let sealed = self.kek.seal(token.as_bytes(), &seal::token_aad(thread.as_str()))?;
        self.conn()
            .execute(
                "INSERT INTO token (thread, digest, sealed, made_at) VALUES (?, ?, ?, ?) \
                 ON CONFLICT(thread) DO UPDATE SET digest = excluded.digest, sealed = excluded.sealed, made_at = excluded.made_at",
                params![thread.as_str(), digest(token), sealed, now],
            )
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    pub(crate) fn drop_token(&self, thread: &ThreadId) -> Result<(), String> {
        self.conn()
            .execute("DELETE FROM token WHERE thread = ?", params![thread.as_str()])
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    // -------------------------------------------------------------- secrets

    /// Keeps a secret under a name: an account's key, by the name its row
    /// gives. A value put again under the same name is a newer version of
    /// it. Returns the version. The value is in no row of the record, and
    /// nothing reads it back but the hub itself.
    ///
    /// Versions under a name only ever rise, even across a secret dropped
    /// and kept again: the gateway takes a credential only when it is newer
    /// than the one it holds, so a version that started again at 1 would
    /// leave it on the dropped one.
    pub fn put_secret(&self, name: &str, value: &str, now: Millis) -> Result<u64, String> {
        self.put_secret_over(name, value, now).map(|before| before.written())
    }

    /// As [`Keys::put_secret`], with what was there before it, for
    /// [`Keys::undo_write`].
    pub(crate) fn put_secret_over(&self, name: &str, value: &str, now: Millis) -> Result<authored::Before, String> {
        self.put_secret_with(name, value, now, Beside::default())
    }

    /// As [`Keys::put_secret`], and kept for `owner` in the same write: a
    /// new secret a `secret` part's answer kept (Track 3, R1). Its owner
    /// stays with it however the answer goes, until the secret is dropped.
    #[cfg(test)]
    pub(crate) fn put_secret_owned(&self, name: &str, value: &str, now: Millis, owner: &SecretOwner) -> Result<u64, String> {
        self.put_secret_with(name, value, now, Beside { owner: Some(owner), ..Beside::default() }).map(|before| before.written())
    }

    fn put_secret_with(&self, name: &str, value: &str, now: Millis, beside: Beside<'_>) -> Result<authored::Before, String> {
        if name.trim().is_empty() {
            return Err("a secret needs a name".into());
        }
        if value.is_empty() {
            return Err("a secret needs a value".into());
        }
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| err.to_string())?;
        let version = Self::next_version(&tx, name)?;
        let before = authored::Before::read(&tx, name, version)?;
        // One an agent made, written over by the owner or for him: the
        // version before is kept (AVW-1).
        authored::archive(&tx, name)?;
        let sealed = self.kek.seal(value.as_bytes(), &seal::secret_aad(name, version))?;
        tx.execute(
            "INSERT INTO secret (name, value, version, set_at, vault_sealed) VALUES (?1, ?2, ?3, ?4, 0) \
             ON CONFLICT(name) DO UPDATE SET value = excluded.value, version = excluded.version, set_at = excluded.set_at, vault_sealed = 0",
            params![name, sealed, version as i64, now],
        )
        .map_err(|err| err.to_string())?;
        Self::note_version(&tx, name, version)?;
        Self::note_held(&tx, name, value)?;
        // A plain value written over a typed one (VC-1) is plain: what was
        // noted of the typed one goes (a vault write notes its own).
        Self::note_typed(&tx, name, &Typed::default())?;
        authored::note_rewritten(&tx, name, now)?;
        if beside.hub {
            tx.execute("INSERT INTO hub_secret (name, made_at) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING", params![name, now]).map_err(|err| err.to_string())?;
        }
        if let Some(address) = beside.bound_to {
            tx.execute(
                "INSERT INTO secret_meta (name, bound_to, bound_version) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(name) DO UPDATE SET bound_to = excluded.bound_to, bound_version = excluded.bound_version",
                params![name, address, version as i64],
            )
            .map_err(|err| err.to_string())?;
        }
        if let Some(owner) = beside.owner {
            tx.execute(
                "INSERT INTO secret_meta (name, owner) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET owner = excluded.owner",
                params![name, owner.text()],
            )
            .map_err(|err| err.to_string())?;
        }
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        self.secret_changed(name);
        Ok(before)
    }

    /// As [`Keys::put_secret`] for a typed vault secret (VC-1): its kind,
    /// label and safe metadata are kept beside it in the same write (a
    /// `generic` one's cleared), and a new one is kept for `owner`. `value`
    /// is the plain value or the typed JSON payload, already checked
    /// (`crate::vault`). With `only_new`, refused (`Ok(None)`) when one is
    /// kept under the name already, in the same write. With a Vault
    /// password on, it is sealed to the vault's key with nothing opened,
    /// unless it is the hub's own ([`Keys::sealed_for_vault`]).
    pub(crate) fn put_typed_secret(&self, name: &str, value: &str, now: Millis, owner: Option<&SecretOwner>, typed: &Typed, only_new: bool) -> Result<Option<u64>, String> {
        self.put_typed_secret_as(name, value, now, owner, typed, only_new, None)
    }

    /// [`Keys::put_typed_secret`] for a value a person saves, with the names
    /// rows of the record sign in with now
    /// ([`crate::reads::secret_infra_while_locked`]): one written over is
    /// locked with the rest at once unless it is still one of them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn put_typed_secret_as(
        &self,
        name: &str,
        value: &str,
        now: Millis,
        owner: Option<&SecretOwner>,
        typed: &Typed,
        only_new: bool,
        infra: Option<&std::collections::HashSet<String>>,
    ) -> Result<Option<u64>, String> {
        Ok(self.put_typed_secret_over(name, value, now, owner, typed, only_new, infra)?.map(|before| before.written()))
    }

    /// As [`Keys::put_typed_secret_as`], with what was there before it, read
    /// in the same write: what [`Keys::undo_write`] puts back should the
    /// change it is for be refused.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn put_typed_secret_over(
        &self,
        name: &str,
        value: &str,
        now: Millis,
        owner: Option<&SecretOwner>,
        typed: &Typed,
        only_new: bool,
        infra: Option<&std::collections::HashSet<String>>,
    ) -> Result<Option<authored::Before>, String> {
        if name.trim().is_empty() {
            return Err("a secret needs a name".into());
        }
        if value.is_empty() {
            return Err("a secret needs a value".into());
        }
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| err.to_string())?;
        let exists: bool = tx.query_row("SELECT 1 FROM secret WHERE name = ?1", [name], |_| Ok(())).optional().map_err(|err| err.to_string())?.is_some();
        if only_new && exists {
            return Ok(None);
        }
        let version = Self::next_version(&tx, name)?;
        let before = authored::Before::read(&tx, name, version)?;
        // One an agent made: the version before is kept (AVW-1).
        authored::archive(&tx, name)?;
        let (sealed, locked) = self.sealed_for_vault(&tx, name, version, value, infra)?;
        tx.execute(
            "INSERT INTO secret (name, value, version, set_at, vault_sealed) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(name) DO UPDATE SET value = excluded.value, version = excluded.version, set_at = excluded.set_at, vault_sealed = excluded.vault_sealed",
            params![name, sealed, version as i64, now, i64::from(locked)],
        )
        .map_err(|err| err.to_string())?;
        Self::note_version(&tx, name, version)?;
        Self::note_held(&tx, name, value)?;
        Self::note_typed(&tx, name, typed)?;
        authored::note_owners(&tx, name, exists, now)?;
        self.history_follows(&tx, name)?;
        // A new one's owner; one written over keeps the one it had.
        if let (Some(owner), false) = (owner, exists) {
            tx.execute(
                "INSERT INTO secret_meta (name, owner) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET owner = excluded.owner",
                params![name, owner.text()],
            )
            .map_err(|err| err.to_string())?;
        }
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        self.secret_changed(name);
        Ok(Some(before))
    }

    /// Keeps what is noted of a typed secret: its kind (none for
    /// `generic`), label and metadata.
    fn note_typed(conn: &Connection, name: &str, typed: &Typed) -> Result<(), String> {
        let kind = (typed.kind != pill_proto::vault::SecretKind::Generic).then(|| typed.kind.as_str());
        let meta = typed.meta.as_ref().map(serde_json::Value::to_string);
        conn.execute(
            "INSERT INTO secret_meta (name, kind, label, meta_json) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(name) DO UPDATE SET kind = excluded.kind, label = excluded.label, meta_json = excluded.meta_json",
            params![name, kind, typed.label, meta],
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
    }

    /// What is noted of the typed secret kept under `name`: its kind,
    /// label and safe metadata. A plain one's kind is `generic`. None when
    /// none is kept. Never its value.
    pub fn secret_typed(&self, name: &str) -> Option<Typed> {
        self.conn()
            .query_row(
                "SELECT m.kind, m.label, m.meta_json FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1",
                [name],
                |row| Ok(Typed::read(row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Every kept secret noted as typed (any kind but `generic`, or one
    /// with a label), by name: what `secrets.list` tells beside each name.
    pub fn secrets_typed(&self) -> HashMap<String, Typed> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare(
            "SELECT m.name, m.kind, m.label, m.meta_json FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.kind IS NOT NULL OR m.label IS NOT NULL",
        ) else {
            return HashMap::new();
        };
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, Typed::read(row.get(1)?, row.get(2)?, row.get(3)?))));
        rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Keeps a secret intake link's token by its digest alone, with the
    /// form's spec (never a value) and when it lapses. Lapsed ones are let
    /// go in the same write.
    pub(crate) fn put_intake_token(&self, digest: &str, spec: &str, minter: &str, now: Millis, expires_at: Millis) -> Result<(), String> {
        let conn = self.conn();
        conn.execute("DELETE FROM secret_intake_token WHERE expires_at <= ?1", [now]).map_err(|err| err.to_string())?;
        conn.execute("INSERT INTO secret_intake_token (digest, spec, made_at, expires_at, minter) VALUES (?1, ?2, ?3, ?4, ?5)", params![digest, spec, now, expires_at, minter])
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    /// How many intake links `minter` (a thread, or the member) has open
    /// now; lapsed ones are let go first.
    pub(crate) fn open_intake_tokens(&self, minter: &str, now: Millis) -> usize {
        let conn = self.conn();
        let _ = conn.execute("DELETE FROM secret_intake_token WHERE expires_at <= ?1", [now]);
        conn.query_row("SELECT COUNT(*) FROM secret_intake_token WHERE minter = ?1", [minter], |row| row.get::<_, i64>(0)).map(|n| n as usize).unwrap_or(0)
    }

    /// The spec kept with an intake token's digest, while it is good:
    /// unspent and unlapsed. With when it lapses.
    pub(crate) fn intake_spec(&self, digest: &str, now: Millis) -> Option<(String, Millis)> {
        self.conn()
            .query_row("SELECT spec, expires_at FROM secret_intake_token WHERE digest = ?1 AND expires_at > ?2", params![digest, now], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
            .ok()
            .flatten()
    }

    /// Spends an intake token, once: its spec when it was good and is
    /// spent now, none when it was spent, lapsed or never made. Two submits
    /// at once spend it once.
    pub(crate) fn burn_intake_token(&self, digest: &str, now: Millis) -> Result<Option<String>, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let spec: Option<String> = tx
            .query_row("SELECT spec FROM secret_intake_token WHERE digest = ?1 AND expires_at > ?2", params![digest, now], |row| row.get(0))
            .optional()
            .map_err(|err| err.to_string())?;
        if spec.is_none() {
            return Ok(None);
        }
        let gone = tx.execute("DELETE FROM secret_intake_token WHERE digest = ?1", [digest]).map_err(|err| err.to_string())?;
        tx.execute("DELETE FROM secret_intake_token WHERE expires_at <= ?1", [now]).map_err(|err| err.to_string())?;
        tx.commit().map_err(|err| err.to_string())?;
        Ok(spec.filter(|_| gone == 1))
    }

    /// Reads what an approval was used for (`kind`, its `ask` and `part`) and
    /// writes what `change` makes of it, in one transaction: of two uses at
    /// once, the second sees the first. Given `now`, every row past its
    /// `retain_until` is let go first. A refusal writes nothing, and neither
    /// does a `change` that gives none; one that leaves nothing used and
    /// nothing refused lets the row go. Whatever keeps the row from being
    /// read or written is an error, never taken for an approval unused.
    pub(crate) fn approved_use(&self, kind: &str, ask: &str, part: &str, now: Option<Millis>, change: impl FnOnce(Option<ApprovedUse>) -> Result<Option<ApprovedUse>, String>) -> Result<(), String> {
        let failed = |err: rusqlite::Error| format!("what this approval was used for could not be read or kept, so it is not used: keys.db: {err}");
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(failed)?;
        if let Some(now) = now {
            tx.execute("DELETE FROM vault_approved_use WHERE retain_until < ?1", [now]).map_err(failed)?;
        }
        let kept = tx
            .query_row("SELECT first_at, count, node, target, retain_until, refusals FROM vault_approved_use WHERE kind = ?1 AND ask = ?2 AND part = ?3", [kind, ask, part], |row| {
                let place = match (row.get::<_, Option<String>>(2)?, row.get::<_, Option<String>>(3)?) {
                    (None, None) => None,
                    // Half a tab matches none: refused, never unpinned.
                    (node, target) => Some(Place { node: node.unwrap_or_default(), target: target.unwrap_or_default() }),
                };
                Ok(ApprovedUse { first_at: row.get(0)?, count: row.get(1)?, refusals: row.get(5)?, place, retain_until: row.get(4)? })
            })
            .optional()
            .map_err(failed)?;
        let Some(next) = change(kept)? else { return Ok(()) };
        if next.count == 0 && next.refusals == 0 {
            tx.execute("DELETE FROM vault_approved_use WHERE kind = ?1 AND ask = ?2 AND part = ?3", [kind, ask, part]).map_err(failed)?;
            return tx.commit().map_err(failed);
        }
        let (node, target) = next.place.map(|place| (place.node, place.target)).unzip();
        tx.execute(
            "INSERT INTO vault_approved_use (kind, ask, part, first_at, count, node, target, retain_until, refusals) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)\
             ON CONFLICT(kind, ask, part) DO UPDATE SET first_at = excluded.first_at, count = excluded.count, node = excluded.node, target = excluded.target, retain_until = excluded.retain_until, refusals = excluded.refusals",
            params![kind, ask, part, next.first_at, next.count, node, target, next.retain_until, next.refusals],
        )
        .map_err(failed)?;
        tx.commit().map_err(failed)
    }

    /// Since when this file keeps what approvals are used for: `now`, the
    /// first time it is asked, and that ever after.
    pub(crate) fn approved_uses_since(&self, now: Millis) -> Result<Millis, String> {
        let failed = |err: rusqlite::Error| format!("keys.db: {err}");
        let conn = self.conn();
        conn.execute("INSERT INTO meta (name, value) VALUES ('vault_approved_use_since', ?1) ON CONFLICT(name) DO NOTHING", [now]).map_err(failed)?;
        conn.query_row("SELECT value FROM meta WHERE name = 'vault_approved_use_since'", [], |row| row.get(0)).map_err(failed)
    }

    /// Spends every open link that approves the card share `ask` asks about
    /// (`SecretIntakeMode::CardApprove`), whoever made it: the share was
    /// answered or withdrawn. How many there were.
    pub(crate) fn burn_card_approve_links(&self, ask: &pill_proto::AskId) -> Result<usize, String> {
        self.conn()
            .execute(
                "DELETE FROM secret_intake_token WHERE CASE WHEN json_valid(spec) THEN json_extract(spec, '$.mode') = ?1 AND json_extract(spec, '$.ask') = ?2 ELSE 0 END",
                params![pill_proto::vault::SecretIntakeMode::CARD_APPROVE, ask.as_str()],
            )
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Remembers whether the value kept under `name` holds a sign-in, read
    /// as it is written (`secrets.list` tells it without opening one).
    fn note_held(conn: &Connection, name: &str, value: &str) -> Result<(), String> {
        let held = crate::signed_in::Held::is_held(value);
        conn.execute(
            "INSERT INTO secret_meta (name, held) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET held = excluded.held",
            params![name, held as i64],
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
    }

    /// Whether the secret kept under `name` holds a sign-in the hub keeps
    /// (`signed_in::Held`), from what was noted when it was written: a
    /// secret kept before that is opened once to tell, and noted then.
    /// Never false for one that could not be read.
    pub(crate) fn holds_sign_in(&self, name: &str) -> bool {
        // One the Vault password locks is none: a sign-in is never locked
        // (`Keys::vault_lock_enable` read its value as it locked it).
        let noted: Option<Option<i64>> = self
            .conn()
            .query_row("SELECT CASE s.vault_sealed WHEN 0 THEN m.held ELSE 0 END FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1", [name], |row| row.get(0))
            .optional()
            .ok()
            .flatten();
        match noted {
            // None kept: nothing to hold.
            None => false,
            Some(Some(held)) => held != 0,
            Some(None) => match self.try_secret_raw(name) {
                Ok(Some((value, _))) => {
                    let _ = Self::note_held(&self.conn(), name, &value);
                    crate::signed_in::Held::is_held(&value)
                }
                Ok(None) => false,
                // Unreadable: kept from an ask, as one the hub keeps.
                Err(_) => true,
            },
        }
    }

    /// Who the secret kept under `name` is kept for, if a `secret` part's
    /// answer kept it new ([`SecretOwner`]). None for any other.
    pub fn secret_owner(&self, name: &str) -> Option<SecretOwner> {
        self.conn()
            .query_row("SELECT m.owner FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.name = ?1", [name], |row| row.get::<_, Option<String>>(0))
            .optional()
            .ok()
            .flatten()
            .flatten()
            .and_then(|text| SecretOwner::read(&text))
    }

    /// When the secret kept under `name` was last set (put or renewed).
    /// None when none is kept. Never a value.
    pub(crate) fn secret_set_at(&self, name: &str) -> Option<Millis> {
        self.conn().query_row("SELECT set_at FROM secret WHERE name = ?1", [name], |row| row.get::<_, i64>(0)).optional().ok().flatten()
    }

    /// Every kept secret that has an owner, with it: what `secrets.list`
    /// and every routine's and job's reach read beside the record.
    pub fn secret_owners(&self) -> HashMap<String, SecretOwner> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare("SELECT m.name, m.owner FROM secret_meta m JOIN secret s ON s.name = m.name WHERE m.owner IS NOT NULL") else { return HashMap::new() };
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)));
        rows.map(|rows| rows.filter_map(Result::ok).filter_map(|(name, text)| SecretOwner::read(&text).map(|owner| (name, owner))).collect()).unwrap_or_default()
    }

    /// Gives a kept secret with no owner yet the one it should have had:
    /// a secret a sealed project's `secret` part kept new before owners
    /// were kept (B28), read from its answer once at the hub's start. One
    /// with an owner, or none kept, is left as it is. Whether it was given.
    pub(crate) fn own_if_unowned(&self, name: &str, owner: &SecretOwner) -> Result<bool, String> {
        let conn = self.conn();
        let changed = conn
            .execute(
                "INSERT INTO secret_meta (name, owner) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM secret WHERE name = ?1) \
                 ON CONFLICT(name) DO UPDATE SET owner = excluded.owner WHERE secret_meta.owner IS NULL",
                params![name, owner.text()],
            )
            .map_err(|err| err.to_string())?;
        drop(conn);
        if changed > 0 {
            self.secret_changed(name);
        }
        Ok(changed > 0)
    }

    /// Keeps a secret under a name the hub chose itself (a pasted key of a
    /// sandbox provider, a channel or a Git account), and remembers that it
    /// did, in one write: only such a secret is ever dropped when no row
    /// names it any more ([`Keys::hub_owns`]). A secret the member kept,
    /// whatever its name, is never marked so.
    pub(crate) fn put_hub_secret(&self, name: &str, value: &str, now: Millis) -> Result<u64, String> {
        self.put_hub_secret_over(name, value, now).map(|before| before.written())
    }

    /// As [`Keys::put_hub_secret`], with what was there before it, for
    /// [`Keys::undo_write`].
    pub(crate) fn put_hub_secret_over(&self, name: &str, value: &str, now: Millis) -> Result<authored::Before, String> {
        self.put_secret_with(name, value, now, Beside { hub: true, ..Beside::default() })
    }

    /// Keeps pill-router's key, as [`Keys::put_hub_secret`] does, with the
    /// address it was given for (`url`, checked), in one write: it is read
    /// for no other ([`Keys::try_pill_router_key`]). What was there before
    /// it, its address among it, for [`Keys::undo_write`].
    pub(crate) fn put_pill_router_key_over(&self, key: &str, url: &str, now: Millis) -> Result<authored::Before, String> {
        self.put_secret_with(PILL_ROUTER_SECRET_NAME, key, now, Beside { hub: true, bound_to: Some(url), ..Beside::default() })
    }

    /// [`Keys::put_pill_router_key_over`], where nothing is undone.
    #[cfg(test)]
    pub(crate) fn put_pill_router_key(&self, key: &str, url: &str, now: Millis) -> Result<u64, String> {
        self.put_pill_router_key_over(key, url, now).map(|before| before.written())
    }

    /// Notes `url` as the address pill-router's key was given for, where
    /// nothing says it of the key kept now: one kept by a hub from before
    /// that was noted, bound once at the hub's start to the address the
    /// record has. One bound already, to whatever address, is left as it is.
    /// Whether it was noted.
    pub(crate) fn bind_pill_router_key(&self, url: &str) -> Result<bool, String> {
        self.conn()
            .execute(
                "INSERT INTO secret_meta (name, bound_to, bound_version) SELECT name, ?2, version FROM secret WHERE name = ?1 \
                 ON CONFLICT(name) DO UPDATE SET bound_to = excluded.bound_to, bound_version = excluded.bound_version \
                 WHERE secret_meta.bound_version IS NOT excluded.bound_version",
                params![PILL_ROUTER_SECRET_NAME, url],
            )
            .map(|noted| noted > 0)
            .map_err(|err| err.to_string())
    }

    /// The address pill-router's key kept now was given for. None where none
    /// is kept, or nothing says it.
    pub(crate) fn pill_router_key_address(&self) -> Option<String> {
        self.conn()
            .query_row("SELECT m.bound_to FROM secret s JOIN secret_meta m ON m.name = s.name AND m.bound_version = s.version WHERE s.name = ?1", [PILL_ROUTER_SECRET_NAME], |row| row.get::<_, Option<String>>(0))
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// pill-router's key and its version, to send to `url` (as the record
    /// has it): the one way it is read to be sent, never [`Keys::secret`]
    /// or [`Keys::try_secret`], which know of no address. Whether one is
    /// kept, for which address, and the key itself are one look, so none put
    /// meanwhile is taken for the one looked for. Given for another address,
    /// whatever left it so (a change under way, or cut short: the hub ended
    /// in it, or its answer was lost), it is not opened. An error where it
    /// could not be read: never taken for none.
    pub(crate) fn try_pill_router_key(&self, url: &str) -> Result<PillRouterKey, String> {
        if let Some(why) = self.typed_refusal(PILL_ROUTER_SECRET_NAME) {
            return Err(why);
        }
        self.read_secret(PILL_ROUTER_SECRET_NAME, Some(url))
    }

    /// [`Keys::try_pill_router_key`], none where there is none for `url` or
    /// it could not be read: the last is logged.
    pub(crate) fn pill_router_key(&self, url: &str) -> Option<(zeroize::Zeroizing<String>, u64)> {
        match self.try_pill_router_key(url) {
            Ok(PillRouterKey::Found(found)) => Some(found),
            Ok(PillRouterKey::Missing | PillRouterKey::WrongAddress) => None,
            Err(why) => {
                eprintln!("pill-hub: {why}");
                None
            }
        }
    }

    /// The version of the secret kept under `name`, which is not opened.
    /// None when none is kept.
    pub(crate) fn secret_version(&self, name: &str) -> Option<u64> {
        self.conn().query_row("SELECT version FROM secret WHERE name = ?1", [name], |row| row.get::<_, i64>(0)).optional().ok().flatten().map(|version| version as u64)
    }

    /// Keeps a hub secret under `name` only where none is kept there now, in
    /// one write: a secret put back (a sign-in a refused change let go) never
    /// writes over a newer one kept meanwhile. Its version when kept; none
    /// when one was there already.
    pub(crate) fn put_hub_secret_if_absent(&self, name: &str, value: &str, now: Millis) -> Result<Option<u64>, String> {
        if name.trim().is_empty() || value.is_empty() {
            return Err("a secret needs a name and a value".into());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let version = Self::next_version(&tx, name)?;
        let sealed = self.kek.seal(value.as_bytes(), &seal::secret_aad(name, version))?;
        let added = tx
            .execute("INSERT INTO secret (name, value, version, set_at, vault_sealed) VALUES (?1, ?2, ?3, ?4, 0) ON CONFLICT(name) DO NOTHING", params![name, sealed, version as i64, now])
            .map_err(|err| err.to_string())?;
        if added != 1 {
            return Ok(None);
        }
        Self::note_version(&tx, name, version)?;
        Self::note_held(&tx, name, value)?;
        tx.execute("INSERT INTO hub_secret (name, made_at) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING", params![name, now]).map_err(|err| err.to_string())?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        self.secret_changed(name);
        Ok(Some(version))
    }

    /// Whether any secret is kept that is not the hub's own: one whose name
    /// is not `reserved`, that the hub did not choose the name of
    /// ([`Keys::hub_owns`]) and that holds no sign-in
    /// ([`Keys::holds_sign_in`]). One read, ended at the first found; only a
    /// secret kept before what it holds was noted is looked at on its own.
    pub(crate) fn keeps_any_not_hubs(&self, reserved: impl Fn(&str) -> bool) -> bool {
        let mut unnoted: Vec<String> = Vec::new();
        {
            let conn = self.conn();
            let Ok(mut stmt) = conn.prepare_cached(
                "SELECT s.name, CASE s.vault_sealed WHEN 0 THEN m.held ELSE 0 END FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE NOT EXISTS (SELECT 1 FROM hub_secret h WHERE h.name = s.name)",
            ) else {
                return false;
            };
            let Ok(rows) = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))) else { return false };
            for (name, held) in rows.flatten() {
                match held {
                    _ if reserved(&name) => {}
                    Some(0) => return true,
                    Some(_) => {}
                    None => unnoted.push(name),
                }
            }
        }
        unnoted.iter().any(|name| !self.holds_sign_in(name))
    }

    /// Whether the secret kept under `name` is one the hub chose the name
    /// of and kept itself ([`Keys::put_hub_secret`]).
    pub(crate) fn hub_owns(&self, name: &str) -> bool {
        self.conn()
            .query_row("SELECT 1 FROM hub_secret WHERE name = ?1 AND EXISTS (SELECT 1 FROM secret WHERE name = ?1)", [name], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// The version the next secret kept under `name` is given: above the
    /// one kept now and above every one kept before it.
    fn next_version(conn: &Connection, name: &str) -> Result<u64, String> {
        conn.query_row(
            "SELECT MAX(COALESCE((SELECT version FROM secret WHERE name = ?1), 0), \
                        COALESCE((SELECT last FROM secret_version WHERE name = ?1), 0)) + 1",
            [name],
            |row| row.get::<_, i64>(0),
        )
        .map(|version| version as u64)
        .map_err(|err| err.to_string())
    }

    /// Remembers the highest version kept under `name`, beyond the secret.
    fn note_version(conn: &Connection, name: &str, version: u64) -> Result<(), String> {
        conn.execute(
            "INSERT INTO secret_version (name, last) VALUES (?1, ?2) \
             ON CONFLICT(name) DO UPDATE SET last = MAX(secret_version.last, excluded.last)",
            params![name, version as i64],
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
    }

    /// Keeps a newer version of a secret only if the version kept is still
    /// `version`: a renewal never writes over one that was put in its place
    /// meanwhile. None when it was.
    pub(crate) fn put_secret_if(&self, name: &str, value: &str, version: u64, now: Millis) -> Result<Option<u64>, String> {
        if value.is_empty() {
            return Err("a secret needs a value".into());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        authored::archive(&tx, name)?;
        let next = Self::next_version(&tx, name)?;
        let sealed = self.kek.seal(value.as_bytes(), &seal::secret_aad(name, next))?;
        let changed = tx
            .execute(
                "UPDATE secret SET value = ?1, version = ?2, set_at = ?3, vault_sealed = 0 WHERE name = ?4 AND version = ?5",
                params![sealed, next as i64, now, name, version as i64],
            )
            .map_err(|err| err.to_string())?;
        if changed != 1 {
            return Ok(None);
        }
        Self::note_version(&tx, name, next)?;
        Self::note_held(&tx, name, value)?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        self.secret_changed(name);
        Ok(Some(next))
    }

    /// A secret and its version. None when none is kept, and when the one
    /// kept does not open (it is never read plain): that is logged. In the
    /// hub's own process alone: no read, tool or frame gives a value, and
    /// it is not on the crate's API (`test_secret` is, for tests alone).
    pub(crate) fn secret(&self, name: &str) -> Option<(String, u64)> {
        match self.try_secret(name) {
            Ok(found) => found,
            Err(why) => {
                eprintln!("pill-hub: {why}");
                None
            }
        }
    }

    /// [`Keys::secret`], for the hub's own integration tests alone (they
    /// read what a command kept): never called by the hub, and hidden from
    /// its documented API.
    #[doc(hidden)]
    pub fn test_secret(&self, name: &str) -> Option<(String, u64)> {
        self.try_secret_raw(name).ok().flatten()
    }

    /// Why a secret is never handed on as a value, when it is a vaulted
    /// typed one (VC-1): a card, a password, a TOTP key or the member's own
    /// fields are used only through the vault (`secret_card_fill`,
    /// `secret_totp_code`), never as a job's or a routine's variable, a
    /// profile's value, an MCP header or any other consumer's key. None for
    /// a plain one (`generic`, `api_key`) and one not kept. Says the name and
    /// the kind alone.
    pub(crate) fn typed_refusal(&self, name: &str) -> Option<String> {
        let kind = self.secret_typed(name)?.kind;
        (!kind.is_plain()).then(|| format!("`{name}` is a vaulted {} secret: it is never handed on as a value; use it through the vault (`secret_card_fill`, `secret_totp_code`)", kind.as_str()))
    }

    /// A plain secret and its version, or why the one kept was refused: a
    /// vaulted typed one ([`Keys::typed_refusal`]) is refused to every
    /// consumer of a value. The vault alone reads one, raw
    /// ([`Keys::try_secret_raw`]).
    pub(crate) fn try_secret(&self, name: &str) -> Result<Option<(String, u64)>, String> {
        if let Some(why) = self.typed_refusal(name) {
            return Err(why);
        }
        self.try_secret_raw(name)
    }

    /// A secret and its version whatever its kind, or why the one kept was
    /// refused: for the vault itself (a TOTP code, a card's field), the
    /// answer path's put-back, and what notes a secret's sign-in. Never
    /// for a value handed on. One the Vault password locks is refused
    /// ([`vault_lock::is_vault_locked_err`]), never read as it is sealed.
    pub(crate) fn try_secret_raw(&self, name: &str) -> Result<Option<(String, u64)>, String> {
        Ok(match self.read_secret(name, None)? {
            PillRouterKey::Found((mut value, version)) => Some((std::mem::take(&mut *value), version)),
            PillRouterKey::Missing | PillRouterKey::WrongAddress => None,
        })
    }

    /// [`Keys::try_secret_raw`]; with `bound_to`, only one kept for that
    /// address, read with it in one look: any other is not opened. With
    /// none, never [`PillRouterKey::WrongAddress`].
    fn read_secret(&self, name: &str, bound_to: Option<&str>) -> Result<PillRouterKey, String> {
        let row = self
            .conn()
            .query_row(
                "SELECT s.value, s.version, s.vault_sealed, CASE WHEN m.bound_version = s.version THEN m.bound_to END \
                 FROM secret s LEFT JOIN secret_meta m ON m.name = s.name WHERE s.name = ?1",
                [name],
                |row| Ok((sealed_of(row.get_ref(0)?, &format!("secret `{name}`")), row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)? != 0, row.get::<_, Option<String>>(3)?)),
            )
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        let Some((sealed, version, locked, bound)) = row else { return Ok(PillRouterKey::Missing) };
        if bound_to.is_some() && bound.as_deref() != bound_to {
            return Ok(PillRouterKey::WrongAddress);
        }
        if locked {
            return Err(vault_lock::vault_locked_err(name));
        }
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        let plain = self
            .kek
            .open(&sealed, &seal::secret_aad(name, version))
            .map_err(|err| format!("keys.db: secret `{name}`: {err}"))?;
        let value = String::from_utf8(plain).map_err(|_| format!("keys.db: secret `{name}` is not text"))?;
        Ok(PillRouterKey::Found((zeroize::Zeroizing::new(value), version)))
    }

    /// The names secrets are kept under, with each one's version. Never a
    /// value.
    pub fn secret_names(&self) -> Vec<(String, u64)> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare("SELECT name, version FROM secret ORDER BY name") else { return Vec::new() };
        let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64)));
        rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Lets a secret go. Its last version is remembered, so one kept under
    /// the name later is newer than it.
    pub fn drop_secret(&self, name: &str) -> Result<bool, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let kept: Option<i64> = tx
            .query_row("SELECT version FROM secret WHERE name = ?", [name], |row| row.get(0))
            .ok();
        if let Some(version) = kept {
            Self::note_version(&tx, name, version as u64)?;
        }
        let gone = tx.execute("DELETE FROM secret WHERE name = ?", [name]).map_err(|err| err.to_string())?;
        tx.execute("DELETE FROM hub_secret WHERE name = ?", [name]).map_err(|err| err.to_string())?;
        // Its owner and what was noted of it go with it: one kept again
        // under the name later is a new secret.
        tx.execute("DELETE FROM secret_meta WHERE name = ?", [name]).map_err(|err| err.to_string())?;
        // And every earlier version of it (AVW-1).
        authored::forget(&tx, name)?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        if gone > 0 {
            self.secret_changed(name);
        }
        Ok(gone > 0)
    }

    /// Lets a secret go only if the version kept is still `version`: what
    /// was put in its place meanwhile is never let go in its stead. Whether
    /// it was let go.
    pub(crate) fn drop_secret_if(&self, name: &str, version: u64) -> Result<bool, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let gone = tx.execute("DELETE FROM secret WHERE name = ?1 AND version = ?2", params![name, version as i64]).map_err(|err| err.to_string())?;
        if gone == 0 {
            return Ok(false);
        }
        Self::note_version(&tx, name, version)?;
        tx.execute("DELETE FROM hub_secret WHERE name = ?", [name]).map_err(|err| err.to_string())?;
        tx.execute("DELETE FROM secret_meta WHERE name = ?", [name]).map_err(|err| err.to_string())?;
        // And every earlier version of it (AVW-1).
        authored::forget(&tx, name)?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        self.secret_changed(name);
        Ok(true)
    }

    /// The hub's Ed25519 seed at the pill.link relay: the one kept, or one
    /// made now and kept. It lives sealed in `meta`, never in a file of its
    /// own and never among the secrets members see, and moves only inside
    /// `keys.db` when the hub moves. Two processes asking at once settle on
    /// one: the first kept wins. The plain seed is wiped when dropped.
    pub fn relay_identity_seed(&self) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
        if let Some(seed) = Self::relay_seed_of(&self.conn(), &self.kek)? {
            return Ok(seed);
        }
        let mut made = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(made.as_mut()).map_err(|err| format!("no randomness for the relay key: {err}"))?;
        self.keep_relay_seed(&made)
    }

    /// Keeps `seed` as the hub's relay seed unless one is kept already;
    /// answers the one kept either way.
    pub(crate) fn keep_relay_seed(&self, seed: &[u8; 32]) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
        let sealed = self.kek.seal(seed, seal::RELAY_IDENTITY_AAD)?;
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| format!("keys.db: {err}"))?;
        tx.execute("INSERT INTO meta (name, value) VALUES ('relay_identity', ?1) ON CONFLICT(name) DO NOTHING", params![sealed])
            .map_err(|err| format!("keys.db: {err}"))?;
        let kept = Self::relay_seed_of(&tx, &self.kek)?.ok_or("keys.db: the relay key was not kept")?;
        tx.commit().map_err(|err| format!("keys.db: {err}"))?;
        Ok(kept)
    }

    /// Lets the hub's relay seed go: on a hub demoted by a move, so the
    /// machine left behind cannot answer as the hub that moved. Whether
    /// one was kept.
    pub fn clear_relay_identity(&self) -> Result<bool, String> {
        let gone = self.conn().execute("DELETE FROM meta WHERE name = 'relay_identity'", []).map_err(|err| format!("keys.db: {err}"))?;
        Ok(gone > 0)
    }
}

impl Keys {
    /// The hub's own random secret a person's email is keyed under where a
    /// provider names no stable id for them (Muse Code's sign-in,
    /// [`crate::oauth::person_key`]): the one kept, or 32 random bytes made
    /// now and kept. Sealed in `meta` like the relay seed, never among the
    /// secrets members see, and its own: letting the relay seed go never
    /// changes who a sign-in is. Two processes asking at once settle on one:
    /// the first kept wins. Wiped from memory when dropped.
    pub(crate) fn person_key_secret(&self) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
        if let Some(kept) = Self::person_key_of(&self.conn(), &self.kek)? {
            return Ok(kept);
        }
        let mut made = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(made.as_mut()).map_err(|err| format!("no randomness for the person key: {err}"))?;
        let sealed = self.kek.seal(made.as_ref(), seal::PERSON_KEY_AAD)?;
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|err| format!("keys.db: {err}"))?;
        tx.execute("INSERT INTO meta (name, value) VALUES ('person_key', ?1) ON CONFLICT(name) DO NOTHING", params![sealed])
            .map_err(|err| format!("keys.db: {err}"))?;
        let kept = Self::person_key_of(&tx, &self.kek)?.ok_or("keys.db: the person key was not kept")?;
        tx.commit().map_err(|err| format!("keys.db: {err}"))?;
        Ok(kept)
    }

    fn person_key_of(conn: &Connection, kek: &Kek) -> Result<Option<zeroize::Zeroizing<[u8; 32]>>, String> {
        let row = conn
            .query_row("SELECT value FROM meta WHERE name = 'person_key'", [], |row| Ok(sealed_of(row.get_ref(0)?, "the person key")))
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        let Some(sealed) = row else { return Ok(None) };
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        let plain = zeroize::Zeroizing::new(kek.open(&sealed, seal::PERSON_KEY_AAD).map_err(|err| format!("keys.db: the person key: {err}"))?);
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        if plain.len() != key.len() {
            return Err("keys.db: the person key is not 32 bytes: refused".into());
        }
        key.copy_from_slice(&plain);
        Ok(Some(key))
    }

    /// The board's held claims as last kept: one sealed blob in `meta`,
    /// opened, wiped from memory when dropped. Like the relay seed it is
    /// never among the secrets members see or name, never given a version
    /// and never opened for a job's redaction. None when none is kept; a
    /// blob that does not open (put there by hand, or moved from another
    /// row) is let go and read as none. An error is only the file failing
    /// to be read: what is kept stays as it is.
    pub(crate) fn load_board_claims(&self) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, String> {
        let conn = self.conn();
        let row = conn
            .query_row("SELECT value FROM meta WHERE name = 'board_claims'", [], |row| Ok(sealed_of(row.get_ref(0)?, "the board's claims")))
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        let Some(sealed) = row else { return Ok(None) };
        match sealed.and_then(|sealed| self.kek.open(&sealed, seal::BOARD_CLAIMS_AAD)) {
            Ok(plain) => Ok(Some(zeroize::Zeroizing::new(plain))),
            Err(why) => {
                eprintln!("pill-hub: keys.db: the board's claims do not open ({why}): let go");
                conn.execute("DELETE FROM meta WHERE name = 'board_claims'", []).map_err(|err| format!("keys.db: {err}"))?;
                Ok(None)
            }
        }
    }

    /// Keeps the board's held claims, sealed, in place of those kept.
    pub(crate) fn save_board_claims(&self, plain: &[u8]) -> Result<(), String> {
        let sealed = self.kek.seal(plain, seal::BOARD_CLAIMS_AAD)?;
        self.conn()
            .execute(
                "INSERT INTO meta (name, value) VALUES ('board_claims', ?1) ON CONFLICT(name) DO UPDATE SET value = excluded.value",
                params![sealed],
            )
            .map(|_| ())
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Lets the board's held claims go. Whether any were kept.
    pub(crate) fn clear_board_claims(&self) -> Result<bool, String> {
        let gone = self.conn().execute("DELETE FROM meta WHERE name = 'board_claims'", []).map_err(|err| format!("keys.db: {err}"))?;
        Ok(gone > 0)
    }

    // -------------------------------------------------------- device pushes

    /// Keeps a device's push registration: its provider's token and its
    /// X25519 push key, each sealed under the master key and bound to the
    /// device (moved to another device's row, it no longer opens). Never in
    /// the record, never logged. Replaces what the device had.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn put_device_push(
        &self,
        device: &DeviceId,
        member: &MemberId,
        provider: pill_proto::notifications::PushProvider,
        environment: pill_proto::notifications::PushEnvironment,
        topic: Option<&str>,
        token: &str,
        public_key: &[u8; 32],
        now: Millis,
    ) -> Result<String, String> {
        let key_id = crate::push_crypto::push_key_id(public_key);
        let sealed_token = self.kek.seal(token.as_bytes(), &seal::device_push_aad("token", device.as_str()))?;
        let sealed_pubkey = self.kek.seal(public_key, &seal::device_push_aad("pubkey", device.as_str()))?;
        self.conn()
            .execute(
                "INSERT INTO device_push (device_id, member_id, provider, environment, topic, push_key_id, sealed_token, sealed_pubkey, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(device_id) DO UPDATE SET member_id = excluded.member_id, provider = excluded.provider, environment = excluded.environment, \
                 topic = excluded.topic, push_key_id = excluded.push_key_id, sealed_token = excluded.sealed_token, sealed_pubkey = excluded.sealed_pubkey, \
                 updated_at = excluded.updated_at",
                params![device.as_str(), member.as_str(), provider.as_str(), environment.as_str(), topic, key_id, sealed_token, sealed_pubkey, now],
            )
            .map_err(|err| format!("keys.db: {err}"))?;
        Ok(key_id)
    }

    /// A member's devices registered for pushes, each opened. One that does
    /// not open (moved by hand, another master key) is let go, never sent to.
    pub(crate) fn get_member_push_devices(&self, member: &MemberId) -> Result<Vec<DevicePush>, String> {
        type Kept = (String, String, String, Option<String>, String, Vec<u8>, Vec<u8>, i64);
        let rows: Vec<Kept> = {
            let conn = self.conn();
            let mut stmt = conn
                .prepare("SELECT device_id, provider, environment, topic, push_key_id, sealed_token, sealed_pubkey, updated_at FROM device_push WHERE member_id = ? ORDER BY device_id")
                .map_err(|err| format!("keys.db: {err}"))?;
            let rows = stmt
                .query_map([member.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?)))
                .map_err(|err| format!("keys.db: {err}"))?;
            rows.collect::<Result<_, _>>().map_err(|err| format!("keys.db: {err}"))?
        };
        let mut out = Vec::new();
        for (device, provider, environment, topic, push_key_id, sealed_token, sealed_pubkey, updated_at) in rows {
            let opened = (|| -> Result<DevicePush, String> {
                let id = DeviceId::parse(&device).map_err(|err| err.to_string())?;
                let provider = pill_proto::notifications::PushProvider::parse(&provider).ok_or("an unknown provider")?;
                let environment = pill_proto::notifications::PushEnvironment::parse(&environment).ok_or("an unknown environment")?;
                let token = self.kek.open(&sealed_token, &seal::device_push_aad("token", &device))?;
                let token = zeroize::Zeroizing::new(String::from_utf8(token).map_err(|_| "a token that is not text")?);
                let key = zeroize::Zeroizing::new(self.kek.open(&sealed_pubkey, &seal::device_push_aad("pubkey", &device))?);
                let public_key: [u8; 32] = key.as_slice().try_into().map_err(|_| "a push key that is not 32 bytes")?;
                Ok(DevicePush { device: id, member: member.clone(), provider, environment, topic, push_key_id, token, public_key, updated_at })
            })();
            match opened {
                Ok(push) => out.push(push),
                Err(why) => {
                    // The reason only: never what it held.
                    eprintln!("pill-hub: keys.db: a device's push registration does not open ({why}): let go");
                    let _ = self.remove_device_push_id(&device);
                }
            }
        }
        Ok(out)
    }

    /// Lets a device's push registration go: it unregistered, the relay
    /// said its token is dead, or the device was revoked. Whether one was
    /// kept.
    pub(crate) fn remove_device_push(&self, device: &DeviceId) -> Result<bool, String> {
        self.remove_device_push_id(device.as_str())
    }

    fn remove_device_push_id(&self, device: &str) -> Result<bool, String> {
        let gone = self.conn().execute("DELETE FROM device_push WHERE device_id = ?", [device]).map_err(|err| format!("keys.db: {err}"))?;
        Ok(gone > 0)
    }

    /// Every device registered for pushes, with its member and its push
    /// key's id (a digest, kept plain): never a token nor a key.
    pub(crate) fn push_device_ids(&self) -> Result<Vec<(DeviceId, MemberId, String)>, String> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT device_id, member_id, push_key_id FROM device_push").map_err(|err| format!("keys.db: {err}"))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
            .map_err(|err| format!("keys.db: {err}"))?;
        let mut out = Vec::new();
        for row in rows {
            let (device, member, key_id) = row.map_err(|err| format!("keys.db: {err}"))?;
            if let (Ok(device), Ok(member)) = (DeviceId::parse(&device), MemberId::parse(&member)) {
                out.push((device, member, key_id));
            }
        }
        Ok(out)
    }

    /// Lets a device's registration go only if it is still the one kept at
    /// `updated_at`: a relay's word on an older token never takes away a
    /// newer registration. Whether one was let go.
    pub(crate) fn remove_device_push_if(&self, device: &DeviceId, updated_at: Millis) -> Result<bool, String> {
        let gone = self
            .conn()
            .execute("DELETE FROM device_push WHERE device_id = ? AND updated_at = ?", params![device.as_str(), updated_at])
            .map_err(|err| format!("keys.db: {err}"))?;
        Ok(gone > 0)
    }

    /// Whether any board claims are kept, never what they are: for tests.
    pub fn board_claims_kept(&self) -> bool {
        self.conn()
            .query_row("SELECT 1 FROM meta WHERE name = 'board_claims'", [], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }
}

/// One of a member's sign-ins for Views that changed, as its watchers are
/// told it ([`Keys::on_page_auth_change`]): whose, its scope key and how it
/// stands now. Never its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageAuthChange {
    pub member: MemberId,
    /// `page:<spg_id>` or `workspace`.
    pub scope_key: String,
    pub status: PageAuthStatus,
}

/// What is told each change of a member's sign-ins for Views.
type PageAuthWatcher = Box<dyn Fn(&PageAuthChange) + Send>;

/// How a kept row stands, from its plain columns alone (never opened).
#[allow(clippy::too_many_arguments)]
fn page_auth_status_of(scope_key: &str, provider: &str, kind: &str, label: Option<String>, version: i64, updated_at: i64, expires_at: Option<i64>, now: Millis) -> PageAuthStatus {
    let scope = PageAuthScope::of_key(scope_key).map(|(scope, _)| scope).unwrap_or_default();
    PageAuthStatus {
        connected: true,
        provider: provider.to_owned(),
        scope,
        kind: PageAuthKind::parse(kind),
        account_label: label,
        updated_at: Some(updated_at),
        expires_at,
        expired: expires_at.is_some_and(|at| at <= now),
        version: Some(version as u64),
    }
}

impl Keys {
    /// Tells `watch` each change of a member's sign-ins for Views from now
    /// on, once it is written: connected, renewed by a run, or let go. A
    /// watcher kept again under the same `name` takes the place of the one
    /// before (so one made twice is told once). It is told whose and how it
    /// stands, never a value, and never blocks.
    pub fn on_page_auth_change(&self, name: &'static str, watch: impl Fn(&PageAuthChange) + Send + 'static) {
        let mut watchers = self.page_auth_watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        watchers.retain(|(kept, _)| *kept != name);
        watchers.push((name, Box::new(watch)));
    }

    fn page_auth_changed(&self, change: &PageAuthChange) {
        for (_, watch) in self.page_auth_watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
            watch(change);
        }
    }

    /// How a member's sign-in for Views stands, from what is kept beside it:
    /// never opened, never a value.
    pub fn page_auth_status(&self, member: &MemberId, scope_key: &str, provider: &str, now: Millis) -> Result<PageAuthStatus, String> {
        let row = self
            .conn()
            .query_row(
                "SELECT kind, account_label, version, updated_at, expires_at FROM page_auth WHERE member = ?1 AND scope = ?2 AND provider = ?3",
                params![member.as_str(), scope_key, provider],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, Option<i64>>(4)?)),
            )
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        Ok(match row {
            Some((kind, label, version, updated_at, expires_at)) => page_auth_status_of(scope_key, provider, &kind, label, version, updated_at, expires_at, now),
            None => PageAuthStatus::none(provider, PageAuthScope::of_key(scope_key).map(|(scope, _)| scope).unwrap_or_default()),
        })
    }

    /// Every sign-in a member keeps under any of `scope_keys`, by scope key
    /// then provider: never opened, never a value.
    pub fn page_auth_list(&self, member: &MemberId, scope_keys: &[String], now: Millis) -> Result<Vec<PageAuthStatus>, String> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT scope, provider, kind, account_label, version, updated_at, expires_at FROM page_auth WHERE member = ?1 ORDER BY scope, provider")
            .map_err(|err| format!("keys.db: {err}"))?;
        let rows = stmt
            .query_map(params![member.as_str()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, Option<String>>(3)?, row.get::<_, i64>(4)?, row.get::<_, i64>(5)?, row.get::<_, Option<i64>>(6)?))
            })
            .map_err(|err| format!("keys.db: {err}"))?;
        let mut out = Vec::new();
        for row in rows {
            let (scope, provider, kind, label, version, updated_at, expires_at) = row.map_err(|err| format!("keys.db: {err}"))?;
            if scope_keys.contains(&scope) {
                out.push(page_auth_status_of(&scope, &provider, &kind, label, version, updated_at, expires_at, now));
            }
        }
        Ok(out)
    }

    /// A member's sign-in for Views, opened, with its version. None when
    /// none is kept; refused when the one kept does not open under its own
    /// member, scope, provider and version. In the hub's own process alone:
    /// given to a run of that member's, never to a View, a frame or a log.
    pub(crate) fn page_auth_get(&self, member: &MemberId, scope_key: &str, provider: &str) -> Result<Option<(PageAuthBundle, u64)>, String> {
        let row = self
            .conn()
            .query_row(
                "SELECT sealed, version FROM page_auth WHERE member = ?1 AND scope = ?2 AND provider = ?3",
                params![member.as_str(), scope_key, provider],
                |row| Ok((sealed_of(row.get_ref(0)?, &format!("the sign-in `{provider}`")), row.get::<_, i64>(1)? as u64)),
            )
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        let Some((sealed, version)) = row else { return Ok(None) };
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        let plain = zeroize::Zeroizing::new(
            self.kek.open(&sealed, &seal::page_auth_aad(member.as_str(), scope_key, provider, version)).map_err(|err| format!("keys.db: the sign-in `{provider}`: {err}"))?,
        );
        let bundle: PageAuthBundle = serde_json::from_slice(&plain).map_err(|_| format!("keys.db: the sign-in `{provider}` is not one a View's action takes"))?;
        Ok(Some((bundle, version)))
    }

    /// The version the next sign-in kept under these keys is given: above
    /// the one kept now and above every one kept before it (a disconnect
    /// and a reconnect included), so a run's write-back of an older one
    /// never lands on a newer one.
    fn next_page_auth_version(conn: &Connection, member: &str, scope_key: &str, provider: &str) -> Result<u64, String> {
        conn.query_row(
            "SELECT MAX(COALESCE((SELECT version FROM page_auth WHERE member = ?1 AND scope = ?2 AND provider = ?3), 0), \
                        COALESCE((SELECT last FROM page_auth_version WHERE member = ?1 AND scope = ?2 AND provider = ?3), 0)) + 1",
            params![member, scope_key, provider],
            |row| row.get::<_, i64>(0),
        )
        .map(|version| version as u64)
        .map_err(|err| err.to_string())
    }

    fn note_page_auth_version(conn: &Connection, member: &str, scope_key: &str, provider: &str, version: u64) -> Result<(), String> {
        conn.execute(
            "INSERT INTO page_auth_version (member, scope, provider, last) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(member, scope, provider) DO UPDATE SET last = MAX(page_auth_version.last, excluded.last)",
            params![member, scope_key, provider, version as i64],
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
    }

    /// Seals a member's sign-in for Views under its member, scope, provider
    /// and its new version, and keeps it: a newer version of any kept there
    /// before. Refused when it does not check out, or when the member keeps
    /// [`PAGE_AUTH_PER_MEMBER_MOST`] others already. How it stands now.
    pub fn page_auth_put(&self, member: &MemberId, scope_key: &str, provider: &str, bundle: &PageAuthBundle, now: Millis) -> Result<PageAuthStatus, String> {
        bundle.validate()?;
        pill_proto::page_auth_provider(provider)?;
        if PageAuthScope::of_key(scope_key).is_none() {
            return Err(format!("`{scope_key}` is no sign-in's scope"));
        }
        let plain = zeroize::Zeroizing::new(serde_json::to_vec(bundle).map_err(|err| err.to_string())?);
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let others: i64 = tx
            .query_row("SELECT COUNT(*) FROM page_auth WHERE member = ?1 AND NOT (scope = ?2 AND provider = ?3)", params![member.as_str(), scope_key, provider], |row| row.get(0))
            .map_err(|err| err.to_string())?;
        if others as usize >= PAGE_AUTH_PER_MEMBER_MOST {
            return Err(format!("you keep {PAGE_AUTH_PER_MEMBER_MOST} sign-ins for Views already: disconnect one first"));
        }
        let version = Self::next_page_auth_version(&tx, member.as_str(), scope_key, provider)?;
        let sealed = self.kek.seal(&plain, &seal::page_auth_aad(member.as_str(), scope_key, provider, version))?;
        tx.execute(
            "INSERT INTO page_auth (member, scope, provider, kind, account_label, sealed, version, updated_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(member, scope, provider) DO UPDATE SET kind = excluded.kind, account_label = excluded.account_label, sealed = excluded.sealed, \
             version = excluded.version, updated_at = excluded.updated_at, expires_at = excluded.expires_at",
            params![member.as_str(), scope_key, provider, bundle.kind.as_str(), bundle.account_label, sealed, version as i64, now, bundle.expires_at],
        )
        .map_err(|err| err.to_string())?;
        Self::note_page_auth_version(&tx, member.as_str(), scope_key, provider, version)?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        let status = page_auth_status_of(scope_key, provider, bundle.kind.as_str(), bundle.account_label.clone(), version as i64, now, bundle.expires_at, now);
        self.page_auth_changed(&PageAuthChange { member: member.clone(), scope_key: scope_key.to_owned(), status: status.clone() });
        Ok(status)
    }

    /// Keeps a renewed sign-in (a run's refreshed token, its cookie jar
    /// written back) only if the version kept is still `expected`: a
    /// member's reconnect or disconnect meanwhile is never written over.
    /// None when it was; how it stands now when kept.
    pub(crate) fn page_auth_put_if(&self, member: &MemberId, scope_key: &str, provider: &str, bundle: &PageAuthBundle, expected: u64, now: Millis) -> Result<Option<PageAuthStatus>, String> {
        bundle.validate()?;
        let plain = zeroize::Zeroizing::new(serde_json::to_vec(bundle).map_err(|err| err.to_string())?);
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let next = Self::next_page_auth_version(&tx, member.as_str(), scope_key, provider)?;
        let sealed = self.kek.seal(&plain, &seal::page_auth_aad(member.as_str(), scope_key, provider, next))?;
        let changed = tx
            .execute(
                "UPDATE page_auth SET kind = ?1, account_label = ?2, sealed = ?3, version = ?4, updated_at = ?5, expires_at = ?6 \
                 WHERE member = ?7 AND scope = ?8 AND provider = ?9 AND version = ?10",
                params![bundle.kind.as_str(), bundle.account_label, sealed, next as i64, now, bundle.expires_at, member.as_str(), scope_key, provider, expected as i64],
            )
            .map_err(|err| err.to_string())?;
        if changed != 1 {
            return Ok(None);
        }
        Self::note_page_auth_version(&tx, member.as_str(), scope_key, provider, next)?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        let status = page_auth_status_of(scope_key, provider, bundle.kind.as_str(), bundle.account_label.clone(), next as i64, now, bundle.expires_at, now);
        self.page_auth_changed(&PageAuthChange { member: member.clone(), scope_key: scope_key.to_owned(), status: status.clone() });
        Ok(Some(status))
    }

    /// Lets a member's sign-in go. Its last version is remembered, so one
    /// kept again later is newer than it. Whether one was kept.
    pub fn page_auth_delete(&self, member: &MemberId, scope_key: &str, provider: &str) -> Result<bool, String> {
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        let kept: Option<i64> = tx
            .query_row("SELECT version FROM page_auth WHERE member = ?1 AND scope = ?2 AND provider = ?3", params![member.as_str(), scope_key, provider], |row| row.get(0))
            .optional()
            .map_err(|err| err.to_string())?;
        let Some(version) = kept else { return Ok(false) };
        Self::note_page_auth_version(&tx, member.as_str(), scope_key, provider, version as u64)?;
        tx.execute("DELETE FROM page_auth WHERE member = ?1 AND scope = ?2 AND provider = ?3", params![member.as_str(), scope_key, provider]).map_err(|err| err.to_string())?;
        tx.commit().map_err(|err| err.to_string())?;
        drop(conn);
        let scope = PageAuthScope::of_key(scope_key).map(|(scope, _)| scope).unwrap_or_default();
        self.page_auth_changed(&PageAuthChange { member: member.clone(), scope_key: scope_key.to_owned(), status: PageAuthStatus::none(provider, scope) });
        Ok(true)
    }

    /// Lets go every member's sign-ins for one View alone (`page:<id>`),
    /// and the versions remembered for them: the View is gone, and a View's
    /// id is never used again, so nothing is kept again over them. How many
    /// sign-ins went.
    pub fn page_auth_delete_for_page(&self, page: &SidebarPageId) -> Result<usize, String> {
        let scope_key = PageAuthScope::Page.key(Some(page))?;
        let held: Vec<(String, String)> = {
            let conn = self.conn();
            let mut stmt = conn.prepare("SELECT member, provider FROM page_auth WHERE scope = ?1").map_err(|err| format!("keys.db: {err}"))?;
            let rows = stmt.query_map(params![scope_key], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).map_err(|err| format!("keys.db: {err}"))?;
            rows.collect::<Result<_, _>>().map_err(|err| format!("keys.db: {err}"))?
        };
        let mut gone = 0;
        for (member, provider) in held {
            let Ok(member) = MemberId::parse(&member) else { continue };
            if self.page_auth_delete(&member, &scope_key, &provider)? {
                gone += 1;
            }
        }
        self.conn().execute("DELETE FROM page_auth_version WHERE scope = ?1", params![scope_key]).map_err(|err| format!("keys.db: {err}"))?;
        Ok(gone)
    }

    /// The Views any member keeps a View's own sign-in for, or a version
    /// of one let go.
    pub fn page_auth_pages(&self) -> Result<Vec<SidebarPageId>, String> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT scope FROM page_auth WHERE scope LIKE 'page:%' UNION SELECT scope FROM page_auth_version WHERE scope LIKE 'page:%'")
            .map_err(|err| format!("keys.db: {err}"))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).map_err(|err| format!("keys.db: {err}"))?;
        let scopes: Vec<String> = rows.collect::<Result<_, _>>().map_err(|err| format!("keys.db: {err}"))?;
        Ok(scopes.iter().filter_map(|key| PageAuthScope::of_key(key).and_then(|(_, page)| page)).collect())
    }
}

// ------------------------------------------------------- AppDrop drops

/// The version of how an AppDrop manage key is sealed
/// ([`seal::appdrop_drop_aad`]).
pub const APPDROP_KEY_VERSION: i64 = 1;
/// The longest manage key kept.
pub const APPDROP_MANAGE_KEY_MOST: usize = 512;

/// An AppDrop drop's manage key, opened: it publishes to the drop and
/// reads its crash reports. Never printed (`Debug` and `Display` say
/// `[REDACTED]`), wiped from memory when dropped, and used only inside the
/// hub's own calls to AppDrop.
#[derive(Clone, PartialEq, Eq)]
pub struct AppDropManageKey(zeroize::Zeroizing<String>);

impl AppDropManageKey {
    /// A key as AppDrop gave it: some text, no whitespace or control
    /// characters, at most [`APPDROP_MANAGE_KEY_MOST`] bytes.
    pub fn new(key: impl Into<String>) -> Result<AppDropManageKey, String> {
        let key = zeroize::Zeroizing::new(key.into());
        if key.is_empty() || key.len() > APPDROP_MANAGE_KEY_MOST || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("AppDrop's manage key is not one a drop keeps".into());
        }
        Ok(AppDropManageKey(key))
    }

    /// The key itself: for an `Authorization` header alone.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for AppDropManageKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppDropManageKey([REDACTED])")
    }
}

impl std::fmt::Display for AppDropManageKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// A drop kept for a scope: what it is, never its manage key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppDropDrop {
    /// `project:<prj_id>`, or `home`.
    pub scope: String,
    pub bundle_id: String,
    /// `ios`, `android` or `macos`.
    pub platform: String,
    pub drop_id: String,
    pub share_url: String,
    pub app_name: String,
    /// The version people see of the latest build, where it says one.
    pub latest_version: Option<String>,
    /// The latest build's number.
    pub latest_build: String,
    pub revision: u64,
    pub artifact_type: String,
    /// Whether the latest build carries its app's icon.
    pub has_icon: bool,
    /// The latest build's size, as it went up.
    pub size_bytes: u64,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// Whether it is the drop a new build of its app and platform goes to
    /// in its scope: one superseded by `new_drop: true` is kept, its key
    /// with it, so its link stays live and its crash reports readable by
    /// its id. As read; [`Keys::appdrop_save`] always keeps the drop it is
    /// given as the active one.
    pub active: bool,
}

/// A drop's share link, as AppDrop serves it: `https://appdrop.app/d/<id>`,
/// and never any other host or path.
pub fn appdrop_share_url(drop_id: &str) -> String {
    format!("https://appdrop.app/d/{drop_id}")
}

/// Whether `scope` is one a drop is kept under: `home`, or
/// `project:<prj_id>`.
pub fn appdrop_scope_ok(scope: &str) -> bool {
    scope == "home" || scope.strip_prefix("project:").is_some_and(|id| id.parse::<ProjectId>().is_ok())
}

/// A drop's fields as a row keeps them: refused when one is not what a
/// drop has.
fn appdrop_row_check(drop: &AppDropDrop) -> Result<(), String> {
    if !appdrop_scope_ok(&drop.scope) {
        return Err(format!("{:?} is not a scope an AppDrop drop is kept under", drop.scope));
    }
    if !pill_proto::integrations_exec::appdrop_drop_id_ok(&drop.drop_id) {
        return Err("that is not an AppDrop drop's id".into());
    }
    if !matches!(drop.platform.as_str(), "ios" | "android" | "macos") {
        return Err(format!("{:?} is not a platform AppDrop serves", drop.platform));
    }
    let plain = |what: &str, value: &str, most: usize| -> Result<(), String> {
        if value.trim().is_empty() || value.len() > most || value.chars().any(char::is_control) {
            return Err(format!("an AppDrop drop's {what} is not one a drop keeps"));
        }
        Ok(())
    };
    plain("bundle id", &drop.bundle_id, 255)?;
    plain("link", &drop.share_url, 512)?;
    plain("name", &drop.app_name, 200)?;
    plain("build", &drop.latest_build, 64)?;
    plain("kind of build", &drop.artifact_type, 16)?;
    if let Some(version) = &drop.latest_version {
        plain("version", version, 64)?;
    }
    // A share link on appdrop.app for this very drop, never a manage or
    // claim link (those carry a key) nor another host's.
    if drop.share_url != appdrop_share_url(&drop.drop_id) {
        return Err(format!("an AppDrop drop keeps its share link alone: {}", appdrop_share_url(&drop.drop_id)));
    }
    Ok(())
}

const APPDROP_COLUMNS: &str = "scope, bundle_id, platform, drop_id, share_url, app_name, latest_version, latest_build, revision, artifact_type, has_icon, size_bytes, created_at, updated_at, active";

fn appdrop_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AppDropDrop> {
    Ok(AppDropDrop {
        scope: row.get(0)?,
        bundle_id: row.get(1)?,
        platform: row.get(2)?,
        drop_id: row.get(3)?,
        share_url: row.get(4)?,
        app_name: row.get(5)?,
        latest_version: row.get(6)?,
        latest_build: row.get(7)?,
        revision: row.get::<_, i64>(8)?.max(0) as u64,
        artifact_type: row.get(9)?,
        has_icon: row.get::<_, i64>(10)? != 0,
        size_bytes: row.get::<_, i64>(11)?.max(0) as u64,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        active: row.get::<_, i64>(14)? != 0,
    })
}

impl Keys {
    /// Keeps `drop` and its manage key, sealed to its scope, drop, app and
    /// platform, as the active drop for that app and platform in that
    /// scope. A drop already active for them that is another is kept as it
    /// is but superseded (`active = 0`), its key never overwritten or
    /// removed, in the same transaction. Refused when the drop is already
    /// kept in that scope for another app or platform. Its `created_at` is
    /// the first time it was kept.
    pub(crate) fn appdrop_save(&self, drop: &AppDropDrop, key: &AppDropManageKey) -> Result<(), String> {
        appdrop_row_check(drop)?;
        let sealed = self.kek.seal(key.expose().as_bytes(), &seal::appdrop_drop_aad(&drop.scope, &drop.drop_id, &drop.bundle_id, &drop.platform))?;
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(|err| format!("keys.db: {err}"))?;
        let elsewhere: Option<(String, String)> = tx
            .query_row("SELECT bundle_id, platform FROM appdrop_drop WHERE scope = ?1 AND drop_id = ?2", params![drop.scope, drop.drop_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        if elsewhere.is_some_and(|(bundle, platform)| bundle != drop.bundle_id || platform != drop.platform) {
            return Err("that AppDrop drop is already kept here for another app or platform".into());
        }
        // The drop it replaces stays, key and all: its link is still live.
        tx.execute(
            "UPDATE appdrop_drop SET active = 0 WHERE scope = ?1 AND bundle_id = ?2 AND platform = ?3 AND active = 1 AND drop_id != ?4",
            params![drop.scope, drop.bundle_id, drop.platform, drop.drop_id],
        )
        .map_err(|err| format!("keys.db: {err}"))?;
        tx.execute(
            "INSERT INTO appdrop_drop (scope, bundle_id, platform, drop_id, share_url, app_name, latest_version, latest_build, revision, artifact_type, sealed_manage_key, key_version, created_at, updated_at, has_icon, size_bytes, active) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 1) \
             ON CONFLICT (scope, drop_id) DO UPDATE SET share_url = excluded.share_url, app_name = excluded.app_name, \
             latest_version = excluded.latest_version, latest_build = excluded.latest_build, revision = excluded.revision, artifact_type = excluded.artifact_type, \
             has_icon = excluded.has_icon, size_bytes = excluded.size_bytes, sealed_manage_key = excluded.sealed_manage_key, key_version = excluded.key_version, updated_at = excluded.updated_at, active = 1",
            params![
                drop.scope,
                drop.bundle_id,
                drop.platform,
                drop.drop_id,
                drop.share_url,
                drop.app_name,
                drop.latest_version,
                drop.latest_build,
                drop.revision as i64,
                drop.artifact_type,
                sealed,
                APPDROP_KEY_VERSION,
                drop.created_at,
                drop.updated_at,
                i64::from(drop.has_icon),
                drop.size_bytes.min(i64::MAX as u64) as i64
            ],
        )
        .map_err(|err| format!("keys.db: {err}"))?;
        tx.commit().map_err(|err| format!("keys.db: {err}"))
    }

    /// The active drop kept for `scope`, by its app and platform: what it
    /// is, never its key. A superseded one is never it.
    pub fn appdrop_get(&self, scope: &str, bundle_id: &str, platform: &str) -> Result<Option<AppDropDrop>, String> {
        self.conn()
            .query_row(&format!("SELECT {APPDROP_COLUMNS} FROM appdrop_drop WHERE scope = ?1 AND bundle_id = ?2 AND platform = ?3 AND active = 1"), params![scope, bundle_id, platform], appdrop_row)
            .optional()
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// A drop kept for `scope`, by its id: what it is, never its key. One
    /// kept for another scope is none.
    pub fn appdrop_get_by_id(&self, scope: &str, drop_id: &str) -> Result<Option<AppDropDrop>, String> {
        self.conn()
            .query_row(&format!("SELECT {APPDROP_COLUMNS} FROM appdrop_drop WHERE scope = ?1 AND drop_id = ?2"), params![scope, drop_id], appdrop_row)
            .optional()
            .map_err(|err| format!("keys.db: {err}"))
    }

    /// Every drop kept for `scope`, superseded ones included: the active
    /// first, then latest first; what each is, never a key.
    pub fn appdrop_list(&self, scope: &str) -> Result<Vec<AppDropDrop>, String> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!("SELECT {APPDROP_COLUMNS} FROM appdrop_drop WHERE scope = ?1 ORDER BY active DESC, updated_at DESC, drop_id")).map_err(|err| format!("keys.db: {err}"))?;
        let rows = stmt.query_map(params![scope], appdrop_row).map_err(|err| format!("keys.db: {err}"))?;
        rows.collect::<Result<_, _>>().map_err(|err| format!("keys.db: {err}"))
    }

    /// A drop kept for `scope` by its id, active or superseded, with its
    /// manage key opened. None when none is kept there; refused when the key kept does not
    /// open under its own scope, drop, app and platform (moved from another
    /// row, or changed). In the hub's own process alone.
    pub(crate) fn appdrop_manage_key(&self, scope: &str, drop_id: &str) -> Result<Option<(AppDropDrop, AppDropManageKey)>, String> {
        let row = self
            .conn()
            .query_row(&format!("SELECT {APPDROP_COLUMNS}, sealed_manage_key FROM appdrop_drop WHERE scope = ?1 AND drop_id = ?2"), params![scope, drop_id], |row| {
                Ok((appdrop_row(row)?, sealed_of(row.get_ref(15)?, "an AppDrop drop's key")))
            })
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?;
        let Some((drop, sealed)) = row else { return Ok(None) };
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        let plain = zeroize::Zeroizing::new(
            self.kek.open(&sealed, &seal::appdrop_drop_aad(&drop.scope, &drop.drop_id, &drop.bundle_id, &drop.platform)).map_err(|err| format!("keys.db: an AppDrop drop's key: {err}"))?,
        );
        let text = std::str::from_utf8(&plain).map_err(|_| "keys.db: an AppDrop drop's key is not text".to_owned())?;
        Ok(Some((drop, AppDropManageKey::new(text)?)))
    }

    /// A new build of a kept drop noted, its key left as it is sealed:
    /// its link, name, versions and revision. False when no such drop is
    /// kept for `scope`.
    pub(crate) fn appdrop_note_build(&self, scope: &str, drop_id: &str, update: &AppDropDrop) -> Result<bool, String> {
        let Some(mut kept) = self.appdrop_get_by_id(scope, drop_id)? else { return Ok(false) };
        kept.share_url = update.share_url.clone();
        kept.app_name = update.app_name.clone();
        kept.latest_version = update.latest_version.clone();
        kept.latest_build = update.latest_build.clone();
        kept.revision = update.revision.max(kept.revision);
        kept.artifact_type = update.artifact_type.clone();
        kept.has_icon = update.has_icon;
        kept.size_bytes = update.size_bytes;
        kept.updated_at = update.updated_at;
        appdrop_row_check(&kept)?;
        let changed = self
            .conn()
            .execute(
                "UPDATE appdrop_drop SET share_url = ?3, app_name = ?4, latest_version = ?5, latest_build = ?6, revision = ?7, artifact_type = ?8, updated_at = ?9, has_icon = ?10, size_bytes = ?11 WHERE scope = ?1 AND drop_id = ?2",
                params![scope, drop_id, kept.share_url, kept.app_name, kept.latest_version, kept.latest_build, kept.revision as i64, kept.artifact_type, kept.updated_at, i64::from(kept.has_icon), kept.size_bytes.min(i64::MAX as u64) as i64],
            )
            .map_err(|err| format!("keys.db: {err}"))?;
        Ok(changed == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-keys-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The links to one card's share go together, whoever made them; no
    /// other form's does, nor one whose spec reads as nothing.
    #[test]
    fn the_links_to_one_card_share_go_together_and_no_others() {
        let dir = scratch("card-links");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let ask = |n: u8| pill_proto::AskId::parse(&format!("ask_01JD00000000000000000000{n:02}")).unwrap();
        let spec = |mode: &str, n: u8| serde_json::json!({ "mode": mode, "ask": ask(n) }).to_string();
        for (digest, spec) in [("a", spec("card_approve", 1)), ("b", spec("card_approve", 1)), ("other", spec("card_approve", 2)), ("unlock", spec("vault_unlock", 1)), ("torn", "{".to_owned())] {
            keys.put_intake_token(digest, &spec, digest, 1, 100).unwrap();
        }
        assert_eq!(keys.burn_card_approve_links(&ask(1)), Ok(2));
        let left: Vec<&str> = ["a", "b", "other", "unlock", "torn"].into_iter().filter(|digest| keys.intake_spec(digest, 2).is_some()).collect();
        assert_eq!(left, ["other", "unlock", "torn"]);
        assert_eq!(keys.burn_card_approve_links(&ask(1)), Ok(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A secret is let go by version only while that version is the one
    /// kept: a stale answer never lets a newer one go, and one kept again
    /// after is newer still (IC-3 Review 2 M-b).
    #[test]
    fn a_secret_is_let_go_by_version_only_while_it_is_kept() {
        let dir = scratch("drop-if");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let tested = keys.put_hub_secret("remote_mcp:browser-use-cloud:ipf_a", "key-a-0123456789", 1).unwrap();
        let newer = keys.put_hub_secret("remote_mcp:browser-use-cloud:ipf_a", "key-b-0123456789", 2).unwrap();
        assert!(newer > tested);
        assert!(!keys.drop_secret_if("remote_mcp:browser-use-cloud:ipf_a", tested).unwrap(), "key B is never let go for key A");
        assert_eq!(keys.secret("remote_mcp:browser-use-cloud:ipf_a").map(|(value, _)| value).as_deref(), Some("key-b-0123456789"));
        assert!(keys.drop_secret_if("remote_mcp:browser-use-cloud:ipf_a", newer).unwrap());
        assert!(keys.secret("remote_mcp:browser-use-cloud:ipf_a").is_none());
        assert!(!keys.drop_secret_if("remote_mcp:browser-use-cloud:ipf_a", newer).unwrap(), "none kept: nothing to let go");
        let again = keys.put_hub_secret("remote_mcp:browser-use-cloud:ipf_a", "key-c-0123456789", 3).unwrap();
        assert!(again > newer, "kept again after, it is newer than the one let go");
    }

    /// pill-router's key is kept with the address it was given for, in one
    /// write, and read for no other. What an earlier key was kept for is
    /// never taken as a later one's (one a hub from before this put), which
    /// is bound once, and one bound already is left as it is.
    #[test]
    fn pill_routers_key_is_read_for_its_own_address_alone() {
        let dir = std::env::temp_dir().join(format!("pill-hub-router-key-{}-{}", std::process::id(), random_hex(4).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let (one, two) = ("http://127.0.0.1:1", "http://127.0.0.1:2");
        let keys = Keys::open(&db, &local).unwrap();
        let read = |keys: &Keys, url: &str| keys.pill_router_key(url).map(|(key, _)| key.to_string());
        assert!(!keys.bind_pill_router_key(one).unwrap(), "none kept: nothing to bind");
        assert_eq!((read(&keys, one), keys.pill_router_key_address()), (None, None));

        let first = keys.put_pill_router_key("sk-one", one, 1).unwrap();
        assert!(keys.hub_owns(PILL_ROUTER_SECRET_NAME));
        assert_eq!(keys.secret_version(PILL_ROUTER_SECRET_NAME), Some(first));
        assert_eq!((read(&keys, one).as_deref(), read(&keys, two)), (Some("sk-one"), None));
        assert!(!keys.bind_pill_router_key(two).unwrap(), "bound already");
        assert_eq!(keys.pill_router_key_address().as_deref(), Some(one));
        let second = keys.put_pill_router_key("sk-two", two, 2).unwrap();
        assert!(second > first);
        assert_eq!((read(&keys, one), read(&keys, two).as_deref()), (None, Some("sk-two")));

        // Put by an earlier hub, which leaves the older binding beside it.
        keys.put_hub_secret(PILL_ROUTER_SECRET_NAME, "sk-earlier", 3).unwrap();
        assert_eq!((read(&keys, one), read(&keys, two)), (None, None));
        assert!(keys.bind_pill_router_key(one).unwrap());
        assert_eq!((read(&keys, one).as_deref(), read(&keys, two)), (Some("sk-earlier"), None));

        // A store made before the address was noted: opened, its key kept.
        drop(keys);
        let raw = Connection::open(&db).unwrap();
        raw.execute_batch("ALTER TABLE secret_meta DROP COLUMN bound_to; ALTER TABLE secret_meta DROP COLUMN bound_version;").unwrap();
        drop(raw);
        let keys = Keys::open(&db, &local).unwrap();
        assert_eq!(read(&keys, one), None);
        assert!(keys.bind_pill_router_key(one).unwrap());
        assert_eq!(read(&keys, one).as_deref(), Some("sk-earlier"));

        // Let go, its address goes with it.
        assert!(keys.drop_secret(PILL_ROUTER_SECRET_NAME).unwrap());
        assert_eq!((read(&keys, one), keys.pill_router_key_address()), (None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_node_is_admitted_only_with_its_own_key_as_the_record_has_it() {
        let dir = scratch("admit");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let mut ids = IdGen::new();
        let (one, other): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let row = |revoked: bool| pill_proto::Node {
            vm_reach: None,
            microvm: None,
            cua: Default::default(),
            computer_use: None,
            sandbox: None,
            placed: false,
            paired_by: None,
            remote_commands: false,
            remote_commands_sent: false,
            folder_access: None,
            retention: Default::default(),
            storage: None,
            agent_managed: None,
            threads_dir: None,
            capacity: None,
            vm: pill_proto::VmSettings::default(),
            id: one.clone(),
            name: "the first machine".into(),
            public_key: digest("its key"),
            last_seen: None,
            revoked,
            carries: Default::default(),
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            state: Default::default(),
            os: String::new(),
            rev: pill_proto::Revision(1),
            created_rev: pill_proto::Revision(1),
        };
        // Nothing read yet: what it holds is not the record's.
        assert!(!keys.current());
        keys.mirror(&[row(false)], &[]);
        assert!(keys.current());
        assert_eq!(keys.admits(&one, "its key"), Admit::Yes { name: "the first machine".into() });
        assert_eq!(keys.admits(&one, "another key"), Admit::WrongKey);
        assert_eq!(keys.admits(&other, "its key"), Admit::Unpaired);
        // A read that failed leaves it held, but no longer current.
        keys.stale();
        assert!(!keys.current());
        keys.mirror(&[row(true)], &[]);
        assert!(keys.current());
        assert_eq!(keys.admits(&one, "its key"), Admit::Revoked);
        // Nothing of it is written to the file.
        drop(keys);
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        assert_eq!(keys.admits(&one, "its key"), Admit::Unpaired);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_secret_the_hub_kept_under_its_own_name_is_the_hubs() {
        let dir = scratch("hub-owned");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        keys.put_secret("sandbox:mine", "the member's", 1).unwrap();
        keys.put_hub_secret("sandbox:boat.dev", "pasted", 1).unwrap();
        assert!(!keys.hub_owns("sandbox:mine"), "a name like the hub's is not enough");
        assert!(keys.hub_owns("sandbox:boat.dev"));
        // Kept across a restart; dropped, it is no longer the hub's.
        drop(keys);
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        assert!(keys.hub_owns("sandbox:boat.dev"));
        assert!(keys.drop_secret("sandbox:boat.dev").unwrap());
        assert!(!keys.hub_owns("sandbox:boat.dev"));
        keys.put_secret("sandbox:boat.dev", "now the member's", 2).unwrap();
        assert!(!keys.hub_owns("sandbox:boat.dev"), "kept again by the member, it is his");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Track 3 (R1, Minor 1): a secret kept for an owner keeps it through
    /// every value written over it, across a restart, and loses it only
    /// when dropped; whether one holds a sign-in is told without opening it
    /// once noted, and noted for one kept before notes were kept.
    #[test]
    fn a_secrets_owner_and_sign_in_are_kept_beside_it_until_it_is_dropped() {
        let dir = scratch("owners");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let project = ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        keys.put_secret_owned("S_TOKEN", "sealed-value-0123456789", 1, &SecretOwner::Project(project.clone())).unwrap();
        keys.put_secret_owned("W_TOKEN", "workspace-value-0123456789", 1, &SecretOwner::Workspace).unwrap();
        keys.put_secret("PLAIN", "plain-value-0123456789", 1).unwrap();
        assert_eq!(keys.secret_owner("S_TOKEN"), Some(SecretOwner::Project(project.clone())));
        assert_eq!(keys.secret_owner("W_TOKEN"), Some(SecretOwner::Workspace));
        assert_eq!(keys.secret_owner("PLAIN"), None);
        // Written over (a refusal put back, Settings, a replace): still its.
        keys.put_secret("S_TOKEN", "a-newer-value-0123456789", 2).unwrap();
        assert_eq!(keys.secret_owner("S_TOKEN"), Some(SecretOwner::Project(project.clone())));
        // Across a restart.
        drop(keys);
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let owners = keys.secret_owners();
        assert_eq!(owners.len(), 2, "{owners:?}");
        assert_eq!(owners.get("S_TOKEN"), Some(&SecretOwner::Project(project.clone())));
        // Given one only while it has none.
        assert!(!keys.own_if_unowned("S_TOKEN", &SecretOwner::Workspace).unwrap());
        assert!(keys.own_if_unowned("PLAIN", &SecretOwner::Project(project.clone())).unwrap());
        assert!(!keys.own_if_unowned("NOT_KEPT", &SecretOwner::Workspace).unwrap());
        assert_eq!(keys.secret_owner("NOT_KEPT"), None);
        // Dropped: the owner goes with it; kept again, it is new.
        assert!(keys.drop_secret("S_TOKEN").unwrap());
        assert_eq!(keys.secret_owner("S_TOKEN"), None);
        keys.put_secret("S_TOKEN", "kept-again-0123456789", 3).unwrap();
        assert_eq!(keys.secret_owner("S_TOKEN"), None);
        // A sign-in held, told from what was noted.
        let held = serde_json::json!({ "pill_sign_in": 1, "access": "an-access-token" }).to_string();
        if crate::signed_in::Held::is_held(&held) {
            keys.put_secret("account:Claude", &held, 4).unwrap();
            assert!(keys.holds_sign_in("account:Claude"));
        }
        assert!(!keys.holds_sign_in("PLAIN") && !keys.holds_sign_in("NOT_KEPT"));
        // One kept before notes were: opened once, then noted.
        keys.conn().execute("DELETE FROM secret_meta WHERE name = 'PLAIN'", []).unwrap();
        assert!(!keys.holds_sign_in("PLAIN"));
        let noted: Option<i64> = keys.conn().query_row("SELECT held FROM secret_meta WHERE name = 'PLAIN'", [], |row| row.get(0)).unwrap();
        assert_eq!(noted, Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_secret_dropped_and_kept_again_is_newer_than_every_one_before() {
        let dir = scratch("versions");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        assert_eq!(keys.put_secret("account:Claude Max", "first", 1).unwrap(), 1);
        assert_eq!(keys.put_secret("account:Claude Max", "second", 2).unwrap(), 2);
        assert_eq!(keys.put_secret_if("account:Claude Max", "renewed", 2, 3).unwrap(), Some(3));
        assert_eq!(keys.put_secret_if("account:Claude Max", "late", 2, 4).unwrap(), None);
        assert!(keys.drop_secret("account:Claude Max").unwrap());
        assert!(keys.secret("account:Claude Max").is_none());
        // Kept again after it was dropped: never back at 1.
        assert_eq!(keys.put_secret("account:Claude Max", "fresh", 5).unwrap(), 4);
        assert_eq!(keys.secret("account:Claude Max").unwrap(), ("fresh".to_owned(), 4));
        // Across the hub starting again too.
        assert!(keys.drop_secret("account:Claude Max").unwrap());
        drop(keys);
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        assert_eq!(keys.put_secret("account:Claude Max", "after a restart", 6).unwrap(), 5);
        // Another name keeps its own count.
        assert_eq!(keys.put_secret("account:Other", "x", 7).unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn the_files_are_the_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        for file in ["keys.db", "local.key"] {
            let mode = std::fs::metadata(dir.join(file)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{file}");
        }
        let mode = std::fs::metadata(dir.join(kek::MASTER_FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o400, "a master key made for a test folder is a file only its owner can read");
        assert!(keys.is_local_key(keys.local_key()));
        assert!(!keys.is_local_key("something else"));
        assert_eq!(keys.local_key().len(), 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L-5: one others could read is made the owner's alone and kept: this
    /// hub is told from another by it.
    #[test]
    #[cfg(unix)]
    fn a_local_key_others_could_read_is_tightened_and_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("loose");
        let path = dir.join("local.key");
        let mode = |name: &str| std::fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
        let made = local_key(&path).unwrap();
        for loose in [0o644, 0o640, 0o606] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(loose)).unwrap();
            assert_eq!(*local_key(&path).unwrap(), *made);
            assert_eq!(mode("local.key"), 0o600);
        }
        // The lock it is opened under too, an earlier hub's included.
        std::fs::write(dir.join(os_store::KeyLock::NAME), "").unwrap();
        std::fs::set_permissions(dir.join(os_store::KeyLock::NAME), std::fs::Permissions::from_mode(0o666)).unwrap();
        drop(os_store::KeyLock::take(&dir).unwrap());
        assert_eq!(mode(os_store::KeyLock::NAME), 0o600);
        std::fs::remove_file(dir.join(os_store::KeyLock::NAME)).unwrap();
        drop(os_store::KeyLock::take(&dir).unwrap());
        assert_eq!(mode(os_store::KeyLock::NAME), 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn openers_of_one_fresh_folder_at_once_agree_on_its_key() {
        let dir = scratch("together");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let opened: Vec<Result<Keys, String>> = std::thread::scope(|scope| {
            let openers: Vec<_> = (0..4).map(|_| scope.spawn(|| Keys::open(&db, &local))).collect();
            openers.into_iter().map(|one| one.join().unwrap()).collect()
        });
        let opened: Vec<Keys> = opened.into_iter().map(|one| one.unwrap()).collect();
        // Each sealed what it keeps under the one key: a secret kept by one
        // opens in every other, and in the file opened again after.
        opened[0].put_secret("account:a", "value", 1).unwrap();
        for keys in &opened {
            assert_eq!(keys.secret("account:a").unwrap().0, "value");
            assert_eq!(keys.local_key(), opened[0].local_key());
        }
        drop(opened);
        assert_eq!(Keys::open(&db, &local).unwrap().secret("account:a").unwrap().0, "value");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn the_files_are_the_owners_alone() {
        let dir = scratch("mode");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        for file in ["keys.db", "local.key", kek::MASTER_FILE] {
            os_store::windows::check_private(&dir.join(file)).unwrap_or_else(|err| panic!("{file}: {err}"));
        }
        assert!(keys.is_local_key(keys.local_key()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new thread's id; `_n` only tells two apart in a test's text.
    fn thread(_n: u8) -> ThreadId {
        IdGen::new().id(1)
    }

    fn find(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn secrets_and_tokens_round_trip_sealed_across_a_restart() {
        let dir = scratch("roundtrip");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let one = thread(0);
        let keys = Keys::open(&db, &local).unwrap();
        assert_eq!(keys.put_secret("account:a", "first-value", 1).unwrap(), 1);
        assert_eq!(keys.put_secret("account:a", "second-value", 2).unwrap(), 2);
        assert_eq!(keys.put_secret("account:b", "other-value", 3).unwrap(), 1);
        keys.put_token(&one, "tok-abc", 4).unwrap();
        assert!(keys.drop_secret("account:b").unwrap());
        drop(keys);
        let keys = Keys::open(&db, &local).unwrap();
        assert_eq!(keys.secret("account:a").unwrap(), ("second-value".to_owned(), 2));
        assert!(keys.secret("account:b").is_none());
        assert_eq!(keys.put_secret_if("account:a", "third-value", 2, 5).unwrap(), Some(3));
        assert_eq!(keys.tokens().unwrap(), vec![(one.clone(), "tok-abc".to_owned())]);
        drop(keys);
        // Through Tokens too: the same token after the hub starts again.
        let keys = std::sync::Arc::new(Keys::open(&db, &local).unwrap());
        assert_eq!(keys.secret("account:a").unwrap(), ("third-value".to_owned(), 3));
        let tokens = crate::tokens::Tokens::load(keys.clone()).unwrap();
        assert_eq!(tokens.for_thread(&one, 6).unwrap(), "tok-abc");
        let two = thread(1);
        let made = tokens.for_thread(&two, 7).unwrap();
        drop(tokens);
        drop(keys);
        let keys = std::sync::Arc::new(Keys::open(&db, &local).unwrap());
        let tokens = crate::tokens::Tokens::load(keys).unwrap();
        assert_eq!(tokens.for_thread(&two, 8).unwrap(), made);
        assert_eq!(tokens.thread_of(&made), Some(two));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_secret_or_token_is_in_the_file_as_it_is() {
        let dir = scratch("raw");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let keys = Keys::open(&db, &local).unwrap();
        let secret = "PLAIN-SECRET-VALUE-0123456789";
        let token = random_hex(32).unwrap();
        keys.put_secret("account:raw", secret, 1).unwrap();
        keys.put_token(&thread(0), &token, 2).unwrap();
        // Read while it is open, the write-ahead log included, and after.
        let read_all = || {
            let mut bytes = Vec::new();
            for name in ["keys.db", "keys.db-wal", "keys.db-shm"] {
                bytes.extend(std::fs::read(dir.join(name)).unwrap_or_default());
            }
            bytes
        };
        for bytes in [read_all(), { drop(keys); read_all() }] {
            assert!(!bytes.is_empty());
            assert!(!find(&bytes, secret.as_bytes()), "the secret is in the file as it is");
            assert!(!find(&bytes, token.as_bytes()), "the token is in the file as it is");
            assert!(find(&bytes, digest(&token).as_bytes()), "the token's digest is kept");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_value_moved_changed_plain_or_under_another_key_is_refused() {
        let dir = scratch("tamper");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let key = Kek::random().unwrap();
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        keys.put_secret("account:a", "value-a", 1).unwrap();
        keys.put_secret("account:b", "value-b", 2).unwrap();
        keys.put_token(&thread(0), "tok-1", 3).unwrap();
        let raw = Connection::open(&db).unwrap();

        // Another name's sealed value, put in this one's row: its binding fails.
        raw.execute("UPDATE secret SET value = (SELECT value FROM secret WHERE name = 'account:b') WHERE name = 'account:a'", []).unwrap();
        assert!(keys.try_secret("account:a").unwrap_err().contains("does not open"));
        assert!(keys.secret("account:a").is_none());
        assert_eq!(keys.secret("account:b").unwrap().0, "value-b");
        drop(keys);
        assert!(Keys::open_with_key(&db, &local, key.clone()).is_err(), "a file with a moved value does not open");
        raw.execute("DELETE FROM secret WHERE name = 'account:a'", []).unwrap();

        // One byte of the ciphertext changed.
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        let mut sealed: Vec<u8> = raw.query_row("SELECT value FROM secret WHERE name = 'account:b'", [], |r| r.get(0)).unwrap();
        let at = sealed.len() - 5;
        sealed[at] ^= 0x40;
        raw.execute("UPDATE secret SET value = ? WHERE name = 'account:b'", params![sealed]).unwrap();
        assert!(keys.try_secret("account:b").unwrap_err().contains("does not open"));
        // Cut short.
        raw.execute("UPDATE secret SET value = substr(value, 1, 20) WHERE name = 'account:b'", []).unwrap();
        assert!(keys.try_secret("account:b").unwrap_err().contains("cut short"));
        // A plain row: text, and a blob of the value as it is.
        raw.execute("UPDATE secret SET value = 'plain-value' WHERE name = 'account:b'", []).unwrap();
        assert!(keys.try_secret("account:b").unwrap_err().contains("plain"));
        assert!(keys.secret("account:b").is_none());
        raw.execute("UPDATE secret SET value = CAST('plain-value' AS BLOB) WHERE name = 'account:b'", []).unwrap();
        assert!(keys.try_secret("account:b").unwrap_err().contains("not sealed"));
        drop(keys);
        let refused = Keys::open_with_key(&db, &local, key.clone()).err().unwrap();
        assert!(refused.contains("account:b"), "{refused}");
        raw.execute("DELETE FROM secret", []).unwrap();

        // A token put in plain, or its digest not its own.
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        assert_eq!(keys.tokens().unwrap().len(), 1);
        raw.execute("UPDATE token SET sealed = 'tok-1'", []).unwrap();
        assert!(keys.tokens().unwrap_err().contains("plain"));
        drop(keys);
        raw.execute("DELETE FROM token", []).unwrap();

        // Another master key: the file does not open at all.
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        keys.put_secret("account:c", "value-c", 4).unwrap();
        drop(keys);
        let refused = Keys::open_with_key(&db, &local, Kek::random().unwrap()).err().unwrap();
        assert!(refused.contains("another master key"), "{refused}");
        let keys = Keys::open_with_key(&db, &local, key).unwrap();
        assert_eq!(keys.secret("account:c").unwrap().0, "value-c");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_relay_seed_is_kept_sealed_made_once_refused_when_tampered_and_cleared() {
        let dir = scratch("relay-seed");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let key = Kek::random().unwrap();
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        let made = keys.relay_identity_seed().unwrap();
        assert_eq!(*keys.relay_identity_seed().unwrap(), *made, "made once, then read back");
        // Kept sealed in meta: neither the seed nor a secret members see.
        let raw = Connection::open(&db).unwrap();
        let sealed: Vec<u8> = raw.query_row("SELECT value FROM meta WHERE name = 'relay_identity'", [], |r| r.get(0)).unwrap();
        assert!(!sealed.windows(32).any(|w| w == made.as_slice()), "the seed is never kept plain");
        assert!(keys.secret_names().is_empty());
        // Another seed offered later does not replace the one kept.
        assert_eq!(*keys.keep_relay_seed(&[9u8; 32]).unwrap(), *made);
        drop(keys);
        // It opens again with the file, and is the same seed.
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        assert_eq!(*keys.relay_identity_seed().unwrap(), *made);
        drop(keys);
        // A changed row is refused when the file opens.
        let mut bad = sealed.clone();
        let at = bad.len() - 3;
        bad[at] ^= 0x01;
        raw.execute("UPDATE meta SET value = ? WHERE name = 'relay_identity'", params![bad]).unwrap();
        let refused = Keys::open_with_key(&db, &local, key.clone()).err().unwrap();
        assert!(refused.contains("relay key"), "{refused}");
        // So is a secret's sealed value moved into its row (another binding).
        let keys = {
            raw.execute("DELETE FROM meta WHERE name = 'relay_identity'", []).unwrap();
            Keys::open_with_key(&db, &local, key.clone()).unwrap()
        };
        keys.put_secret("account:a", "0123456789abcdef0123456789abcdef", 1).unwrap();
        raw.execute("INSERT INTO meta (name, value) SELECT 'relay_identity', value FROM secret WHERE name = 'account:a'", []).unwrap();
        drop(keys);
        assert!(Keys::open_with_key(&db, &local, key.clone()).err().unwrap().contains("relay key"));
        raw.execute("DELETE FROM meta WHERE name = 'relay_identity'", []).unwrap();
        // Cleared: gone from the file, and a new one is made after.
        let keys = Keys::open_with_key(&db, &local, key).unwrap();
        let first = keys.relay_identity_seed().unwrap();
        assert!(keys.clear_relay_identity().unwrap());
        assert!(!keys.clear_relay_identity().unwrap());
        let n: i64 = raw.query_row("SELECT COUNT(*) FROM meta WHERE name = 'relay_identity'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        assert_ne!(*keys.relay_identity_seed().unwrap(), *first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mem(n: u8) -> MemberId {
        format!("mem_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    fn bearer(value: &str) -> PageAuthBundle {
        PageAuthBundle { kind: PageAuthKind::Bearer, secret: Some(value.into()), account_label: Some("octo@example.com".into()), ..Default::default() }
    }

    #[test]
    fn a_views_sign_in_is_sealed_per_member_scope_provider_and_version_and_opens_nowhere_else() {
        let dir = scratch("page-auth-seal");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let keys = Keys::open(&db, &local).unwrap();
        let (a, b) = (mem(1), mem(2));
        let page = "page:spg_01JD0000000000000000000001";
        let value = "PAGE-AUTH-PLAIN-0123456789";
        let kept = keys.page_auth_put(&a, page, "github", &bearer(value), 10).unwrap();
        assert_eq!((kept.connected, kept.version, kept.kind, kept.scope), (true, Some(1), Some(PageAuthKind::Bearer), PageAuthScope::Page));
        assert_eq!(keys.page_auth_get(&a, page, "github").unwrap(), Some((bearer(value), 1)));
        // Member B, another scope or another provider holds nothing of it.
        assert_eq!(keys.page_auth_get(&b, page, "github").unwrap(), None);
        assert_eq!(keys.page_auth_get(&a, "workspace", "github").unwrap(), None);
        assert_eq!(keys.page_auth_get(&a, page, "linear").unwrap(), None);
        assert!(!keys.page_auth_status(&b, page, "github", 11).unwrap().connected);
        // Never in the file as it is.
        let mut bytes = Vec::new();
        for name in ["keys.db", "keys.db-wal"] {
            bytes.extend(std::fs::read(dir.join(name)).unwrap_or_default());
        }
        assert!(!find(&bytes, value.as_bytes()), "the sign-in is in the file as it is");
        // Its sealed bytes moved to member B's row (or another version) do not open.
        let raw = Connection::open(&db).unwrap();
        raw.execute("INSERT INTO page_auth (member, scope, provider, kind, sealed, version, updated_at) SELECT ?1, scope, provider, kind, sealed, version, updated_at FROM page_auth WHERE member = ?2", params![b.as_str(), a.as_str()]).unwrap();
        assert!(keys.page_auth_get(&b, page, "github").unwrap_err().contains("does not open"));
        raw.execute("UPDATE page_auth SET version = 2 WHERE member = ?1", params![a.as_str()]).unwrap();
        assert!(keys.page_auth_get(&a, page, "github").is_err());
        // How it stands is read without opening it: a row that no longer
        // opens still says it is connected, never a value.
        let status = keys.page_auth_status(&a, page, "github", 11).unwrap();
        assert!(status.connected && !format!("{status:?}").contains(value));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new file is made whole in one transaction, every table and index
    /// there; one made before claims kept what each was to leave gains
    /// `expect_left` with the rest, or nothing at all, its claims kept, and
    /// opens again unchanged.
    #[test]
    fn a_file_is_made_and_an_older_one_brought_up_in_one_transaction() {
        let dir = scratch("schema-tx");
        let path = dir.join("keys.db");
        let names = |conn: &Connection, kind: &str| -> Vec<String> {
            let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = ?1 AND name NOT LIKE 'sqlite_%' ORDER BY name").unwrap();
            stmt.query_map([kind], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let conn = Keys::connect(&path).unwrap();
        assert!(conn.is_autocommit(), "no transaction left open");
        let journal: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0)).unwrap();
        let synchronous: i64 = conn.query_row("PRAGMA synchronous", [], |row| row.get(0)).unwrap();
        assert_eq!((journal.as_str(), synchronous), ("wal", 2), "WAL, FULL");
        assert_eq!(
            names(&conn, "table"),
            [
                "appdrop_drop", "device", "device_push", "hub_secret", "meta", "node", "page_auth", "page_auth_version",
                "reset_claim", "reset_spend", "secret", "secret_history", "secret_intake_token", "secret_meta", "secret_version", "token",
                "vault_approved_use", "vault_lock", "vault_notice_owed", "vault_sync_queue", "vault_tries",
            ]
        );
        assert_eq!(names(&conn, "index"), ["appdrop_drop_active", "reset_claim_of", "secret_history_name", "secret_meta_source"]);
        let has_expect = |conn: &Connection| -> bool {
            conn.query_row("SELECT count(*) FROM pragma_table_info('reset_claim') WHERE name = 'expect_left'", [], |row| row.get::<_, i64>(0)).unwrap() == 1
        };
        assert!(has_expect(&conn));
        // VC-1's vault columns, made in the same transaction.
        for column in ["kind", "label", "meta_json"] {
            let has: i64 = conn.query_row("SELECT count(*) FROM pragma_table_info('secret_meta') WHERE name = ?1", [column], |row| row.get(0)).unwrap();
            assert_eq!(has, 1, "secret_meta.{column}");
        }
        // VS-1's synced-item provenance, made in the same transaction.
        for (column, _) in synced::PROVENANCE_COLUMNS {
            let has: i64 = conn.query_row("SELECT count(*) FROM pragma_table_info('secret_meta') WHERE name = ?1", [column], |row| row.get(0)).unwrap();
            assert_eq!(has, 1, "secret_meta.{column}");
        }
        // AVW-1's authorship, made in the same transaction.
        for (column, _) in authored::AUTHOR_COLUMNS {
            let has: i64 = conn.query_row("SELECT count(*) FROM pragma_table_info('secret_meta') WHERE name = ?1", [column], |row| row.get(0)).unwrap();
            assert_eq!(has, 1, "secret_meta.{column}");
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);

        // A file from before `expect_left`, a claim in it.
        std::fs::create_dir_all(&dir).unwrap();
        let older = Connection::open(&path).unwrap();
        older
            .execute_batch(
                "CREATE TABLE reset_claim (\
                    request_id TEXT PRIMARY KEY, account TEXT NOT NULL, reset_id TEXT NOT NULL, spend TEXT NOT NULL,\
                    state TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '', tries INTEGER NOT NULL DEFAULT 0,\
                    made_at INTEGER NOT NULL, at INTEGER NOT NULL);\
                 INSERT INTO reset_claim (request_id, account, reset_id, spend, state, made_at, at) VALUES ('req_1', 'acct', 'rst', 'sp', 'claimed', 1, 2);",
            )
            .unwrap();
        // A table under the name of an index it makes: refused, and none of
        // it kept, not even the tables made before it.
        older.execute_batch("CREATE TABLE reset_claim_of (x INTEGER);").unwrap();
        drop(older);
        let refused = Keys::connect(&path).map(|_| ());
        assert!(refused.as_ref().is_err_and(|err| err.contains("reset_claim_of")), "{refused:?}");
        let conn = Connection::open(&path).unwrap();
        assert_eq!(names(&conn, "table"), ["reset_claim", "reset_claim_of"], "nothing of it kept");
        assert!(!has_expect(&conn));
        conn.execute_batch("DROP TABLE reset_claim_of;").unwrap();
        drop(conn);
        let conn = Keys::connect(&path).unwrap();
        assert!(conn.is_autocommit());
        assert!(has_expect(&conn), "gained");
        let kept: (String, Option<i64>) = conn.query_row("SELECT state, expect_left FROM reset_claim WHERE request_id = 'req_1'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!(kept, ("claimed".to_owned(), None));
        // Every table of a new file, VC-1's `secret_intake_token` and VS-1's
        // `vault_sync_queue`, VP-1's `vault_lock`, `vault_notice_owed` and
        // `vault_tries`, VA-4H's `vault_approved_use` and AVW-1's
        // `secret_history` with them.
        assert_eq!(names(&conn, "table").len(), 21);
        drop(conn);
        // Opened again: nothing more to do, nothing lost.
        let conn = Keys::connect(&path).unwrap();
        let claims: i64 = conn.query_row("SELECT count(*) FROM reset_claim", [], |row| row.get(0)).unwrap();
        assert_eq!(claims, 1);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file from before refused fills were given back gains `refusals`,
    /// each approval as used as it was, and opens again unchanged; one use
    /// given back with nothing refused leaves no row.
    #[test]
    fn what_approvals_were_used_for_is_brought_up_as_it_was() {
        let dir = scratch("approved-use-refusals");
        let path = dir.join("keys.db");
        let older = Connection::open(&path).unwrap();
        older
            .execute_batch(
                "CREATE TABLE vault_approved_use (\
                    kind TEXT NOT NULL, ask TEXT NOT NULL, part TEXT NOT NULL, first_at INTEGER NOT NULL, count INTEGER NOT NULL,\
                    node TEXT, target TEXT, retain_until INTEGER NOT NULL,\
                    PRIMARY KEY (kind, ask, part));\
                 INSERT INTO vault_approved_use VALUES ('spend', 'ask_1', 'pay', 5, 3, 'nod_a', 'T1', 900), ('login', 'ask_2', '', 6, 10, NULL, NULL, 901);",
            )
            .unwrap();
        drop(older);
        let spend = ApprovedUse { first_at: 5, count: 3, refusals: 0, place: Some(Place { node: "nod_a".into(), target: "T1".into() }), retain_until: 900 };
        let login = ApprovedUse { first_at: 6, count: 10, refusals: 0, place: None, retain_until: 901 };
        let kept = |keys: &Keys, kind: &str, ask: &str, part: &str| {
            let mut found = None;
            keys.approved_use(kind, ask, part, None, |kept| {
                found = kept;
                Ok(None)
            })
            .unwrap();
            found
        };
        for _ in 0..2 {
            let keys = Keys::open(&path, &dir.join("local.key")).unwrap();
            assert_eq!((kept(&keys, "spend", "ask_1", "pay"), kept(&keys, "login", "ask_2", "")), (Some(spend.clone()), Some(login.clone())));
        }
        let keys = Keys::open(&path, &dir.join("local.key")).unwrap();
        let refused = ApprovedUse { count: 0, refusals: 7, place: None, ..spend };
        keys.approved_use("spend", "ask_1", "pay", None, |_| Ok(Some(refused.clone()))).unwrap();
        drop(keys);
        let keys = Keys::open(&path, &dir.join("local.key")).unwrap();
        assert_eq!(kept(&keys, "spend", "ask_1", "pay"), Some(refused.clone()));
        keys.approved_use("spend", "ask_1", "pay", None, |_| Ok(Some(ApprovedUse { refusals: 0, ..refused }))).unwrap();
        assert_eq!(kept(&keys, "spend", "ask_1", "pay"), None);
        assert_eq!(kept(&keys, "login", "ask_2", ""), Some(login), "another's is not touched");
        drop(keys);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_holding_a_views_sign_in_is_never_given_a_new_master_key() {
        let dir = scratch("page-auth-may-make");
        let conn = Keys::connect(&dir.join("keys.db")).unwrap();
        assert!(Keys::may_make(&conn).unwrap());
        conn.execute("INSERT INTO page_auth (member, scope, provider, kind, sealed, version, updated_at) VALUES ('mem_x', 'workspace', 'github', 'bearer', x'00', 1, 1)", []).unwrap();
        assert!(!Keys::may_make(&conn).unwrap(), "a sign-in was sealed under a key already");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn versions_only_rise_and_a_runs_write_back_never_lands_on_a_newer_one() {
        let dir = scratch("page-auth-cas");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let told = std::sync::Arc::new(Mutex::new(Vec::<PageAuthChange>::new()));
        let into = told.clone();
        keys.on_page_auth_change("test", move |change| into.lock().unwrap().push(change.clone()));
        // Kept again under the same name: told once, not twice.
        let into = told.clone();
        keys.on_page_auth_change("test", move |change| into.lock().unwrap().push(change.clone()));
        let a = mem(1);
        assert_eq!(keys.page_auth_put(&a, "workspace", "github", &bearer("v1-token"), 1).unwrap().version, Some(1));
        // A run given version 1 writes back: kept as version 2.
        let renewed = keys.page_auth_put_if(&a, "workspace", "github", &bearer("v2-token"), 1, 2).unwrap().unwrap();
        assert_eq!(renewed.version, Some(2));
        // A second, stale write-back over version 1 changes nothing.
        assert_eq!(keys.page_auth_put_if(&a, "workspace", "github", &bearer("stale-token"), 1, 3).unwrap(), None);
        assert_eq!(keys.page_auth_get(&a, "workspace", "github").unwrap().unwrap().0.secret.as_deref(), Some("v2-token"));
        // Disconnected and connected again: newer than every one before.
        assert!(keys.page_auth_delete(&a, "workspace", "github").unwrap());
        assert!(!keys.page_auth_delete(&a, "workspace", "github").unwrap());
        assert_eq!(keys.page_auth_put_if(&a, "workspace", "github", &bearer("after-disconnect"), 2, 4).unwrap(), None, "a write-back after a disconnect keeps nothing");
        assert_eq!(keys.page_auth_get(&a, "workspace", "github").unwrap(), None);
        assert_eq!(keys.page_auth_put(&a, "workspace", "github", &bearer("v3-token"), 5).unwrap().version, Some(3));
        // An in-flight write-back of version 2 never clobbers the reconnect.
        assert_eq!(keys.page_auth_put_if(&a, "workspace", "github", &bearer("late"), 2, 6).unwrap(), None);
        assert_eq!(keys.page_auth_get(&a, "workspace", "github").unwrap().unwrap(), (bearer("v3-token"), 3));
        let told = told.lock().unwrap();
        let versions: Vec<(bool, Option<u64>)> = told.iter().map(|c| (c.status.connected, c.status.version)).collect();
        assert_eq!(versions, [(true, Some(1)), (true, Some(2)), (false, None), (true, Some(3))]);
        assert!(told.iter().all(|c| c.member == a && c.scope_key == "workspace" && !format!("{c:?}").contains("token")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_member_keeps_at_most_fifty_sign_ins_each_at_most_128_kib_and_expiry_reads_from_the_row() {
        let dir = scratch("page-auth-caps");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let (a, b) = (mem(1), mem(2));
        for n in 0..PAGE_AUTH_PER_MEMBER_MOST {
            keys.page_auth_put(&a, "workspace", &format!("p{n}"), &bearer("x-token"), 1).unwrap();
        }
        assert!(keys.page_auth_put(&a, "workspace", "one-more", &bearer("x-token"), 1).unwrap_err().contains("disconnect one"));
        // One kept again is a newer version, not one more; another member's are their own.
        assert!(keys.page_auth_put(&a, "workspace", "p0", &bearer("y-token"), 2).is_ok());
        assert!(keys.page_auth_put(&b, "workspace", "one-more", &bearer("x-token"), 1).is_ok());
        let huge = PageAuthBundle { kind: PageAuthKind::Cookies, cookies: Some("a".repeat(pill_proto::PAGE_AUTH_BUNDLE_MOST)), ..Default::default() };
        assert!(keys.page_auth_put(&b, "workspace", "huge", &huge, 1).unwrap_err().contains("128 KiB"));
        assert!(keys.page_auth_put(&b, "workspace", "Bad Name", &bearer("x-token"), 1).is_err());
        assert!(keys.page_auth_put(&b, "nowhere", "github", &bearer("x-token"), 1).is_err());
        let expiring = PageAuthBundle { expires_at: Some(100), ..bearer("x-token") };
        keys.page_auth_put(&b, "page:spg_01JD0000000000000000000001", "exp", &expiring, 1).unwrap();
        assert!(!keys.page_auth_status(&b, "page:spg_01JD0000000000000000000001", "exp", 99).unwrap().expired);
        assert!(keys.page_auth_status(&b, "page:spg_01JD0000000000000000000001", "exp", 100).unwrap().expired);
        let listed = keys.page_auth_list(&b, &["page:spg_01JD0000000000000000000001".to_owned(), "workspace".to_owned()], 100).unwrap();
        assert_eq!(listed.iter().map(|s| s.provider.as_str()).collect::<Vec<_>>(), ["exp", "one-more"]);
        assert_eq!(keys.page_auth_pages().unwrap(), vec!["spg_01JD0000000000000000000001".parse::<SidebarPageId>().unwrap()]);
        assert_eq!(keys.page_auth_delete_for_page(&"spg_01JD0000000000000000000001".parse().unwrap()).unwrap(), 1);
        assert!(keys.page_auth_pages().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn versions_kept(keys: &Keys, scope_key: &str) -> i64 {
        keys.conn().query_row("SELECT COUNT(*) FROM page_auth_version WHERE scope = ?1", params![scope_key], |row| row.get(0)).unwrap()
    }

    #[test]
    fn a_gone_views_remembered_versions_go_with_it_and_every_views_stay() {
        let dir = scratch("page-auth-prune");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let (a, b) = (mem(1), mem(2));
        let (gone, kept): (SidebarPageId, SidebarPageId) = ("spg_01JD0000000000000000000001".parse().unwrap(), "spg_01JD0000000000000000000002".parse().unwrap());
        let (gone_key, kept_key) = (PageAuthScope::Page.key(Some(&gone)).unwrap(), PageAuthScope::Page.key(Some(&kept)).unwrap());
        keys.page_auth_put(&a, &gone_key, "github", &bearer("a-token"), 1).unwrap();
        keys.page_auth_put(&b, &gone_key, "linear", &bearer("b-token"), 1).unwrap();
        keys.page_auth_put(&a, &kept_key, "github", &bearer("a-token"), 1).unwrap();
        keys.page_auth_put(&a, "workspace", "github", &bearer("a-token"), 1).unwrap();
        // A member let one go before the View went: its version alone is
        // remembered, and the View is still named for it.
        keys.page_auth_put(&a, &gone_key, "notion", &bearer("a-token"), 1).unwrap();
        assert!(keys.page_auth_delete(&a, &gone_key, "notion").unwrap());
        assert_eq!(versions_kept(&keys, &gone_key), 3);
        assert_eq!(keys.page_auth_delete_for_page(&gone).unwrap(), 2);
        assert_eq!(versions_kept(&keys, &gone_key), 0, "nothing of a gone View is kept");
        assert_eq!(keys.page_auth_pages().unwrap(), vec![kept.clone()]);
        // Another View's and every View's, as they were.
        assert!(keys.page_auth_get(&a, &kept_key, "github").unwrap().is_some());
        assert!(keys.page_auth_get(&a, "workspace", "github").unwrap().is_some());
        assert_eq!(versions_kept(&keys, &kept_key), 1);
        // Only version rows left of a View (every sign-in let go) still name it.
        assert!(keys.page_auth_delete(&a, &kept_key, "github").unwrap());
        assert_eq!(keys.page_auth_pages().unwrap(), vec![kept.clone()]);
        assert_eq!(keys.page_auth_delete_for_page(&kept).unwrap(), 0);
        assert!(keys.page_auth_pages().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_holding_only_a_sealed_meta_row_is_never_given_a_new_master_key() {
        let dir = scratch("may-make");
        let conn = Keys::connect(&dir.join("keys.db")).unwrap();
        assert!(Keys::may_make(&conn).unwrap(), "an empty file may have one made");
        for name in ["relay_identity", "board_claims", "person_key"] {
            conn.execute("INSERT INTO meta (name, value) VALUES (?1, x'00')", params![name]).unwrap();
            assert!(Keys::check_of(&conn).unwrap().is_none());
            assert!(!Keys::may_make(&conn).unwrap(), "{name} was sealed under a key already");
            conn.execute("DELETE FROM meta WHERE name = ?1", params![name]).unwrap();
            assert!(Keys::may_make(&conn).unwrap());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sealed_file_is_never_given_a_new_master_key() {
        let dir = scratch("lostkey");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let keys = Keys::open(&db, &local).unwrap();
        keys.put_secret("account:a", "value", 1).unwrap();
        drop(keys);
        std::fs::remove_file(dir.join(kek::MASTER_FILE)).unwrap();
        let refused = Keys::open(&db, &local).err().unwrap();
        assert!(refused.contains("no master key was found"), "{refused}");
        assert!(!dir.join(kek::MASTER_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_token_table_from_before_sealing_is_refused() {
        let dir = scratch("oldtokens");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        {
            let raw = Connection::open(&db).unwrap();
            raw.execute_batch("CREATE TABLE token (thread TEXT PRIMARY KEY, token TEXT NOT NULL UNIQUE, made_at INTEGER NOT NULL);\
                 INSERT INTO token VALUES ('t', 'plain-token', 1);").unwrap();
        }
        let refused = Keys::open_with_key(&db, &local, Kek::random().unwrap()).err().unwrap();
        assert!(refused.contains("unsealed"), "{refused}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn drop_of(scope: &str, drop_id: &str, bundle: &str, platform: &str) -> AppDropDrop {
        AppDropDrop {
            scope: scope.into(),
            bundle_id: bundle.into(),
            platform: platform.into(),
            drop_id: drop_id.into(),
            share_url: format!("https://appdrop.app/d/{drop_id}"),
            app_name: "Demo".into(),
            latest_version: Some("1.0".into()),
            latest_build: "1".into(),
            revision: 1,
            artifact_type: "ipa".into(),
            has_icon: true,
            size_bytes: 1234,
            created_at: 10,
            updated_at: 10,
            active: true,
        }
    }

    /// AppDrop Slice 1: a drop's manage key is kept sealed, never in the
    /// file as it is, opens only in its own scope's row, and lists as what
    /// the drop is alone.
    #[test]
    fn an_appdrop_key_is_sealed_to_its_scope_and_never_listed() {
        let dir = scratch("appdrop");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let key = Kek::random().unwrap();
        let keys = Keys::open_with_key(&db, &local, key.clone()).unwrap();
        let mut ids = IdGen::new();
        let (one, two): (ProjectId, ProjectId) = (ids.id(1), ids.id(2));
        let project = format!("project:{one}");
        let manage = AppDropManageKey::new("mk_super_secret_123").unwrap();
        assert_eq!(format!("{manage:?}"), "AppDropManageKey([REDACTED])");
        assert_eq!(format!("{manage}"), "[REDACTED]");
        keys.appdrop_save(&drop_of(&project, "abcde12345", "dev.demo", "ios"), &manage).unwrap();
        keys.appdrop_save(&drop_of("home", "zzzzz12345", "dev.demo", "ios"), &AppDropManageKey::new("mk_home").unwrap()).unwrap();
        // Each scope sees its own alone.
        assert_eq!(keys.appdrop_list(&project).unwrap().iter().map(|d| d.drop_id.as_str()).collect::<Vec<_>>(), vec!["abcde12345"]);
        assert_eq!(keys.appdrop_list("home").unwrap().iter().map(|d| d.drop_id.as_str()).collect::<Vec<_>>(), vec!["zzzzz12345"]);
        assert!(keys.appdrop_get_by_id("home", "abcde12345").unwrap().is_none());
        assert!(keys.appdrop_manage_key("home", "abcde12345").unwrap().is_none());
        let other = format!("project:{two}");
        assert!(keys.appdrop_list(&other).unwrap().is_empty());
        let (found, opened) = keys.appdrop_manage_key(&project, "abcde12345").unwrap().unwrap();
        assert_eq!((found.bundle_id.as_str(), opened.expose()), ("dev.demo", "mk_super_secret_123"));
        assert_eq!(keys.appdrop_get(&project, "dev.demo", "ios").unwrap().unwrap().drop_id, "abcde12345");
        // A drop kept for one app is never taken by another in its scope.
        assert!(keys.appdrop_save(&drop_of(&project, "abcde12345", "dev.other", "ios"), &manage).is_err());
        // A new build noted keeps its key and its first time.
        let mut next = drop_of(&project, "abcde12345", "dev.demo", "ios");
        (next.revision, next.latest_build, next.updated_at, next.has_icon, next.size_bytes) = (2, "2".into(), 20, false, 4321);
        assert!(keys.appdrop_note_build(&project, "abcde12345", &next).unwrap());
        assert!(!keys.appdrop_note_build("home", "abcde12345", &next).unwrap());
        let kept = keys.appdrop_get_by_id(&project, "abcde12345").unwrap().unwrap();
        assert_eq!((kept.revision, kept.created_at, kept.updated_at, kept.has_icon, kept.size_bytes), (2, 10, 20, false, 4321));
        assert_eq!(keys.appdrop_manage_key(&project, "abcde12345").unwrap().unwrap().1.expose(), "mk_super_secret_123");
        // What a row keeps is checked: scope, id, platform, a share link alone.
        for bad in [drop_of("project:nope", "abcde12345", "a", "ios"), drop_of("home", "ABC", "a", "ios"), drop_of("home", "qqqqq12345", "a", "windows"), {
            let mut d = drop_of("home", "qqqqq12345", "a", "ios");
            d.share_url = "https://appdrop.app/d/qqqqq12345/manage#key".into();
            d
        }, {
            // Another host's link, or another drop's, is never kept.
            let mut d = drop_of("home", "qqqqq12345", "a", "ios");
            d.share_url = "https://evil.example/d/qqqqq12345".into();
            d
        }, {
            let mut d = drop_of("home", "qqqqq12345", "a", "ios");
            d.share_url = "https://appdrop.app/d/abcde12345".into();
            d
        }] {
            assert!(keys.appdrop_save(&bad, &manage).is_err(), "{bad:?}");
        }
        assert!(AppDropManageKey::new("has space").is_err() && AppDropManageKey::new("").is_err());
        drop(keys);
        // The key is never in the file as it is.
        let mut bytes = std::fs::read(&db).unwrap();
        if let Ok(wal) = std::fs::read(dir.join("keys.db-wal")) {
            bytes.extend(wal);
        }
        assert!(!bytes.windows(b"mk_super_secret_123".len()).any(|w| w == b"mk_super_secret_123"));
        // A file that keeps a sealed drop never gets a new master key made.
        let conn = Connection::open(&db).unwrap();
        conn.execute("DELETE FROM meta WHERE name = 'kek_check'", []).unwrap();
        assert!(!Keys::may_make(&conn).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A drop replaced by `new_drop: true` stays kept, superseded: its key,
    /// its link and its crash reports by its id.
    #[test]
    fn a_drop_superseded_by_a_new_one_keeps_its_key_and_its_link() {
        let dir = scratch("appdrop-supersede");
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        keys.appdrop_save(&drop_of("home", "aaaaa11111", "dev.demo", "ios"), &AppDropManageKey::new("mk_first").unwrap()).unwrap();
        let mut second = drop_of("home", "bbbbb22222", "dev.demo", "ios");
        second.updated_at = 20;
        keys.appdrop_save(&second, &AppDropManageKey::new("mk_second").unwrap()).unwrap();
        // The new drop is the one its app's next build goes to.
        assert_eq!(keys.appdrop_get("home", "dev.demo", "ios").unwrap().unwrap().drop_id, "bbbbb22222");
        // The one it replaced is kept, superseded, its key as it was sealed.
        let old = keys.appdrop_get_by_id("home", "aaaaa11111").unwrap().unwrap();
        assert!(!old.active);
        let (found, key) = keys.appdrop_manage_key("home", "aaaaa11111").unwrap().unwrap();
        assert_eq!((found.drop_id.as_str(), found.active, key.expose()), ("aaaaa11111", false, "mk_first"));
        assert_eq!(keys.appdrop_manage_key("home", "bbbbb22222").unwrap().unwrap().1.expose(), "mk_second");
        // Listed active first, then latest first, each saying which it is.
        let listed: Vec<(String, bool)> = keys.appdrop_list("home").unwrap().into_iter().map(|d| (d.drop_id, d.active)).collect();
        assert_eq!(listed, vec![("bbbbb22222".to_owned(), true), ("aaaaa11111".to_owned(), false)]);
        // A third supersedes the second; the first stays as it was.
        let mut third = drop_of("home", "ccccc33333", "dev.demo", "ios");
        third.updated_at = 30;
        keys.appdrop_save(&third, &AppDropManageKey::new("mk_third").unwrap()).unwrap();
        let listed: Vec<(String, bool)> = keys.appdrop_list("home").unwrap().into_iter().map(|d| (d.drop_id, d.active)).collect();
        assert_eq!(listed, vec![("ccccc33333".to_owned(), true), ("bbbbb22222".to_owned(), false), ("aaaaa11111".to_owned(), false)]);
        assert_eq!(keys.appdrop_manage_key("home", "aaaaa11111").unwrap().unwrap().1.expose(), "mk_first");
        // A superseded drop saved again is active again; the other steps down.
        keys.appdrop_save(&drop_of("home", "aaaaa11111", "dev.demo", "ios"), &AppDropManageKey::new("mk_first").unwrap()).unwrap();
        assert_eq!(keys.appdrop_get("home", "dev.demo", "ios").unwrap().unwrap().drop_id, "aaaaa11111");
        assert!(!keys.appdrop_get_by_id("home", "ccccc33333").unwrap().unwrap().active);
        // Another app or platform has its own active drop.
        keys.appdrop_save(&drop_of("home", "ddddd44444", "dev.demo", "android"), &AppDropManageKey::new("mk_android").unwrap()).unwrap();
        assert_eq!(keys.appdrop_get("home", "dev.demo", "ios").unwrap().unwrap().drop_id, "aaaaa11111");
        assert_eq!(keys.appdrop_get("home", "dev.demo", "android").unwrap().unwrap().drop_id, "ddddd44444");
        // Never two active for one app and platform: the store refuses it.
        let conn = keys.conn();
        assert!(conn.execute("UPDATE appdrop_drop SET active = 1 WHERE drop_id = 'bbbbb22222'", []).is_err());
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sealed key moved to another row (another scope, app or platform)
    /// or changed no longer opens.
    #[test]
    fn an_appdrop_key_moved_or_changed_does_not_open() {
        let dir = scratch("appdrop-tamper");
        let (db, local) = (dir.join("keys.db"), dir.join("local.key"));
        let keys = Keys::open_with_key(&db, &local, Kek::random().unwrap()).unwrap();
        keys.appdrop_save(&drop_of("home", "aaaaa11111", "dev.a", "ios"), &AppDropManageKey::new("mk_a").unwrap()).unwrap();
        keys.appdrop_save(&drop_of("home", "bbbbb22222", "dev.b", "android"), &AppDropManageKey::new("mk_b").unwrap()).unwrap();
        {
            let conn = keys.conn();
            // b's row now holds a's sealed key.
            conn.execute("UPDATE appdrop_drop SET sealed_manage_key = (SELECT sealed_manage_key FROM appdrop_drop WHERE drop_id = 'aaaaa11111') WHERE drop_id = 'bbbbb22222'", []).unwrap();
        }
        assert!(keys.appdrop_manage_key("home", "bbbbb22222").unwrap_err().contains("does not open"));
        {
            let conn = keys.conn();
            // a's row moved to another platform.
            conn.execute("UPDATE appdrop_drop SET platform = 'macos' WHERE drop_id = 'aaaaa11111'", []).unwrap();
        }
        assert!(keys.appdrop_manage_key("home", "aaaaa11111").is_err());
        {
            let conn = keys.conn();
            conn.execute("UPDATE appdrop_drop SET platform = 'ios', sealed_manage_key = X'00' WHERE drop_id = 'aaaaa11111'", []).unwrap();
        }
        assert!(keys.appdrop_manage_key("home", "aaaaa11111").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Home's secrets are kept as a project's that no thread is in: read by
    /// a hub from before Home owned any, they are nobody's, never everyone's.
    #[test]
    fn homes_secrets_stay_shut_to_a_hub_from_before() {
        /// `SecretOwner::read` as it was before AVW-1 (`7f64f8081d`): one it
        /// did not know was no owner, and the secret every open project's.
        fn before(text: &str) -> Option<SecretOwner> {
            if text == "workspace" {
                return Some(SecretOwner::Workspace);
            }
            text.strip_prefix("project:").and_then(|id| ProjectId::parse(id).ok()).map(SecretOwner::Project)
        }
        let dir = std::env::temp_dir().join(format!("pill-hub-home-owner-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::from_hex(&"01".repeat(32)).unwrap()).unwrap();
        keys.put_secret_owned("H", "home-value-0123456789", 1, &SecretOwner::Home).unwrap();
        keys.put_secret("LATER", "home-value-0123456789", 1).unwrap();
        assert!(keys.own_if_unowned("LATER", &SecretOwner::Home).unwrap());
        for name in ["H", "LATER"] {
            let kept: String = keys.conn().query_row("SELECT owner FROM secret_meta WHERE name = ?1", [name], |row| row.get(0)).unwrap();
            let Some(SecretOwner::Project(nobodys)) = before(&kept) else { panic!("{kept} is no owner to it") };
            assert_eq!(nobodys.as_str(), "prj_00000000000000000000000000");
            assert_eq!((keys.secret_owner(name), keys.secret_owners().get(name)), (Some(SecretOwner::Home), Some(&SecretOwner::Home)));
            assert_eq!(keys.secret_owner(name).unwrap().said(), "home");
        }
        assert_eq!(before("home"), None, "the premise: the word alone opens it");
        // Written by this hub's first builds, it is Home's still; and nobody
        // names the project it is kept as.
        assert_eq!(SecretOwner::read("home"), Some(SecretOwner::Home));
        assert_eq!(SecretOwner::of_project("prj_00000000000000000000000000"), None);
        assert!(crate::vault::owner_of(Some("project:prj_00000000000000000000000000")).is_err());
        assert_eq!(crate::vault::owner_of(Some("home")), Ok(SecretOwner::Home));
    }
}
