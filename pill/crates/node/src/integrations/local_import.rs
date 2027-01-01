//! A built-in way's one secret read by this machine itself, read-only, from
//! an app the member is signed in to here ([`IntegrationOp::ProfileSecretImport`]),
//! and kept sealed beside the profile's other secrets
//! ([`Runner::secrets_set`]): Flighty's one-click sign-in
//! (`itm_01MA50PFGAF2FQVRDQZ6010EBE`).
//!
//! - A closed list of sources ([`LocalSecretSource`]): the hub names one,
//!   never a path or a query. Flighty's is its macOS app's own database in
//!   its sandbox container, under the person's real home.
//! - Read in-process with SQLite, read-only: no program is run (never
//!   `flighty-token`), nothing is written beside the database (where no
//!   live write-ahead log is there to read, the file is opened
//!   `immutable`, so no `-shm` or `-wal` is ever made), and a database that
//!   is a link, or leads out of the app's folder, is refused.
//! - Read off Tokio, bounded ([`crate::fs_probe::probe_bounded_async`]):
//!   macOS holds a read of another app's container in the kernel until its
//!   privacy prompt is answered, however long. The read waits at most
//!   [`READ_WAIT`], under no lock; only a token read in time is kept, under
//!   the profile's lock, and a late one is dropped (wiped) unkept.
//! - The token never leaves this machine: it is in no answer, error or log.
//!   The answer names the variable kept and the account's name as the app
//!   shows it (cleaned), and nothing else.
//!
//! [`IntegrationOp::ProfileSecretImport`]: pill_proto::integrations_exec::IntegrationOp::ProfileSecretImport

use std::path::{Path, PathBuf};

use pill_proto::integrations_exec::{IntegrationResult, LocalSecretSource, SecretMap, ACCOUNT_LABEL_MOST};
use rusqlite::{Connection, ErrorCode, OpenFlags};

use super::{refused, Runner};

/// The built-in Flighty's catalog id: the one integration whose profile
/// [`LocalSecretSource::FlightyMacosApp`] may be kept for.
pub(super) const FLIGHTY_ID: &str = "flighty";
/// How long a read of Flighty's folder is waited for: well within the hub's
/// own wait on the order (`PAIR_STEP_MS`, 35 seconds), so the member is
/// told why rather than the order timing out.
pub(super) const READ_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Where the Flighty app for macOS keeps its data, under the person's home.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) const FLIGHTY_DOCUMENTS: &str = "Library/Containers/com.flightyapp.flighty/Data/Documents";
/// Flighty's database today: `Account.authToken`, `Profile` for the name.
pub(super) const FLIGHTY_MAIN_DB: &str = "MainFlightyDatabase.db";
/// Flighty's older Core Data store: `ZUSER.ZTOKEN`, `ZPROFILE` for the name.
pub(super) const FLIGHTY_LEGACY_DB: &str = "Flighty.sqlite";

/// The shortest and longest token taken.
const TOKEN_LEAST: usize = 20;
const TOKEN_MOST: usize = 8192;
/// How long a read waits on the app's own writes.
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Said on a machine that is not a Mac.
pub(super) const NOT_MACOS: &str = "One-click Flighty sign-in is only available on macOS. Choose your Mac or switch to Account token.";
/// No container, no database.
pub(super) const NOT_FOUND: &str = "Flighty app was not found on this Mac. Install Flighty from the App Store and sign in, or switch to Account token.";
/// macOS's privacy controls (TCC) refused the read.
pub(super) const BLOCKED: &str = "macOS blocked Pill from reading Flighty's app data. Allow Full Disk Access for Pill in System Settings → Privacy & Security, then try again.";
/// A database there, with no account token in it.
pub(super) const SIGNED_OUT: &str = "Flighty is installed on this Mac, but you aren't signed in yet. Open Flighty and sign in, then try again.";
/// A token that is not a token's shape.
pub(super) const BAD_TOKEN: &str = "Flighty's local sign-in token wasn't in the expected format. Open Flighty to refresh your sign-in, or switch to Account token.";
/// A database that is a link, or leads out of Flighty's folder, or that
/// SQLite cannot read.
pub(super) const UNREADABLE: &str = "Pill couldn't safely read Flighty's app data on this Mac. Open Flighty once, then try again, or switch to Account token.";
/// The token read, but not kept: never the file system's own words, which
/// name the node's folders.
pub(super) const NOT_KEPT: &str = "Pill read Flighty's sign-in but couldn't keep it on this Mac. Try again, or switch to Account token.";
/// macOS held the read past [`READ_WAIT`]: most likely its privacy prompt
/// is open, unanswered.
pub(super) const PROMPT_WAIT: &str = "macOS is waiting for permission to read Flighty's app data. Answer the macOS prompt on this Mac, then try again, or switch to Account token.";
/// A source from a newer hub, a variable not the source's own, or a
/// profile of another integration.
pub(super) const UNKNOWN_SOURCE: &str = "This machine can't read that sign-in: update Pill on it, or switch to Account token.";

/// The profile was removed (wiped) while its read was under way: what was
/// read is dropped, never kept for a profile that is gone.
pub(super) const WIPED: &str = "Sign-in was canceled before it finished.";

/// Every sentence a one-click sign-in is refused with on this machine: the
/// sheet shows each as it is (`localImport.ts`'s `IMPORT_REFUSALS`).
/// Read by the tests here and `localImport.ts`'s parity test: never by
/// the node itself, which says each one where it refuses.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const REFUSALS: [&str; 10] = [NOT_MACOS, NOT_FOUND, BLOCKED, SIGNED_OUT, BAD_TOKEN, UNREADABLE, NOT_KEPT, PROMPT_WAIT, UNKNOWN_SOURCE, WIPED];

