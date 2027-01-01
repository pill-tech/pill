//! The node's own look at its disk, its logs and its stores, sent to a hub
//! that takes it ([`NODE_DIAGNOSTICS_FEATURE`]) after every welcome and
//! every [`EVERY`] while connected ([`NodeFrame::Diagnostics`]), and once
//! more as a retention sweep ends or its settings change. The hub
//! keeps the last one for `node.diagnostics`, which any thread the hub
//! lets read it, a cloud sandbox's included, reads with no ask: nothing is
//! asked of the node, so a node in trouble is read without being touched.
//!
//! Sizes, counts and times alone ([`pill_proto::node_diag`]):
//!
//! - its standard output and error, where they are files (a service
//!   manager's log, which the node moves to `.old` past 64 MiB:
//!   [`crate::stdio_log`]), by `fstat` on the descriptors it already holds;
//! - the logs in its folder and its engine's (`*.log*`), by `stat`,
//!   never followed through a link, never opened;
//! - its stores (`node.sqlite3`, the engine's `docs.sqlite3`): their
//!   files' sizes, and their page size, pages and free pages through a
//!   read-only SQLite connection of their own. Never through a file handle
//!   of the node's own: the node and its engine hold those stores open in
//!   this process, and closing any other handle on one would let go of
//!   SQLite's locks on it;
//! - the disk its folder is on, and how the last retention sweep ended
//!   (each harness's store left past its cap among it). What waits for the
//!   hub's acknowledgement is in its heartbeat, never here.
//!
//! Never a file's contents, a secret, or an absolute path: each file is
//! named from the node's folder. Never from a sandbox: its disk is no
//! machine of the workspace's.
//!
//! [`NODE_DIAGNOSTICS_FEATURE`]: pill_proto::wire::NODE_DIAGNOSTICS_FEATURE

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use pill_proto::node_diag::{bounded_name, DiskRoom, FileSize, LeftOut, NodeDiagnostics, RetentionSummary, StoreSize, MOST_LOGS};
use pill_proto::wire::NodeFrame;
use pill_proto::Millis;

use crate::node::Node;

/// How often a connected node looks again.
pub const EVERY: Duration = Duration::from_secs(5 * 60);

/// The most entries one folder's listing reads, looking for logs.
const MOST_ENTRIES: usize = 4_096;

/// The node's stores, by name and where in its folder.
const STORES: &[(&str, &str)] = &[("node", "node.sqlite3"), ("docs", "engine/docs.sqlite3")];

/// The folders, in the node's, whose `*.log*` files are its logs.
const LOG_DIRS: &[&str] = &["", "engine/logs"];

/// What the node keeps of its looks between them.
#[derive(Default)]
struct State {
    /// The hub of this connection takes looks, and the node is no sandbox.
    takes: AtomicBool,
    /// Look now, off the clock: after a welcome, a sweep, or a change of
    /// the sweep's settings ([`look_soon`]).
    wake: tokio::sync::Notify,
    /// The loop of looks is running.
    started: OnceLock<()>,
}

fn state() -> &'static State {
    static STATE: OnceLock<State> = OnceLock::new();
    STATE.get_or_init(State::default)
}

/// The hub welcomed the node: from now on it is sent looks if it takes
/// them, one at once, and the loop of looks starts the first time.
pub fn welcomed(node: &Arc<Node>, hub_takes: bool, sandbox: bool) {
    let state = state();
    let takes = hub_takes && !sandbox && !node.shared.in_sandbox();
    state.takes.store(takes, Ordering::Release);
    if !takes {
        return;
    }
    if state.started.set(()).is_ok() {
        let node = node.clone();
        tokio::spawn(async move { run(node).await });
    } else {
        state.wake.notify_one();
    }
}

/// Has the node look again now rather than at its next round, where its
/// hub takes looks: something a look says has just changed.
pub fn look_soon() {
    let state = state();
    if state.takes.load(Ordering::Acquire) {
        state.wake.notify_one();
    }
}

/// How a retention sweep of `node`'s ended, for its next look, taken now:
/// its stores past their caps held to [`MOST_LOGS`], each name to its bound.
pub fn note_sweep(node: &Node, mut summary: RetentionSummary) {
    summary.over_cap.truncate(MOST_LOGS);
    for over in &mut summary.over_cap {
        over.harness = bounded_name(&over.harness);
    }
    node.shared.retention.note_ended(summary);
    look_soon();
}