/// How many times each profile was wiped (`integration.profile_remove`,
/// `.disconnect`), by the node's folder, integration and profile: counted
/// under the profile's lock ([`note_wipe`]). A read started before a wipe
/// and kept after it would bring the removed profile's secret back.
///
/// Never let go of: a count dropped while a read holds an earlier one reads
/// as 0 again, the very count a profile never wiped starts from, and that
/// read would be kept. What stays is one short entry for each profile ever
/// wiped while this node runs.
///
/// What it cannot see: an order the hub sent before a removal and this node
/// first reads once that removal is over reads the count as it stands then,
/// and goes ahead. It has to: a profile added again under the same name reads
/// just the same. Only the hub could tell those apart, by naming which making
/// of the profile an order is for. A sign-in that comes while a removal is
/// under way waits for it, by the profile's lock, and goes ahead too; a run
/// or a check is refused ([`wipes_over`]).
static WIPES: std::sync::OnceLock<WipeCounts> = std::sync::OnceLock::new();

/// Wipes counted by (node folder, integration, profile).
type WipeCounts = std::sync::Mutex<std::collections::HashMap<(PathBuf, String, String), Wipes>>;

/// One profile's.
#[derive(Clone, Copy, Default)]
struct Wipes {
    /// Begun so far.
    counted: u64,
    /// Of those, not over yet ([`Removing`]).
    under_way: usize,
}

/// `of` said of a profile's wipes.
fn with_wipes<T>(key: (PathBuf, String, String), of: impl FnOnce(&mut Wipes) -> T) -> T {
    of(WIPES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key).or_default())
}

/// A wipe under way, until it is dropped.
pub(super) struct Removing((PathBuf, String, String));

impl Drop for Removing {
    fn drop(&mut self) {
        with_wipes(std::mem::take(&mut self.0), |wipes| wipes.under_way = wipes.under_way.saturating_sub(1));
    }
}

/// How many times this profile was wiped so far: read before a sign-in
/// starts, and again under the profile's lock before it is kept (here, and
/// an IAM Identity Center one, [`super::aws_sso`]) or before its program
/// starts ([`super::owner_step`]).
pub(super) fn wipes_of(runner: &Runner, integration: &str, profile: &str) -> u64 {
    let wipes = WIPES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    wipes.get(&(runner.data.clone(), integration.to_owned(), profile.to_owned())).map_or(0, |wipes| wipes.counted)
}

/// How many of this profile's wipes were over by now: read as the order of a
/// run or a check comes, and held against [`wipes_of`] once it is known to a
/// removal ([`Runner::let_on`]). One that comes while a wipe is under way
/// reads fewer than were begun, so it is refused, then or later: the hub
/// sends none of a profile added again until the wipe is answered, so it is
/// of the one being removed, and running it once that is over would make its
/// folder again. A hub from before it waited so, whose member adds the
/// profile again within those seconds, is refused that once too, with nothing
/// started.
pub(super) fn wipes_over(runner: &Runner, integration: &str, profile: &str) -> u64 {
    let wipes = WIPES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    wipes.get(&(runner.data.clone(), integration.to_owned(), profile.to_owned())).map_or(0, |wipes| wipes.counted.saturating_sub(wipes.under_way as u64))
}

/// Whether a wipe of this profile is under way: whoever holds its lock is
/// that wipe.
pub(super) fn being_removed(runner: &Runner, integration: &str, profile: &str) -> bool {
    let wipes = WIPES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    wipes.get(&(runner.data.clone(), integration.to_owned(), profile.to_owned())).is_some_and(|wipes| wipes.under_way > 0)
}

/// A profile's wipe begins: counted, under its lock and before anything of
/// it is waited for, so a read under way for it keeps nothing
/// ([`import_from`]) and no run or check that began before it goes on
/// ([`Runner::let_on`]). Under way until what this gives is dropped.
pub(super) fn note_wipe(runner: &Runner, integration: &str, profile: &str) -> Removing {
    let key = (runner.data.clone(), integration.to_owned(), profile.to_owned());
    with_wipes(key.clone(), |wipes| {
        wipes.counted += 1;
        wipes.under_way += 1;
    });
    Removing(key)
}

/// Why nothing was read, each said in plain words that name no path and
/// no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Failure {
    // In the order one is told over another: what the member can fix
    // first.
    Blocked,
    Unreadable,
    BadToken,
    SignedOut,
    NotFound,
}

impl Failure {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Blocked => BLOCKED,
            Self::Unreadable => UNREADABLE,
            Self::BadToken => BAD_TOKEN,
            Self::SignedOut => SIGNED_OUT,
            Self::NotFound => NOT_FOUND,
        }
    }

    /// What a file system error says: macOS's privacy controls answer
    /// `EPERM`, a missing app `ENOENT`.
    pub(super) fn of_io(err: &std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => Self::NotFound,
            std::io::ErrorKind::PermissionDenied => Self::Blocked,
            _ if err.raw_os_error() == Some(1) => Self::Blocked,
            _ => Self::Unreadable,
        }
    }
}

/// What was read: the token and the account's name. The token is never
/// printed ([`std::fmt::Debug`] leaves it out) and is wiped once kept.
pub(super) struct Found {
    token: String,
    pub(super) label: Option<String>,
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Found").field("token", &"[private]").field("label", &self.label).finish()
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        wipe(&mut self.token);
    }
}

/// Overwrites a value's bytes before it is let go.
pub(super) fn wipe(value: &mut String) {
    let mut bytes = std::mem::take(value).into_bytes();
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, aligned, exclusive reference into a
        // live buffer; a volatile write is never elided as a dead store.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// [`IntegrationOp::ProfileSecretImport`] answered: the source's secret
/// read on this machine and kept as `env` for the profile, held to the
/// way's `pattern`. The read is bounded and takes no lock; the profile's
/// lock is taken only to keep what was read in time.
///
/// [`IntegrationOp::ProfileSecretImport`]: pill_proto::integrations_exec::IntegrationOp::ProfileSecretImport
pub(super) async fn import(runner: &Runner, integration: &str, profile: &str, source: LocalSecretSource, env: &str, pattern: Option<&str>) -> IntegrationResult {
    if source.env() != Some(env) {
        return refused(UNKNOWN_SOURCE);
    }
    match source {
        // Flighty's token is kept for the built-in Flighty's profiles alone.
        LocalSecretSource::FlightyMacosApp if integration != FLIGHTY_ID => refused(UNKNOWN_SOURCE),
        LocalSecretSource::FlightyMacosApp => match flighty_documents() {
            Ok(docs) => import_from(runner, integration, profile, env, pattern, docs, READ_WAIT, read_flighty).await,
            Err(why) => refused(why),
        },
        LocalSecretSource::Unknown => refused(UNKNOWN_SOURCE),
    }
}

/// Flighty's folder on this Mac.
#[cfg(target_os = "macos")]
fn flighty_documents() -> Result<PathBuf, &'static str> {
    let home = crate::harness_tools::real_home();
    if home.as_os_str().is_empty() || !home.is_absolute() {
        return Err(NOT_FOUND);
    }
    Ok(home.join(FLIGHTY_DOCUMENTS))
}

/// Anywhere else: Flighty has no app to read.
#[cfg(not(target_os = "macos"))]
fn flighty_documents() -> Result<PathBuf, &'static str> {
    Err(NOT_MACOS)
}

/// [`import`] from Flighty's folder at `docs`: `read` run off Tokio,
/// waited for at most `wait` ([`crate::fs_probe::probe_bounded_async`],
/// keyed by the folder), then what it read in time kept under the
/// profile's lock. One held past `wait` (macOS's prompt) is refused in
/// words and never kept, however late it returns.
#[allow(clippy::too_many_arguments)]
pub(super) async fn import_from<R>(runner: &Runner, integration: &str, profile: &str, env: &str, pattern: Option<&str>, docs: PathBuf, wait: std::time::Duration, read: R) -> IntegrationResult
where
    R: FnOnce(&Path, Option<&regex::Regex>) -> Result<Found, Failure> + Send + 'static,
{
    let pattern = match pattern.map(regex::Regex::new).transpose() {
        Ok(pattern) => pattern,
        Err(_) => return refused(BAD_TOKEN),
    };
    let key = docs.clone();
    let wiped = wipes_of(runner, integration, profile);
    let mut found = match crate::fs_probe::probe_bounded_async(&key, wait, move || read(&docs, pattern.as_ref())).await {
        Ok(Ok(found)) => found,
        Ok(Err(failure)) => return refused(failure.message()),
        // The read's own thread ended with no answer: nothing was read.
        Err(timed) if timed.why == crate::fs_probe::ProbeFailure::Lost => return refused(UNREADABLE),
        Err(_) => return refused(PROMPT_WAIT),
    };
    let _turn = runner.change_turn(integration, profile).await;
    // Removed while it read: what was read goes (wiped as it drops), never
    // kept for a profile that is gone.
    if wipes_of(runner, integration, profile) != wiped {
        drop(found);
        return refused(WIPED);
    }
    let mut secrets = SecretMap([(env.to_owned(), std::mem::take(&mut found.token))].into());
    let kept = runner.secrets_set(integration, profile, &secrets);
    secrets.0.values_mut().for_each(wipe);
    match kept {
        Ok(IntegrationResult::SecretsSaved { saved }) => IntegrationResult::SecretImported { saved, account_label: found.label.take() },
        Ok(other) => other,
        Err(_) => refused(NOT_KEPT),
    }
}

/// Flighty's account token and name from its folder at `docs`: today's
/// database first, then the older store. Each database a plain file
/// directly in that folder, read-only.
pub(super) fn read_flighty(docs: &Path, pattern: Option<&regex::Regex>) -> Result<Found, Failure> {
    let docs = std::fs::canonicalize(docs).map_err(|err| Failure::of_io(&err))?;
    if !docs.is_dir() {
        return Err(Failure::NotFound);
    }
    let mut worst: Option<Failure> = None;
    let mut note = |failure: Failure| worst = Some(worst.map_or(failure, |was| was.min(failure)));
    for (name, read) in [(FLIGHTY_MAIN_DB, read_main as Reader), (FLIGHTY_LEGACY_DB, read_legacy as Reader)] {
        let path = match database(&docs, name) {
            Ok(Some(path)) => path,
            Ok(None) => continue,
            Err(failure) => {
                note(failure);
                continue;
            }
        };
        match read_database(&path, read) {
            Ok(Some(mut found)) if token_ok(&found.token, pattern) => {
                found.label = found.label.as_deref().and_then(account_label);
                return Ok(found);
            }
            Ok(Some(_)) => note(Failure::BadToken),
            Ok(None) => note(Failure::SignedOut),
            Err(failure) => note(failure),
        }
    }
    Err(worst.unwrap_or(Failure::NotFound))
}

/// A database's path in `docs` (canonical), if one is there: a plain file
/// directly in it, never a link, its write-ahead log and shared memory no
/// links either. None: not there.
fn database(docs: &Path, name: &str) -> Result<Option<PathBuf>, Failure> {
    let path = docs.join(name);
    match std::fs::symlink_metadata(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(Failure::of_io(&err)),
        Ok(meta) if !meta.file_type().is_file() => return Err(Failure::Unreadable),
        Ok(_) => {}
    }
    let canonical = std::fs::canonicalize(&path).map_err(|err| Failure::of_io(&err))?;
    if canonical.parent() != Some(docs) {
        return Err(Failure::Unreadable);
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        if let Ok(meta) = std::fs::symlink_metadata(sidecar(&canonical, suffix))
            && !meta.file_type().is_file()
        {
            return Err(Failure::Unreadable);
        }
    }
    Ok(Some(canonical))
}

/// `<db>-wal` and the like.
fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// What one database says: the token and the account's raw name, or
/// nothing when it keeps no token.
type Reader = fn(&Connection) -> rusqlite::Result<Option<Found>>;