/// One look at once, then one every [`EVERY`] or as it is woken
/// ([`look_soon`], a welcome), sent while the line is up to a hub that
/// takes it.
async fn run(node: Arc<Node>) {
    let state = state();
    loop {
        if state.takes.load(Ordering::Acquire) && node.link.connected() {
            let at = node.clone();
            match tokio::task::spawn_blocking(move || look_now(&at)).await {
                Ok(look) => node.link.send(NodeFrame::Diagnostics(look)),
                Err(err) => tracing::warn!(error = %err, "the node's look at its disk and logs stopped"),
            }
        }
        tokio::select! {
            () = tokio::time::sleep(EVERY) => {}
            () = state.wake.notified() => {}
        }
    }
}

/// One look at the node as it is now. With its sweep off, how the last one
/// ended is left out, read from the settings at each look: what a sweep
/// under way as it was turned off says after is left out too.
fn look_now(node: &Node) -> NodeDiagnostics {
    let sweep = crate::retention::live_config(node).enabled.then(|| node.shared.retention.ended()).flatten();
    let uptime_ms = u64::try_from(crate::link::mono_ms()).unwrap_or(0);
    look(&node.shared.config.data, stdio(), sweep, uptime_ms, now_ms())
}

/// A look at the node's folder `data`, with its own output's files
/// (`stdio`) and what it knows besides.
pub fn look(data: &Path, stdio: Vec<FileSize>, retention: Option<RetentionSummary>, uptime_ms: u64, at: Millis) -> NodeDiagnostics {
    let mut logs = stdio;
    for dir in LOG_DIRS {
        logs.extend(logs_in(data, dir));
    }
    logs.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let left: Vec<FileSize> = logs.split_off(logs.len().min(MOST_LOGS));
    let logs_left_out = (!left.is_empty()).then(|| LeftOut { files: left.len() as u64, bytes: left.iter().map(|f| f.bytes).sum() });
    let stores = STORES.iter().filter_map(|(name, at)| store(name, &data.join(at))).collect();
    NodeDiagnostics { at, uptime_ms, disk: disk(data), logs, logs_left_out, stores, retention }
}

/// The `*.log*` files right in `dir` of the node's folder: their sizes,
/// never their contents, never through a link.
fn logs_in(data: &Path, dir: &str) -> Vec<FileSize> {
    let Ok(entries) = std::fs::read_dir(data.join(dir)) else { return Vec::new() };
    entries
        .take(MOST_ENTRIES)
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.contains(".log") {
                return None;
            }
            // `DirEntry::metadata` does not follow a link.
            let meta = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            let shown = if dir.is_empty() { name } else { format!("{dir}/{name}") };
            Some(FileSize { name: bounded_name(&shown), bytes: meta.len(), modified: modified(&meta) })
        })
        .collect()
}

/// One store's files' sizes, and its pages as SQLite says them. None where
/// it is not there.
fn store(name: &str, path: &Path) -> Option<StoreSize> {
    let meta = std::fs::symlink_metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let wal_bytes = std::fs::symlink_metadata(&wal).map(|m| m.len()).unwrap_or(0);
    let pages = pages(path);
    Some(StoreSize {
        name: name.to_owned(),
        bytes: meta.len(),
        wal_bytes,
        page_size: pages.map(|p| p.0),
        page_count: pages.map(|p| p.1),
        freelist_pages: pages.map(|p| p.2),
    })
}

/// A store's page size, pages and free pages, read on a read-only SQLite
/// connection of its own that waits for nothing: never a file handle of
/// the node's (see the module's words), never a row, never a write. None
/// where SQLite does not answer at once.
fn pages(path: &Path) -> Option<(u32, u32, u32)> {
    use rusqlite::OpenFlags;
    let db = rusqlite::Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    db.busy_timeout(Duration::from_millis(250)).ok()?;
    let pragma = |name: &str| db.query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, i64>(0)).ok().and_then(|n| u32::try_from(n).ok());
    Some((pragma("page_size")?, pragma("page_count")?, pragma("freelist_count")?))
}

/// The room on the disk holding `dir`.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
fn disk(dir: &Path) -> Option<DiskRoom> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-ended path and a statvfs of our own to fill.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    Some(DiskRoom { total_bytes: (stat.f_blocks as u64).saturating_mul(block), free_bytes: (stat.f_bavail as u64).saturating_mul(block) })
}

#[cfg(not(unix))]
fn disk(_dir: &Path) -> Option<DiskRoom> {
    None
}