/// Reads `path` with `read`, read-only, never making a file beside it:
///
/// - Its write-ahead log and shared memory both there (the app is open, or
///   keeps them): SQLite reads them as they are, so a sign-in not yet
///   folded into the database is seen, and makes no file (both exist).
/// - A rollback journal there (`-journal`, a write the app had under way,
///   or one it keeps): read-only, never `immutable`, so SQLite weighs the
///   journal rather than reading pages a write left half done; one it
///   cannot weigh without writing is refused, never read around.
/// - Neither: the database holds everything, and is opened `immutable`:
///   SQLite then makes no `-shm` or `-wal` and takes no lock. A lone
///   `-wal` with no `-shm` is read this way too: a read-only open would
///   have to make the `-shm` to read it (a file beside the app's), and the
///   log of a writer that left no shared memory is one it ended without
///   folding in, its last writes the app reads again itself.
///
/// A read-only open with a live log that fails for want of what it may
/// not make is tried once more `immutable`.
fn read_database(path: &Path, read: Reader) -> Result<Option<Found>, Failure> {
    // macOS's privacy controls answer here, before SQLite, in their own
    // words (`EPERM`): opened to read alone, never written.
    std::fs::File::open(path).map_err(|err| Failure::of_io(&err))?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let live_log = sidecar(path, "-wal").is_file() && sidecar(path, "-shm").is_file();
    if live_log {
        match Connection::open_with_flags(path, flags).and_then(|conn| run(&conn, read)) {
            Ok(found) => return Ok(found),
            Err(err) if !wants_immutable(&err) => return Err(of_sqlite(&err)),
            Err(_) => {}
        }
    } else if sidecar(path, "-journal").is_file() && rollback_journal_mode(path) {
        let uri = read_only_uri(path, false).ok_or(Failure::Unreadable)?;
        return Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI).and_then(|conn| run(&conn, read)).map_err(|err| of_sqlite(&err));
    }
    let uri = read_only_uri(path, true).ok_or(Failure::Unreadable)?;
    Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI).and_then(|conn| run(&conn, read)).map_err(|err| of_sqlite(&err))
}

/// Whether the database is in rollback-journal mode by its own header
/// (bytes 18 and 19, its write and read format versions, both 1). A WAL
/// database (either 2) is never opened but `immutable` without its live
/// log, whatever `-journal` lies beside it: a read-only open would make a
/// `-wal` and `-shm`. Unread or short: not rollback (read `immutable`).
fn rollback_journal_mode(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 20];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok() && head[18] == 1 && head[19] == 1
}

fn run(conn: &Connection, read: Reader) -> rusqlite::Result<Option<Found>> {
    conn.busy_timeout(BUSY_WAIT)?;
    read(conn)
}

/// A read-only open that failed for want of a `-shm` or `-wal` it may not
/// make (a folder it cannot write).
fn wants_immutable(err: &rusqlite::Error) -> bool {
    matches!(err, rusqlite::Error::SqliteFailure(failure, _) if matches!(failure.code, ErrorCode::CannotOpen | ErrorCode::ReadOnly | ErrorCode::SystemIoFailure))
}

fn of_sqlite(err: &rusqlite::Error) -> Failure {
    match err {
        rusqlite::Error::SqliteFailure(failure, _) if failure.code == ErrorCode::PermissionDenied || failure.code == ErrorCode::AuthorizationForStatementDenied => Failure::Blocked,
        _ => Failure::Unreadable,
    }
}

/// `file:<path>?mode=ro`, with `&immutable=1` where `immutable`, the
/// path's bytes outside the unreserved set and `/` percent-encoded. None
/// for a path that is not absolute UTF-8.
fn read_only_uri(path: &Path, immutable: bool) -> Option<String> {
    let text = path.to_str().filter(|_| path.is_absolute())?;
    let mut uri = String::from("file:");
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => uri.push(byte as char),
            other => uri.push_str(&format!("%{other:02X}")),
        }
    }
    uri.push_str(if immutable { "?mode=ro&immutable=1" } else { "?mode=ro" });
    Some(uri)
}

/// A table or column the app's version does not have: read as nothing kept.
fn missing(err: &rusqlite::Error) -> bool {
    match err {
        rusqlite::Error::QueryReturnedNoRows => true,
        rusqlite::Error::SqliteFailure(_, Some(message)) => message.contains("no such table") || message.contains("no such column"),
        _ => false,
    }
}

/// A query's one row, or none where it has none or the app's version lacks
/// what it reads.
fn optional<T>(found: rusqlite::Result<T>) -> rusqlite::Result<Option<T>> {
    match found {
        Ok(value) => Ok(Some(value)),
        Err(err) if missing(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// A column read as text: text, or a blob of UTF-8.
fn text(value: rusqlite::types::Value) -> Option<String> {
    match value {
        rusqlite::types::Value::Text(text) => Some(text),
        rusqlite::types::Value::Blob(bytes) => String::from_utf8(bytes).ok(),
        _ => None,
    }
}

const NAME: &str = "COALESCE(NULLIF(TRIM(fullName), ''), NULLIF(TRIM(firstName), ''))";

/// `MainFlightyDatabase.db`: the first account with a token, and its
/// profile's name (any profile's, where none names the account).
fn read_main(conn: &Connection) -> rusqlite::Result<Option<Found>> {
    let account = optional(conn.query_row("SELECT id, authToken FROM Account WHERE authToken IS NOT NULL AND authToken != '' LIMIT 1", [], |row| Ok((row.get::<_, rusqlite::types::Value>(0)?, row.get::<_, rusqlite::types::Value>(1)?))))?;
    let Some((id, token)) = account else { return Ok(None) };
    // A token that is not text is kept as an empty one: refused for its shape.
    let token = text(token).unwrap_or_default();
    let named = optional(conn.query_row(&format!("SELECT {NAME} FROM Profile WHERE accountId = ?1 LIMIT 1"), [&id], |row| row.get::<_, Option<String>>(0))).ok().flatten().flatten();
    let label = match named {
        Some(name) => Some(name),
        None => optional(conn.query_row(&format!("SELECT {NAME} FROM Profile LIMIT 1"), [], |row| row.get::<_, Option<String>>(0))).ok().flatten().flatten(),
    };
    Ok(Some(Found { token, label }))
}

/// `Flighty.sqlite`, the older Core Data store: the first user's token,
/// and the first profile's name where the store has one.
fn read_legacy(conn: &Connection) -> rusqlite::Result<Option<Found>> {
    let token = optional(conn.query_row("SELECT ZTOKEN FROM ZUSER WHERE ZTOKEN IS NOT NULL AND ZTOKEN != '' LIMIT 1", [], |row| row.get::<_, rusqlite::types::Value>(0)))?;
    let Some(token) = token else { return Ok(None) };
    let token = text(token).unwrap_or_default();
    let label = optional(conn.query_row("SELECT COALESCE(NULLIF(TRIM(ZFULLNAME), ''), NULLIF(TRIM(ZFIRSTNAME), '')) FROM ZPROFILE LIMIT 1", [], |row| row.get::<_, Option<String>>(0))).ok().flatten().flatten();
    Ok(Some(Found { token, label }))
}

/// A token's shape: [`TOKEN_LEAST`] to [`TOKEN_MOST`] printable ASCII
/// characters with no space, matched whole by the way's pattern where it
/// gives one.
pub(super) fn token_ok(token: &str, pattern: Option<&regex::Regex>) -> bool {
    (TOKEN_LEAST..=TOKEN_MOST).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_graphic()) && pattern.is_none_or(|pattern| pattern.is_match(token))
}

/// An account's name as the app shows it, made safe to show: control and
/// direction characters gone, spaces folded, at most
/// [`ACCOUNT_LABEL_MOST`] characters. None when nothing is left, or when it
/// looks like a token (`eyJ…`, or dotted words with no space).
pub(super) fn account_label(raw: &str) -> Option<String> {
    let invisible = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let cleaned: String = raw.chars().map(|c| if invisible(c) { ' ' } else { c }).collect();
    let folded = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = folded.chars().take(ACCOUNT_LABEL_MOST).collect();
    let label = capped.trim_end().to_owned();
    let token_like = label.starts_with("eyJ") || (!label.contains(' ') && label.matches('.').count() >= 2);
    (!label.is_empty() && !token_like).then_some(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmbGlnaHR5LXRlc3QifQ.c2lnbmF0dXJlLXZhbHVl";
    const PATTERN: &str = r"^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-flighty-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn jwt() -> regex::Regex {
        regex::Regex::new(PATTERN).unwrap()
    }

    /// Flighty's database today, as the app writes it.
    fn main_db(docs: &Path, token: Option<&str>, full: Option<&str>, first: Option<&str>) {
        let conn = Connection::open(docs.join(FLIGHTY_MAIN_DB)).unwrap();
        conn.execute_batch("CREATE TABLE Account (id TEXT PRIMARY KEY, authToken TEXT); CREATE TABLE Profile (id TEXT PRIMARY KEY, accountId TEXT, fullName TEXT, firstName TEXT);").unwrap();
        conn.execute("INSERT INTO Account (id, authToken) VALUES ('acc-1', ?1)", [token]).unwrap();
        conn.execute("INSERT INTO Profile (id, accountId, fullName, firstName) VALUES ('p-1', 'acc-1', ?1, ?2)", rusqlite::params![full, first]).unwrap();
    }

    /// Flighty's older Core Data store.
    fn legacy_db(docs: &Path, token: Option<&str>, full: Option<&str>) {
        let conn = Connection::open(docs.join(FLIGHTY_LEGACY_DB)).unwrap();
        conn.execute_batch("CREATE TABLE ZUSER (Z_PK INTEGER PRIMARY KEY, ZTOKEN VARCHAR); CREATE TABLE ZPROFILE (Z_PK INTEGER PRIMARY KEY, ZFULLNAME VARCHAR, ZFIRSTNAME VARCHAR);").unwrap();
        conn.execute("INSERT INTO ZUSER (ZTOKEN) VALUES (?1)", [token]).unwrap();
        conn.execute("INSERT INTO ZPROFILE (ZFULLNAME, ZFIRSTNAME) VALUES (?1, 'Grace')", [full]).unwrap();
    }

    fn listing(dir: &Path) -> Vec<OsString> {
        let mut names: Vec<OsString> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        names
    }

    fn runner(dir: &Path) -> Runner {
        std::fs::create_dir_all(dir.join("data")).unwrap();
        Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: super::super::Clipboard::Unavailable, mcp: None }
    }

    #[test]
    fn todays_database_gives_the_token_and_the_accounts_name() {
        let docs = scratch("main");
        main_db(&docs, Some(TOKEN), Some("  Ada   Lovelace "), Some("Ada"));
        let before = listing(&docs);
        let found = read_flighty(&docs, Some(&jwt())).unwrap();
        assert_eq!((found.token.as_str(), found.label.as_deref()), (TOKEN, Some("Ada Lovelace")));
        assert!(!format!("{found:?}").contains(TOKEN), "never printed");
        assert_eq!(listing(&docs), before, "nothing made beside the database");
        let _ = std::fs::remove_dir_all(docs);
    }

    #[test]
    fn a_first_name_alone_names_the_account_and_no_name_is_none() {
        let docs = scratch("first");
        main_db(&docs, Some(TOKEN), Some("   "), Some("Ada"));
        assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap().label.as_deref(), Some("Ada"));
        let docs2 = scratch("noname");
        main_db(&docs2, Some(TOKEN), None, None);
        assert_eq!(read_flighty(&docs2, Some(&jwt())).unwrap().label, None);
        for dir in [docs, docs2] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_older_store_is_read_when_todays_database_keeps_no_token() {
        let docs = scratch("legacy");
        main_db(&docs, Some(""), Some("Ada Lovelace"), None);
        legacy_db(&docs, Some(TOKEN), Some("Grace Hopper"));
        let found = read_flighty(&docs, Some(&jwt())).unwrap();
        assert_eq!((found.token.as_str(), found.label.as_deref()), (TOKEN, Some("Grace Hopper")));
        let alone = scratch("legacy-alone");
        legacy_db(&alone, Some(TOKEN), None);
        assert_eq!(read_flighty(&alone, Some(&jwt())).unwrap().label.as_deref(), Some("Grace"), "its first name where no full name");
        for dir in [docs, alone] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn each_failure_is_said_in_words_that_name_no_path_and_no_token() {
        // No folder at all.
        let gone = scratch("gone").join("nothing-here");
        assert_eq!(read_flighty(&gone, Some(&jwt())).unwrap_err(), Failure::NotFound);
        // A folder, no database.
        let empty = scratch("empty");
        assert_eq!(read_flighty(&empty, Some(&jwt())).unwrap_err(), Failure::NotFound);
        // A database with no token in it, and one with no Account table.
        let out = scratch("signed-out");
        main_db(&out, None, Some("Ada"), None);
        assert_eq!(read_flighty(&out, Some(&jwt())).unwrap_err(), Failure::SignedOut);
        let other = scratch("other-schema");
        Connection::open(other.join(FLIGHTY_MAIN_DB)).unwrap().execute_batch("CREATE TABLE Something (x TEXT);").unwrap();
        assert_eq!(read_flighty(&other, Some(&jwt())).unwrap_err(), Failure::SignedOut);
        // A token of the wrong shape: not a JWT, too short, with a space.
        for bad in ["not-a-jwt-at-all-but-long-enough", "a.b.c", "eyJhbGciOiJIUzI1NiJ9.eyJzdWIi OiJ4In0.c2ln", "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.c2ln\n"] {
            let docs = scratch("bad");
            main_db(&docs, Some(bad), None, None);
            assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap_err(), Failure::BadToken, "{bad:?}");
            let _ = std::fs::remove_dir_all(docs);
        }
        // Not a database.
        let junk = scratch("junk");
        std::fs::write(junk.join(FLIGHTY_MAIN_DB), b"this is not sqlite, just bytes that go on for a while").unwrap();
        assert_eq!(read_flighty(&junk, Some(&jwt())).unwrap_err(), Failure::Unreadable);
        // macOS's privacy controls (EPERM) and a missing app (ENOENT).
        assert_eq!(Failure::of_io(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)), Failure::Blocked);
        assert_eq!(Failure::of_io(&std::io::Error::from_raw_os_error(1)), Failure::Blocked);
        assert_eq!(Failure::of_io(&std::io::Error::from(std::io::ErrorKind::NotFound)), Failure::NotFound);
        for failure in [Failure::Blocked, Failure::Unreadable, Failure::BadToken, Failure::SignedOut, Failure::NotFound] {
            let said = failure.message();
            assert!(!said.contains('/') || said.contains("Privacy & Security"), "{said}");
            assert!(!said.contains("eyJ") && !said.contains("Library") && !said.contains(".db") && !said.contains(".sqlite"), "{said}");
            assert!(said.ends_with('.'), "{said}");
        }
        assert_eq!(BLOCKED, "macOS blocked Pill from reading Flighty's app data. Allow Full Disk Access for Pill in System Settings → Privacy & Security, then try again.");
        assert_eq!(NOT_MACOS, "One-click Flighty sign-in is only available on macOS. Choose your Mac or switch to Account token.");
        for dir in [empty, out, other, junk] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_a_database_or_its_log_is_refused() {
        let outside = scratch("outside");
        main_db(&outside, Some(TOKEN), Some("Mallory"), None);
        let docs = scratch("linked");
        std::os::unix::fs::symlink(outside.join(FLIGHTY_MAIN_DB), docs.join(FLIGHTY_MAIN_DB)).unwrap();
        assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap_err(), Failure::Unreadable, "a database that is a link is never followed");
        let docs2 = scratch("linked-log");
        main_db(&docs2, Some(TOKEN), None, None);
        std::os::unix::fs::symlink(outside.join(FLIGHTY_MAIN_DB), docs2.join(format!("{FLIGHTY_MAIN_DB}-wal"))).unwrap();
        assert_eq!(read_flighty(&docs2, Some(&jwt())).unwrap_err(), Failure::Unreadable, "nor a log that is one");
        let docs3 = scratch("dir");
        std::fs::create_dir(docs3.join(FLIGHTY_MAIN_DB)).unwrap();
        assert_eq!(read_flighty(&docs3, Some(&jwt())).unwrap_err(), Failure::Unreadable);
        for dir in [outside, docs, docs2, docs3] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The app open: its sign-in still in the write-ahead log is read, and
    /// no file is made. The app closed: the database alone, opened
    /// `immutable`, makes no `-shm` or `-wal` beside it.
    #[test]
    fn a_live_log_is_read_and_nothing_is_ever_made_beside_the_database() {
        let docs = scratch("wal");
        let app = Connection::open(docs.join(FLIGHTY_MAIN_DB)).unwrap();
        app.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE Account (id TEXT PRIMARY KEY, authToken TEXT); CREATE TABLE Profile (id TEXT, accountId TEXT, fullName TEXT, firstName TEXT);").unwrap();
        app.execute("INSERT INTO Account (id, authToken) VALUES ('acc-1', ?1)", [TOKEN]).unwrap();
        assert!(sidecar(&docs.join(FLIGHTY_MAIN_DB), "-wal").is_file() && sidecar(&docs.join(FLIGHTY_MAIN_DB), "-shm").is_file());
        let before = listing(&docs);
        assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap().token, TOKEN, "the sign-in still in the log");
        assert_eq!(listing(&docs), before);
        drop(app);
        // Closed: SQLite folds the log in and removes it.
        let closed = listing(&docs);
        assert_eq!(closed, vec![OsString::from(FLIGHTY_MAIN_DB)], "{closed:?}");
        assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap().token, TOKEN);
        assert_eq!(listing(&docs), closed, "no -shm or -wal made by the read");
        let _ = std::fs::remove_dir_all(docs);
    }

    #[test]
    fn an_accounts_name_is_cleaned_and_one_that_looks_like_a_token_is_dropped() {
        assert_eq!(account_label("Ada\u{0}\u{7}Lovelace\n").as_deref(), Some("Ada Lovelace"));
        assert_eq!(account_label("\u{202E}Ada\u{200B}").as_deref(), Some("Ada"));
        assert_eq!(account_label(&"x".repeat(200)).map(|label| label.chars().count()), Some(ACCOUNT_LABEL_MOST));
        assert_eq!(account_label(&"é".repeat(100)).map(|label| label.chars().count()), Some(ACCOUNT_LABEL_MOST), "characters, not bytes");
        for dropped in ["", "   ", "\u{0}\u{1}", TOKEN, "eyJ", "abc.def.ghi", "eyJ hello"] {
            assert_eq!(account_label(dropped), None, "{dropped:?}");
        }
        assert_eq!(account_label("Dr. J. Smith").as_deref(), Some("Dr. J. Smith"), "dotted words with spaces are a name");
        assert!(token_ok(TOKEN, Some(&jwt())) && token_ok(TOKEN, None));
        assert!(!token_ok(&format!("{TOKEN}\u{e9}"), None) && !token_ok(&"a".repeat(TOKEN_MOST + 1), None) && !token_ok("short", None));
    }

    #[test]
    fn immutable_uris_encode_what_sqlite_would_read_as_its_own() {
        // A full path has its drive on Windows (`C:`, its colon encoded).
        let (drive, said) = if cfg!(windows) { ("C:", "C%3A") } else { ("", "") };
        let uri = |path: &str, immutable: bool| read_only_uri(Path::new(&format!("{drive}{path}")), immutable);
        assert_eq!(uri("/Users/a b/Docs/x.db", true), Some(format!("file:{said}/Users/a%20b/Docs/x.db?mode=ro&immutable=1")));
        assert_eq!(uri("/x/a?b#c%d.db", true), Some(format!("file:{said}/x/a%3Fb%23c%25d.db?mode=ro&immutable=1")));
        assert_eq!(uri("/x/y.db", false), Some(format!("file:{said}/x/y.db?mode=ro")));
        assert_eq!(read_only_uri(Path::new("relative.db"), true), None);
    }

    /// Read and kept: the profile keeps `FLIGHTY_TOKEN`, and the answer
    /// names it and the account, never the token.
    #[tokio::test]
    async fn an_import_keeps_the_token_on_this_machine_and_answers_without_it() {
        let dir = scratch("seal");
        let docs = dir.join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        main_db(&docs, Some(TOKEN), Some("Ada Lovelace"), None);
        let runner = runner(&dir);
        let answer = import_from(&runner, "flighty", "default", "FLIGHTY_TOKEN", Some(PATTERN), docs.clone(), READ_WAIT, read_flighty).await;
        assert_eq!(answer, IntegrationResult::SecretImported { saved: vec!["FLIGHTY_TOKEN".into()], account_label: Some("Ada Lovelace".into()) });
        assert!(!serde_json::to_string(&answer).unwrap().contains(TOKEN));
        let kept = super::super::read_secrets(&runner.secrets_file("flighty", "default").unwrap()).unwrap();
        assert_eq!(kept.get("FLIGHTY_TOKEN").map(String::as_str), Some(TOKEN));
        // Beside what the profile kept already, never in its place.
        runner.secrets_set("flighty", "work", &SecretMap([("OTHER_KEY".to_owned(), "kept-value-123".to_owned())].into())).unwrap();
        assert!(matches!(import_from(&runner, "flighty", "work", "FLIGHTY_TOKEN", Some(PATTERN), docs.clone(), READ_WAIT, read_flighty).await, IntegrationResult::SecretImported { .. }));
        let both = super::super::read_secrets(&runner.secrets_file("flighty", "work").unwrap()).unwrap();
        assert_eq!(both.len(), 2);
        // A failure keeps nothing and says no path.
        let empty = dir.join("Empty");
        std::fs::create_dir_all(&empty).unwrap();
        let refused = import_from(&runner, "flighty", "solo", "FLIGHTY_TOKEN", Some(PATTERN), empty.clone(), READ_WAIT, read_flighty).await;
        assert_eq!(refused, IntegrationResult::Refused { reason: NOT_FOUND.into() });
        assert!(!serde_json::to_string(&refused).unwrap().contains(dir.to_str().unwrap()));
        assert!(super::super::read_secrets(&runner.secrets_file("flighty", "solo").unwrap()).unwrap().is_empty());
        // Read but not kept (the node's folder gone): said with no path.
        let gone = Runner { data: dir.join("no-such-data"), ..runner.clone() };
        assert_eq!(import_from(&gone, "flighty", "default", "FLIGHTY_TOKEN", Some(PATTERN), docs.clone(), READ_WAIT, read_flighty).await, IntegrationResult::Refused { reason: NOT_KEPT.into() });
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The order as the hub sends it: its variable must be the source's
    /// own, a newer source is refused, and anywhere but a Mac it is refused
    /// in the words the sheet shows.
    #[tokio::test]
    async fn the_order_is_held_to_its_source() {
        use pill_proto::integrations_exec::IntegrationOp;
        let dir = scratch("order");
        let runner = runner(&dir);
        let order = |source: LocalSecretSource, env: &str| IntegrationOp::ProfileSecretImport { integration_id: "flighty".into(), profile: "default".into(), source, env: env.into(), pattern: Some(PATTERN.into()) };
        assert_eq!(runner.answer(order(LocalSecretSource::FlightyMacosApp, "AWS_SECRET_ACCESS_KEY")).await, IntegrationResult::Refused { reason: UNKNOWN_SOURCE.into() });
        // Review 1 P2-1: Flighty's token is kept for the built-in Flighty's profiles alone, whatever variable is named.
        for other in ["github", "me.ardud.flighty", "flighty-two", ""] {
            let elsewhere = IntegrationOp::ProfileSecretImport { integration_id: other.into(), profile: "default".into(), source: LocalSecretSource::FlightyMacosApp, env: "FLIGHTY_TOKEN".into(), pattern: Some(PATTERN.into()) };
            assert_eq!(runner.answer(elsewhere).await, IntegrationResult::Refused { reason: UNKNOWN_SOURCE.into() }, "{other}");
        }
        assert_eq!(runner.answer(order(LocalSecretSource::Unknown, "FLIGHTY_TOKEN")).await, IntegrationResult::Refused { reason: UNKNOWN_SOURCE.into() });
        let answer = runner.answer(order(LocalSecretSource::FlightyMacosApp, "FLIGHTY_TOKEN")).await;
        if cfg!(target_os = "macos") {
            assert!(matches!(answer, IntegrationResult::Refused { .. } | IntegrationResult::SecretImported { .. }), "{answer:?}");
        } else {
            assert_eq!(answer, IntegrationResult::Refused { reason: NOT_MACOS.into() });
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 P1-1: a read macOS holds behind its prompt is waited on for
    /// a while and no longer, under no lock (a save of the same profile
    /// goes on meanwhile), and what it reads too late is never kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_macos_holds_is_refused_in_time_and_never_kept_late() {
        let dir = scratch("held");
        let docs = dir.join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        main_db(&docs, Some(TOKEN), Some("Ada Lovelace"), None);
        let runner = runner(&dir);
        let (go, held) = std::sync::mpsc::channel::<()>();
        let slow = move |docs: &Path, pattern: Option<&regex::Regex>| {
            // Held as macOS holds it, until let go.
            let _ = held.recv_timeout(std::time::Duration::from_secs(10));
            read_flighty(docs, pattern)
        };
        let started = std::time::Instant::now();
        let answer = import_from(&runner, "flighty", "default", "FLIGHTY_TOKEN", Some(PATTERN), docs.clone(), std::time::Duration::from_millis(200), slow).await;
        assert_eq!(answer, IntegrationResult::Refused { reason: PROMPT_WAIT.into() });
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "answered in its wait, not when macOS let go");
        // The profile's lock was never held by the wait.
        let save = runner.answer(pill_proto::integrations_exec::IntegrationOp::ProfileSecretSet { integration_id: "flighty".into(), profile: "default".into(), secrets: SecretMap([("OTHER_KEY".to_owned(), "kept-value-123".to_owned())].into()), forge_hosts: Vec::new() });
        assert!(matches!(tokio::time::timeout(std::time::Duration::from_secs(5), save).await, Ok(IntegrationResult::SecretsSaved { .. })));
        // Let go late: what it read is dropped, never kept.
        go.send(()).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let kept = super::super::read_secrets(&runner.secrets_file("flighty", "default").unwrap()).unwrap();
        assert!(!kept.contains_key("FLIGHTY_TOKEN"), "{:?}", kept.keys().collect::<Vec<_>>());
        assert_eq!(READ_WAIT, std::time::Duration::from_secs(20));
        assert!(READ_WAIT < std::time::Duration::from_secs(35), "within the hub's own wait on the order");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 M6: a rollback journal beside the database is weighed, never
    /// read around (`immutable`), and nothing is made beside it.
    #[test]
    fn a_rollback_journal_is_weighed_and_nothing_is_made() {
        let docs = scratch("journal");
        main_db(&docs, Some(TOKEN), Some("Ada"), None);
        // A journal that is no hot one (empty): read as it is.
        std::fs::write(docs.join(format!("{FLIGHTY_MAIN_DB}-journal")), b"").unwrap();
        let before = listing(&docs);
        assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap().token, TOKEN);
        assert_eq!(listing(&docs), before);
        assert!(rollback_journal_mode(&docs.join(FLIGHTY_MAIN_DB)), "a rollback-journal database says so in its header");
        // A journal that is a link is never followed.
        #[cfg(unix)]
        {
            std::fs::remove_file(docs.join(format!("{FLIGHTY_MAIN_DB}-journal"))).unwrap();
            std::os::unix::fs::symlink("/etc/hostname", docs.join(format!("{FLIGHTY_MAIN_DB}-journal"))).unwrap();
            assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap_err(), Failure::Unreadable);
        }
        let _ = std::fs::remove_dir_all(docs);
    }

    /// Review 2 P2-B: a WAL database with a stray `-journal` (no `-wal` or
    /// `-shm`) is still read `immutable`: nothing is made beside it.
    #[test]
    fn a_wal_database_with_a_stray_journal_makes_nothing() {
        let docs = scratch("wal-journal");
        {
            let app = Connection::open(docs.join(FLIGHTY_MAIN_DB)).unwrap();
            app.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE Account (id TEXT PRIMARY KEY, authToken TEXT); CREATE TABLE Profile (id TEXT, accountId TEXT, fullName TEXT, firstName TEXT);").unwrap();
            app.execute("INSERT INTO Account (id, authToken) VALUES ('acc-1', ?1)", [TOKEN]).unwrap();
        }
        assert!(!rollback_journal_mode(&docs.join(FLIGHTY_MAIN_DB)), "a WAL database's header says 2");
        std::fs::write(docs.join(format!("{FLIGHTY_MAIN_DB}-journal")), b"").unwrap();
        let before = listing(&docs);
        assert_eq!(before.len(), 2, "{before:?}");
        assert_eq!(read_flighty(&docs, Some(&jwt())).unwrap().token, TOKEN);
        assert_eq!(listing(&docs), before, "no -wal or -shm made");
        let _ = std::fs::remove_dir_all(docs);
    }

    /// Review 2 P2-A: a profile removed while its read is under way keeps
    /// nothing: the read's token is dropped, and no secrets file is made.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_profile_wiped_during_its_read_keeps_nothing() {
        let dir = scratch("wiped");
        let docs = dir.join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        main_db(&docs, Some(TOKEN), Some("Ada Lovelace"), None);
        let runner = runner(&dir);
        let (go, held) = std::sync::mpsc::channel::<()>();
        let slow = move |docs: &Path, pattern: Option<&regex::Regex>| {
            let _ = held.recv_timeout(std::time::Duration::from_secs(10));
            read_flighty(docs, pattern)
        };
        let reading = {
            let runner = runner.clone();
            let docs = docs.clone();
            tokio::spawn(async move { import_from(&runner, "flighty", "travel", "FLIGHTY_TOKEN", Some(PATTERN), docs, std::time::Duration::from_secs(8), slow).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let wiped = runner.answer(pill_proto::integrations_exec::IntegrationOp::ProfileWipe { integration_id: "flighty".into(), profile: "travel".into() }).await;
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{wiped:?}");
        go.send(()).unwrap();
        assert_eq!(reading.await.unwrap(), IntegrationResult::Refused { reason: WIPED.into() });
        assert!(!runner.secrets_file("flighty", "travel").unwrap().exists(), "no secrets file for a removed profile");
        // A read started after the wipe keeps its token as ever.
        let again = import_from(&runner, "flighty", "travel", "FLIGHTY_TOKEN", Some(PATTERN), docs.clone(), READ_WAIT, read_flighty).await;
        assert!(matches!(again, IntegrationResult::SecretImported { .. }), "{again:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every sentence this machine refuses with is one fixed line, listed,
    /// naming no program, path or token.
    #[test]
    fn every_refusal_is_listed_and_plain() {
        let mut seen = std::collections::BTreeSet::new();
        for said in REFUSALS {
            assert!(seen.insert(said), "{said}");
            assert!(said.ends_with('.') && !said.contains("pill.dev") && !said.contains("eyJ") && !said.contains("Library/"), "{said}");
        }
        for failure in [Failure::Blocked, Failure::Unreadable, Failure::BadToken, Failure::SignedOut, Failure::NotFound] {
            assert!(REFUSALS.contains(&failure.message()), "{failure:?}");
        }
    }
}