/// The node's standard output and error where they are files, by `fstat`
/// on the descriptors it holds (never opened or closed here): one entry
/// for both when they are the same file.
#[cfg(unix)]
fn stdio() -> Vec<FileSize> {
    let stat = |fd: libc::c_int| {
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: a descriptor the process holds, and a stat of our own.
        (unsafe { libc::fstat(fd, &mut stat) } == 0 && (stat.st_mode & libc::S_IFMT) == libc::S_IFREG).then_some(stat)
    };
    #[allow(clippy::unnecessary_cast)]
    let file = |name: &str, stat: &libc::stat| FileSize { name: name.to_owned(), bytes: stat.st_size.max(0) as u64, modified: Some((stat.st_mtime as i64).saturating_mul(1000)) };
    match (stat(1), stat(2)) {
        (Some(out), Some(err)) if (out.st_dev, out.st_ino) == (err.st_dev, err.st_ino) => vec![file("stdout+stderr", &out)],
        (out, err) => out.map(|s| file("stdout", &s)).into_iter().chain(err.map(|s| file("stderr", &s))).collect(),
    }
}

#[cfg(not(unix))]
fn stdio() -> Vec<FileSize> {
    Vec::new()
}

fn modified(meta: &std::fs::Metadata) -> Option<Millis> {
    let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Millis::try_from(since.as_millis()).ok()
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-node-diag-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("engine/logs")).unwrap();
        dir
    }

    /// Logs by size, largest first, named from the node's folder; the rest
    /// past the bound counted; a link and a file that is no log left out.
    #[test]
    fn logs_are_sized_largest_first_and_bounded() {
        let data = folder("logs");
        std::fs::write(data.join("coalition-workers.log"), vec![b'x'; 300]).unwrap();
        std::fs::write(data.join("notes.txt"), vec![b'x'; 9_000]).unwrap();
        for i in 0..(MOST_LOGS + 2) {
            std::fs::write(data.join(format!("engine/logs/zeron-headless.log.old.{i}")), vec![b'x'; 10 + i]).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", data.join("engine/logs/linked.log")).unwrap();
        let stdio = vec![FileSize { name: "stdout+stderr".into(), bytes: 1_000, modified: None }];
        let look = look(&data, stdio, None, 5, 7);
        assert_eq!(look.logs.len(), MOST_LOGS);
        assert_eq!(look.logs[0].name, "stdout+stderr");
        assert_eq!(look.logs[1].name, "coalition-workers.log");
        assert_eq!(look.logs[2].name, format!("engine/logs/zeron-headless.log.old.{}", MOST_LOGS + 1));
        assert!(look.logs.iter().all(|f| !f.name.starts_with('/') && !f.name.contains("linked") && !f.name.contains("notes")), "{:?}", look.logs);
        assert_eq!(look.logs_left_out, Some(LeftOut { files: 4, bytes: 10 + 11 + 12 + 13 }));
        assert_eq!((look.uptime_ms, look.at), (5, 7));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A store is read for its sizes and pages alone, on a read-only
    /// connection beside one that holds it open and writes; a store not
    /// there is left out, and nothing is made.
    #[test]
    fn a_store_gives_its_sizes_and_free_pages_and_one_not_there_is_left_out() {
        let data = folder("stores");
        let path = data.join("node.sqlite3");
        let held = rusqlite::Connection::open(&path).unwrap();
        held.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t (x BLOB); INSERT INTO t VALUES (zeroblob(400000)); DELETE FROM t;").unwrap();
        let look = look(&data, Vec::new(), None, 0, 0);
        assert_eq!(look.stores.len(), 1, "{:?}", look.stores);
        let node = &look.stores[0];
        assert_eq!(node.name, "node");
        assert!(node.wal_bytes > 0, "{node:?}");
        assert_eq!(node.page_size, Some(4096));
        assert!(node.page_count.unwrap() > 90 && node.freelist_pages.unwrap() > 90, "the deleted blob's pages are free: {node:?}");
        // The connection that holds it writes on, its lock never let go.
        held.execute_batch("INSERT INTO t VALUES (1);").unwrap();
        assert!(!data.join("engine/docs.sqlite3").exists(), "no store is made");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    #[test]
    fn the_disk_holding_the_folder_has_room() {
        let data = folder("disk");
        let disk = disk(&data).unwrap();
        assert!(disk.total_bytes > 0 && disk.free_bytes <= disk.total_bytes, "{disk:?}");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// How a sweep ended is in the next look, its stores past their caps
    /// held to their bounds.
    #[tokio::test]
    async fn a_sweep_noted_is_in_the_next_look() {
        use pill_proto::node_diag::{OverCapStore, MOST_NAME_CHARS};
        let place = crate::node::test_node::Place::new("diag-noted");
        let node = place.node().await;
        assert_eq!(look_now(&node).retention, None, "before the first");
        let over: Vec<OverCapStore> = (0..MOST_LOGS + 2).map(|i| OverCapStore { harness: format!("{i}{}", "c".repeat(200)), over_bytes: 7, ..Default::default() }).collect();
        note_sweep(&node, RetentionSummary { at: 9, bytes_taken: 100, over_cap_bytes: 56_800_000_000, pages_reclaimed: 3, errors: 1, over_cap: over });
        let sweep = look_now(&node).retention.unwrap();
        assert_eq!((sweep.at, sweep.bytes_taken, sweep.over_cap_bytes, sweep.pages_reclaimed, sweep.errors), (9, 100, 56_800_000_000, 3, 1));
        assert_eq!(sweep.over_cap.len(), MOST_LOGS);
        assert!(sweep.over_cap.iter().all(|o| o.harness.chars().count() == MOST_NAME_CHARS && o.over_bytes == 7));
    }

    /// A cleanup the member asks for, through the hub or `pill-node gc`'s
    /// socket, is in the next look as a scheduled sweep is; a dry run never
    /// is. With the sweep turned off none is, one that ends after included;
    /// turned on again, the last one is.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cleanup_asked_for_is_in_the_next_look_and_none_is_while_the_sweep_is_off() {
        use crate::retention::{ask_running_node, bind_gc_socket, live_config, run_gc, serve_gc, NodeHost};
        use pill_proto::storage::NodeRetentionSettings;
        const MIB: u64 = 1 << 20;
        let place = crate::node::test_node::Place::new("diag-gc");
        let node = place.node().await;
        let sweeps = |enabled: bool| {
            let retention = NodeRetentionSettings { enabled: Some(enabled), harness_max_mb: Some(1), ..Default::default() };
            node.shared.set_settings(pill_proto::wire::Settings { retention, ..Default::default() });
        };
        sweeps(true);
        // A session written just now, past the cap: kept, and said why.
        let session = place.data().join("homes/claude-code/.claude/projects/-work/11111111-1111-4111-8111-111111111111.jsonl");
        std::fs::create_dir_all(session.parent().unwrap()).unwrap();
        std::fs::write(&session, vec![b'x'; 3 * MIB as usize]).unwrap();

        run_gc(&node, true).await.unwrap();
        assert_eq!(look_now(&node).retention, None, "a dry run is no sweep");
        run_gc(&node, false).await.unwrap();
        let swept = look_now(&node).retention.expect("the hub's cleanup is said");
        assert_eq!(swept.over_cap_bytes, 2 * MIB, "{swept:?}");
        assert_eq!(swept.over_cap.len(), 1, "{swept:?}");
        let over = &swept.over_cap[0];
        assert_eq!((over.harness.as_str(), over.total_bytes, over.over_bytes), ("claude-code", 3 * MIB, 2 * MIB));
        assert_eq!((over.resumable_bytes, over.placed_bytes, over.recent_bytes, over.left_bytes), (0, 0, 3 * MIB, 0));

        // The socket's, once the store fits again. (Its path is short: a
        // Mac's temporary folder leaves little room for a socket's.)
        std::fs::remove_file(&session).unwrap();
        let socket = std::env::temp_dir().join(format!("pn-{}.sock", std::process::id()));
        let (host, live) = (Arc::new(NodeHost(node.clone())), node.clone());
        let serving = tokio::spawn(serve_gc(bind_gc_socket(&socket).unwrap(), host, Arc::new(move || live_config(&live))));
        let ask = |dry_run: bool| {
            let socket = socket.clone();
            async move { tokio::task::spawn_blocking(move || ask_running_node(&socket, dry_run)).await.unwrap().unwrap() }
        };
        ask(true).await;
        assert_eq!(look_now(&node).retention.as_ref(), Some(&swept), "a dry run leaves the last sweep's");
        ask(false).await;
        let by_socket = look_now(&node).retention.expect("the socket's cleanup is said");
        assert_eq!((by_socket.over_cap_bytes, by_socket.over_cap.len()), (0, 0), "{by_socket:?}");
        assert!(by_socket.at >= swept.at);

        sweeps(false);
        assert_eq!(look_now(&node).retention, None, "turned off");
        // Past the cap again, and by another size: this sweep is told from
        // the two before it.
        std::fs::write(&session, vec![b'x'; 4 * MIB as usize]).unwrap();
        run_gc(&node, false).await.unwrap();
        assert_eq!(look_now(&node).retention, None, "nor one that ends while it is off");
        sweeps(true);
        let last = look_now(&node).retention.expect("turned on again: the last one is said");
        assert_eq!(last.over_cap_bytes, 3 * MIB, "the one that ended while it was off: {last:?}");
        assert!(last.at >= by_socket.at);
        serving.abort();
        let _ = std::fs::remove_file(&socket);
    }
}
