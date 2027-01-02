//! `pill-watchdog`: runs the hub, and swaps it for a new release without a
//! moment where its clients' address goes dark.
//!
//! - It binds the clients' address itself and hands the socket to the hub
//!   (`PILL_HUB_CLIENTS_FD`). Whenever no hub is healthy behind it, between
//!   one hub stopping and the next answering, it answers that address
//!   itself: a small page that says the hub is restarting and reloads by
//!   itself when it is back (`/healthz` 503 until then, with the phase, how
//!   many times in a row the hub crashed before it was healthy, and how the
//!   last run ended).
//! - It gives the hub a pipe (`PILL_HUB_STATUS_FD`) the hub says its phase
//!   on: `booting`, `migrating_schema` (step k of n, and ticks as SQLite
//!   works), `binding`, `healthy`, then a beat a second. The watchdog has
//!   no deadline for a start: a hub that keeps saying it is advancing is
//!   given all the time it needs. It is stopped only when it says nothing
//!   for the stall window (`PILL_WATCHDOG_STALL_MS`, 2 minutes), exits
//!   before it is healthy, or keeps failing `/healthz` at the end of its
//!   probation (for 10 s more, or as long as the probation if shorter).
//!   A hub that crashes `PILL_WATCHDOG_MAX_CRASHES` (5) times in a row
//!   without ever being healthy makes the watchdog give up (exit 3), but
//!   only a build never seen healthy: one that was healthy in this run, or
//!   whose version `upgrade/healthy.json` names (known good; when its
//!   self-check does not answer, as on a box too busy, the same file as the
//!   one `healthy.json` names, by size, inode and time), is started
//!   again for as long as it takes, the wait between starts doubling (500
//!   ms after the first stop, 250 ms doubled once per stop in a row) up to
//!   `PILL_WATCHDOG_MAX_BACKOFF_MS` (60 s), and the clients' address held
//!   all the while. `PILL_WATCHDOG_MAX_CRASHES=0` never gives
//!   up. A SIGHUP cuts the wait short and starts the count again. Another
//!   `pill-hub` put in place between two starts with no SIGHUP (a deploy
//!   into a crash loop) is taken as after a reload: its own self-check says
//!   its version, it is known good only if that build is, it goes on
//!   probation if it is another version, and its count starts again.
//! - The hub may name the part of a phase it is in (`part`, as `booting`
//!   `clients`) and say more (`detail`); `/healthz` while holding says them,
//!   how long the hub has been in that part, the part and the reason the
//!   last run ended in, and when the next start is.
//! - The hub asks for a swap by writing `<data>/upgrade/request.json` (the
//!   new release unpacked and self-checked beside it) and exiting 76. The
//!   watchdog then copies every database of the hub's folder, `keys.db`
//!   included, to `<data>/backups/pre-<version>/` (copy-on-write clones
//!   where the disk makes them; else the warm copy the hub made while it
//!   was still up, patched where it moved since, and plain copies of the
//!   rest: see `snapshot_for_swap`), writes what it is about
//!   to move (`<data>/upgrade/swap.json`, so a stop half way is undone on
//!   the next start), puts each new binary in place keeping the old one as
//!   `<bin>.prev` (and the release's `app/`, `harnesses/`, `plugins/` where
//!   the hub reads them, and on macOS the node's `PillNode.app` where the
//!   request names it: [`NODE_APP`]), and starts the new hub on probation.
//!   If it does not come up, the old binaries and the copied databases are put back
//!   (the failed run's databases kept in `<data>/backups/failed-…`) and the
//!   old hub started again; a stop half way through that is rolled back
//!   again at the next start (`pending.json` says `rolling_back` before
//!   anything moves), never taken for the new hub still on probation.
//!   Where that went wrong, the copied databases are kept until an update
//!   goes through (`snapshots` in `last.json`).
//!   What happened is written to `<data>/upgrade/last.json` for the hub to
//!   report, always with `from` and `to`; a swap that is through says how
//!   long each phase took (`timings`: `stop_ms`, `snapshot_ms`, `start_ms`,
//!   `ready_ms`, `offline_ms`, `snapshot_method`, `copied_bytes`,
//!   `reused_bytes`), said on stderr too once the new hub is healthy.
//! - The hub's gateway runs on across hub restarts and is not restarted
//!   here: a swap or a rollback moves `pill-gateway` like any program. A
//!   hub that carries `pill-hub`'s `gateway::keep` replacing (any from the
//!   release that brought it on) looks, at its start, at which program file
//!   the running gateway runs:
//!   - the `pill-gateway` on disk, or a file that holds the same bytes (a
//!     release that put the same build in place again): taken as it is;
//!   - another (the update's new build, or after a rollback the old one put
//!     back): replaced by one started from the file on disk, but only once
//!     the hub is through its own probation (`pending.json` gone, or its
//!     `stage` `gateway`; at most 10 minutes), so a hub that is rolled back
//!     finds its gateway untouched. A gateway that drains is asked to and
//!     stops once nothing is under way (at most 2 minutes, then it is cut);
//!     one from before draining is stopped at once, what was under way cut;
//!   - one it cannot tell: taken as it is.
//!
//!   Such a hub says on `/healthz` where that replacement is
//!   (`gateway_upgrade`: `none`, `waiting`, `draining`, `starting`, `ready`
//!   or `degraded`). A probation is then in two stages. The hub's own: it
//!   has been healthy for the probation and `/healthz` says so (one that
//!   fails then is asked again for up to 10 s, or as long as the probation
//!   if shorter, or until it does not answer three times in a row). If the
//!   gateway has nothing to replace (`none`, `ready`, or a hub that does
//!   not say), the update is through, as before. If it has, `pending.json`
//!   moves to `stage` `gateway` (the hub's sign to replace it, the update
//!   still able to be rolled back), and the update is through only once
//!   the new gateway says hello on the hub's link (`ready`) and stays so
//!   for `PILL_WATCHDOG_GATEWAY_SETTLE_MS` (3 s). A hub that stops being
//!   healthy (a SIGHUP sent to it straight drains it) is not judged: it
//!   exits 75 for a reload as in the hub's stage. It is rolled
//!   back, binaries and databases, when the hub says the new gateway is in
//!   trouble (`degraded`), the hub stops, `/healthz` fails for 10 s on end
//!   (a shorter stall is no failed update) or does not answer three times
//!   in a row, or the old gateway takes longer than
//!   `PILL_WATCHDOG_GATEWAY_DRAIN_MS` (190 s) to make way or the new one
//!   longer than `PILL_WATCHDOG_GATEWAY_START_MS` (60 s) to say hello; a
//!   new gateway already started is stopped then, so the old hub starts its
//!   own old one, and one that takes no SIGTERM is killed. Every start on probation (after a reload, or a watchdog
//!   started again) begins with the hub's stage again, `pending.json`
//!   keeping that the gateway's was entered, or a new gateway started
//!   before it was (`gateway_entered`): the hub
//!   then watches a gateway it finds on the new program, or starts fresh,
//!   until it says hello, and a rollback stops it. A new gateway started so
//!   early that the watchdog never heard of it is known to the next hub by
//!   the hub's own note of it (`gateway.program`).
//!
//!   One that listens elsewhere than the hub now has it listen is stopped
//!   and started again at once, on probation or not.
//!
//!   A rollback to a hub from before this takes whatever gateway runs as it
//!   is; with the probation wait, that is the old one it left.
//! - The last version seen healthy is kept in `<data>/upgrade/healthy.json`,
//!   with the size, inode and time of its `pill-hub` (`file`; a
//!   `healthy.json` without it, from an older watchdog, is read as before).
//!   A `pill-hub` of another version put in place by someone else (the
//!   desktop app updating itself) is run on probation too, after a
//!   snapshot; if it does not come up the databases are put back and the
//!   watchdog exits 4, for whoever put it there to put the old one back.
//! - Started with `--parent-pid`, it stops as on SIGTERM when that process
//!   goes away, and stops the hub's gateway too once the hub has stopped.
//! - SIGHUP is a reload: the watchdog keeps running (and with it the
//!   service and its gateway), passes SIGHUP to a healthy hub once, which
//!   drains and exits 75, and starts the `pill-hub` now on disk at once,
//!   with the version it says. pill-hub handles SIGHUP from before it
//!   starts; builds older than that say `healthy` before they handle it,
//!   and would die of one before, so the hub gets it only once it has been
//!   healthy for `PILL_WATCHDOG_RELOAD_SETTLE_MS` (500), and the reload has
//!   waited `PILL_WATCHDOG_RELOAD_GRACE_MS` (250) with the hub still healthy
//!   (a SIGHUP sent to the whole group reaches the hub itself, and a second
//!   one would cut its drain short). A drain that
//!   outlasts `PILL_WATCHDOG_STOP_GRACE_MS` (60 s) is killed. A hub
//!   waiting out its crash backoff is started at once instead. A reload is
//!   not a crash, and a hub on probation that reloads runs on probation
//!   again. A reload into another version than the last one seen healthy
//!   runs it on probation after a snapshot, as at a start; if it does not
//!   come up, the databases are put back and the watchdog holds the
//!   clients' address with no hub (its gateway up) until the next SIGHUP
//!   or a stop, rather than exit 4 into a service manager that would start
//!   it again on the same build. That build is written down
//!   (`<data>/upgrade/held.json`): a watchdog started again while the same
//!   `pill-hub` is still on disk holds too, until a reload. A SIGHUP the
//!   watchdog was started ignoring (`nohup`) stays ignored.
//! - Only the newest 3 `backups/pre-*` and the newest 3 `backups/failed-*`
//!   are kept, and fewer while their disk has no room for two more copies
//!   of the databases (what a swap and its rollback write where the disk
//!   makes no clones): the oldest go first, down to the newest of each and
//!   those a probation or a rollback still needs. Old ones are deleted once
//!   a swap or a rollback is through, and as the watchdog starts with none
//!   under way (the hub's warm snapshots left behind first); ahead of a copy
//!   only where it would not fit otherwise (the hub's own ahead of a swap:
//!   [`make_room_for_warm`]). The hub and the watchdog delete there one at a
//!   time (`backups/.prune.lock`); the hub waits for its turn no longer than
//!   [`PRUNE_WAIT`].
//! - A release replaces `pill-watchdog` too: once the hub it came with is
//!   through its probation, the watchdog runs the new one in its own place,
//!   the same process, with the clients' address, the lock and the running
//!   hub kept (`reexec`; Unix only, and not under `--parent-pid`). One that
//!   does not answer `--self-check` within `PILL_WATCHDOG_SELF_CHECK_MS`
//!   (10 s) is never run. One put in place later is looked for every
//!   `PILL_WATCHDOG_RECHECK_MS` (60 s), and waits while the `pill-hub` in
//!   place is not the one that runs (a release whose reload is still to be
//!   asked). The hub that runs keeps what the
//!   watchdog that started it told it (`PILL_WATCHDOG_FEATURES`) until its
//!   next start.
//! - It holds `<data>/watchdog.lock` while it runs, so a second one for the
//!   same folder refuses to start, and says where it is in
//!   `<data>/watchdog.json`.

use std::fs;
#[cfg(windows)]
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
#[cfg(unix)]
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

#[cfg(windows)]
mod windows;
mod private;
#[cfg(unix)]
mod reexec;

#[cfg(unix)]
pub use reexec::self_check_answer;
#[cfg(unix)]
use reexec::{spawn_quiet, Hub};

/// The hub running: this program started it, as no other runs in its place
/// on Windows.
#[cfg(windows)]
type Hub = Child;

/// What `pill-watchdog --self-check` says. No program takes over from
/// another on Windows.
#[cfg(windows)]
pub fn self_check_answer() -> Value {
    json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })
}

#[cfg(windows)]
use std::thread::spawn as spawn_quiet;

pub use private::{make_dir as make_private_dir, make_new_dir as make_new_private_dir, refresh_key_backups, rewrite_key_backups, KEYS_DB};

/// The hub's program in the install folder: `pill-hub`, `pill-hub.exe` on
/// Windows.
pub fn hub_file_name() -> String {
    format!("pill-hub{}", std::env::consts::EXE_SUFFIX)
}

/// SIGHUP and SIGKILL, as a hub's end says them ([`Ended::Exited`]). A
/// process on Windows ends with no signal: nothing there is either.
#[cfg(unix)]
const SIG_HUP: i32 = libc::SIGHUP;
#[cfg(unix)]
const SIG_KILL: i32 = libc::SIGKILL;
#[cfg(not(unix))]
const SIG_HUP: i32 = 1;
#[cfg(not(unix))]
const SIG_KILL: i32 = 9;

/// The signal a process ended of, where processes end of signals.
fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// What tells one file from another, and one state of it from another,
/// read on its descriptor or by its name: its device (Windows: volume
/// serial number) and inode (file index), its names, length, whether it is
/// a regular file (on Windows: no folder, no reparse point), and when it
/// was last written and changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileInfo {
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(crate) nlink: u64,
    pub(crate) len: u64,
    pub(crate) is_file: bool,
    pub(crate) mtime: (i64, i64),
    pub(crate) ctime: (i64, i64),
}

#[cfg(unix)]
impl FileInfo {
    fn of_meta(meta: &fs::Metadata) -> FileInfo {
        use std::os::unix::fs::MetadataExt;
        FileInfo {
            dev: meta.dev(),
            ino: meta.ino(),
            nlink: meta.nlink(),
            len: meta.len(),
            is_file: meta.file_type().is_file(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

/// [`FileInfo`] of a file opened already (`fstat`).
fn info_of_file(file: &fs::File) -> std::io::Result<FileInfo> {
    #[cfg(unix)]
    {
        file.metadata().map(|meta| FileInfo::of_meta(&meta))
    }
    #[cfg(windows)]
    {
        windows::info_of_file(file)
    }
}

/// [`FileInfo`] of what `path` names: a link followed when `follow`
/// (`stat`), else the link itself (`lstat`).
fn info_of_path(path: &Path, follow: bool) -> std::io::Result<FileInfo> {
    #[cfg(unix)]
    {
        let meta = if follow { fs::metadata(path) } else { fs::symlink_metadata(path) };
        meta.map(|meta| FileInfo::of_meta(&meta))
    }
    #[cfg(windows)]
    {
        windows::info_of_path(path, follow)
    }
}

/// Reads into `buf` from `at` (`pread`; on Windows the handle's offset is
/// moved, nothing else).
fn read_at(file: &fs::File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_at(file, buf, at)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::FileExt::seek_read(file, buf, at)
    }
}

/// Writes all of `buf` at `at` (`pwrite`).
#[cfg(unix)]
fn write_all_at(file: &fs::File, buf: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, at)
}

/// Writes all of `buf` at `at` (`WriteFile` at an offset).
#[cfg(windows)]
fn write_all_at(file: &fs::File, mut buf: &[u8], mut at: u64) -> std::io::Result<()> {
    {
        while !buf.is_empty() {
            match std::os::windows::fs::FileExt::seek_write(file, buf, at) {
                Ok(0) => return Err(std::io::Error::from(std::io::ErrorKind::WriteZero)),
                Ok(n) => {
                    buf = &buf[n..];
                    at += n as u64;
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

/// Whether a rename failed only because it was across disks (`EXDEV`;
/// Windows' `ERROR_NOT_SAME_DEVICE`).
fn cross_device(err: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(libc::EXDEV)
    }
    #[cfg(windows)]
    {
        err.raw_os_error() == Some(windows::ERROR_NOT_SAME_DEVICE)
    }
}

/// The exit of a hub that asks to be swapped.
pub const EXIT_SWAP: i32 = 76;
/// The exit of a hub that drained for a restart.
pub const EXIT_RESTART: i32 = 75;
/// The watchdog's exit when the hub crashed `PILL_WATCHDOG_MAX_CRASHES`
/// times in a row and its build was never seen healthy. Never for a known
/// good build (the same `pill-hub` file healthy in this run, or the version
/// `upgrade/healthy.json` names, or, when its self-check does not answer,
/// the file it names), and never with `PILL_WATCHDOG_MAX_CRASHES=0`: those
/// are started again for as long as it takes, up to
/// `PILL_WATCHDOG_MAX_BACKOFF_MS` apart.
pub const EXIT_GAVE_UP: i32 = 3;
/// The watchdog's exit when a hub put in place by someone else did not
/// come up, and its databases were put back.
pub const EXIT_ROLLED_BACK: i32 = 4;
pub const DEFAULT_STALL_MS: u64 = 120_000;
pub const DEFAULT_PROBATION_MS: u64 = 20_000;
pub const DEFAULT_MAX_CRASHES: u32 = 5;
/// How long a new `pill-watchdog` put in place is given to answer its
/// self-check, before it is taken up (`PILL_WATCHDOG_SELF_CHECK_MS`).
pub const DEFAULT_SELF_CHECK_MS: u64 = 10_000;
/// How often a new `pill-watchdog` is looked for while the hub runs on
/// (`PILL_WATCHDOG_RECHECK_MS`): one `stat` each time.
pub const DEFAULT_RECHECK_MS: u64 = 60_000;
/// The wait before a hub that stopped is started again, doubled once for
/// each stop in a row ([`backoff`]): 500 ms after the first stop, 1 s after
/// the second, up to [`Options::max_backoff`].
pub const BASE_BACKOFF_MS: u64 = 250;
/// The longest wait between starts of a hub that keeps stopping
/// (`PILL_WATCHDOG_MAX_BACKOFF_MS`), kept within
/// [`MIN_MAX_BACKOFF_MS`]..=[`MAX_MAX_BACKOFF_MS`].
pub const DEFAULT_MAX_BACKOFF_MS: u64 = 60_000;
pub const MIN_MAX_BACKOFF_MS: u64 = 1_000;
pub const MAX_MAX_BACKOFF_MS: u64 = 300_000;
/// The hub's gateway's files under its folder, as `pill-hub` names them
/// (`gateway::PID_FILE`, `SETUP_FILE`, `PROGRAM_FILE`).
const GATEWAY_PID_FILE: &str = "gateway.pid";
const GATEWAY_SETUP_FILE: &str = "gateway.json";
const GATEWAY_PROGRAM_FILE: &str = "gateway.program";

/// Whether `pid` runs and is the gateway started with the setup at `setup`
/// (its command names it), as `pill-hub` tells its own gateway. On
/// Windows, whether it runs `pill-gateway.exe` (its command is not read).
#[cfg(windows)]
fn is_gateway(pid: i32, setup: &Path) -> bool {
    windows::is_gateway(pid, setup)
}

/// Whether a process's command line names `setup` (Windows' paths: any
/// letter case).
#[cfg_attr(not(windows), allow(dead_code))]
fn command_names(command: &str, setup: &str) -> bool {
    !setup.is_empty() && command.to_lowercase().contains(&setup.to_lowercase())
}

/// Whether `pid` runs and is the gateway started with the setup at `setup`
/// (its command names it), as `pill-hub` tells its own gateway.
#[cfg(unix)]
fn is_gateway(pid: i32, setup: &Path) -> bool {
    // SAFETY: signal 0 sends nothing; it asks only whether it is there.
    if pid <= 0 || unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    let wanted = setup.to_string_lossy();
    if Path::new("/proc/self/cmdline").exists() {
        return fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|command| String::from_utf8_lossy(&command).split('\0').any(|word| word == wanted));
    }
    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "command="])
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(&*wanted))
}

/// Stops the hub's gateway with `hub`'s own `gateway stop` (whatever the
/// release on disk does: SIGTERM, a wait, never a kill), then kills the
/// one that ran before it if it is still there and still the gateway: a
/// wedged replacement left on its ports would keep the gateway the old
/// hub starts from ever listening. Its files are let go of when they
/// still name it.
pub fn stop_gateway_at(hub: &Path, data: &Path) {
    let read_pid = || fs::read_to_string(data.join(GATEWAY_PID_FILE)).ok().and_then(|text| text.trim().parse::<i32>().ok());
    let before = read_pid();
    let stopped = Command::new(hub).args(["gateway", "stop"]).env("PILL_HUB_DATA", data).stdin(Stdio::null()).stdout(Stdio::null()).status();
    if let Err(err) = stopped {
        eprintln!("pill-watchdog: the gateway: {err}");
    }
    let Some(pid) = before else { return };
    let setup = data.join(GATEWAY_SETUP_FILE);
    if !is_gateway(pid, &setup) {
        return;
    }
    eprintln!("pill-watchdog: the gateway (process {pid}) did not stop; killing it");
    // SAFETY: a process just seen to be the hub's gateway.
    #[cfg(unix)]
    unsafe {
        libc::kill(pid, libc::SIGKILL);
    }
    // Its program's name read again on the handle that kills it.
    #[cfg(windows)]
    windows::kill_gateway(pid, &setup);
    let until = Instant::now() + Duration::from_secs(2);
    while is_gateway(pid, &setup) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(25));
    }
    if is_gateway(pid, &setup) {
        eprintln!("pill-watchdog: the gateway (process {pid}) is still there after it was killed");
        return;
    }
    if read_pid() == Some(pid) {
        let _ = fs::remove_file(data.join(GATEWAY_PID_FILE));
    }
    let record = data.join(GATEWAY_PROGRAM_FILE);
    let names_it = fs::read(&record).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).is_some_and(|r| r["pid"] == pid);
    if names_it {
        let _ = fs::remove_file(record);
    }
}

/// How long a hub stopping, or draining for a reload, may take before it
/// is killed. It bounds reload drains too, so it must stay above pill-hub's
/// own drain budget: `PILL_HUB_DRAIN_MS` (10 s) plus
/// `PILL_HUB_DRAIN_GRACE_MS` (2 s) plus the tail of `Hub::stop`.
pub const DEFAULT_STOP_GRACE_MS: u64 = 60_000;
/// How many `backups/pre-*` snapshots are kept: the newest, and always the
/// one a probation names, and any `last.json` still does
/// ([`rollback_last`]).
pub const KEEP_SNAPSHOTS: usize = 3;
/// How many `backups/failed-*` folders are kept (what a failed run left,
/// put aside by a rollback): the newest, and always one a rollback under
/// way names, or the last one finished.
pub const KEEP_FAILED: usize = 3;
/// How many more copies of the hub's databases the backups' disk is to have
/// room for: the snapshot the next swap makes, and the one its rollback
/// copies back. With less free, fewer than [`KEEP_SNAPSHOTS`] and
/// [`KEEP_FAILED`] are kept ([`make_room`]).
pub const ROOM_COPIES: u64 = 2;
/// How long a hub is healthy before it is passed a reload's SIGHUP. pill-hub
/// handles SIGHUP from before it starts; the settle stays for older builds,
/// which say `healthy` and only then install their handler.
pub const DEFAULT_RELOAD_SETTLE_MS: u64 = 500;
/// How long a reload waits, with the hub still healthy, before the hub is
/// passed SIGHUP: one sent to the whole group has reached it already.
pub const DEFAULT_RELOAD_GRACE_MS: u64 = 250;
/// How long the gateway's stage of a probation waits for the gateway the
/// update replaces to make way (`waiting`, `draining`): above pill-hub's
/// own drain budget (`gateway::DRAIN_MOST`, 120 s) with the stop and kill
/// after it and the hub's look at it, so a busy gateway that drains
/// slowly is never taken for a failed update.
pub const DEFAULT_GATEWAY_DRAIN_MS: u64 = 190_000;
/// How long it waits, from when the new gateway is started (`starting`),
/// for it to say hello on the hub's link (`ready`). Above pill-hub's own
/// wait for that hello (30 s), so a gateway that never says it is said by
/// the hub to be in trouble first.
pub const DEFAULT_GATEWAY_START_MS: u64 = 60_000;
/// How long the new gateway must be said `ready` without a break before
/// the gateway's stage is through: one that says hello and then falls over
/// at once (on its first request, say) is caught here.
pub const DEFAULT_GATEWAY_SETTLE_MS: u64 = 3_000;
/// How often the gateway's stage asks `/healthz`, and the end of the hub's
/// own while it fails.
const GATEWAY_POLL: Duration = Duration::from_millis(250);
/// `/healthz` not answering this many times in a row fails either stage of a
/// probation: one a busy box drops is not.
const GATEWAY_UNANSWERED: u32 = 3;
/// How long a hub whose `/healthz` gave no answer is given to be seen to have
/// exited: a process that dies closes its sockets a moment before it can be
/// waited for.
const EXIT_SEEN: Duration = Duration::from_millis(100);
/// How long `/healthz` may fail (not 200, or not `ok`) without a break
/// during the gateway's stage before it fails the stage. A hub whose runner
/// is just past its stall limit says 503 for a poll or two and moves again:
/// a rollback for that costs the restore of every database. The end of the
/// hub's own stage waits as long, or its probation if shorter ([`HubProbe`]).
pub const GATEWAY_UNHEALTHY_GRACE: Duration = Duration::from_secs(10);

/// The programs a swap puts in the install folder. Anything else in a
/// release's folder (`LICENSE`, `README.md`) is left out.
pub const BINARIES: &[&str] = &["pill", "pill-hub", "pill-node", "pill-gateway", "pill-watchdog", "pill-dictation-worker", "pill-shim", "pill-sendblue", "pill-linq", "pill-zoho-cliq", "pill-dropbox-sign", "pill-quickbooks", "pill-printenv", "pill-photon", "pill-whatsapp", "pill-telegram", "pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph"];
/// The folders a release carries beside its programs. The app and the
/// plugins go where `PILL_HUB_APP` and `PILL_HUB_PLUGINS` say, when set
/// ([`OVERRIDES`]), else where the hub would look for them first
/// ([`default_place`]); else to `../share/pill/`, where `install.sh` puts
/// them. `cua` is Cua Driver (`cua-driver`, its licence
/// and notices), bundled for computer use: a folder of Pill's own, swapped
/// and rolled back whole with the rest, never a program on `PATH` beside a
/// person's own `cua-driver`.
pub const SHARED: &[&str] = &["app", "harnesses", "plugins", "cua"];
/// The node's app (macOS): what the hub runs its machine's node from, where
/// `install.sh` put one (`../share/pill/PillNode.app`). Never swapped
/// because a release holds it, only where the request names the one
/// installed (`node_app`): the hub checked its signature, and stopped the
/// node that ran from it. A swap that leaves that node running names none.
///
/// It is moved whole, one rename, and never deleted from under a node that
/// may still run in it: macOS looks up what a process may do by the app on
/// disk it runs from, and a process whose app is gone is granted nothing.
/// So the old one stays at `<app>.prev`, and a rollback moves the failed one
/// to `<app>.failed`, each until the next swap of it ([`set_aside`]).
pub const NODE_APP: &str = "PillNode.app";
/// The node's program in [`NODE_APP`].
pub const NODE_APP_PROGRAM: &str = "Contents/MacOS/pill-node";

/// A holding page: its title, what it says under it, and whether it is the
/// one for phase `rolled_back`. It reloads itself once the hub is back, or
/// when `/healthz` moves into or out of `rolled_back`, for the other page.
macro_rules! holding_page {
    ($title:literal, $line:literal, $held:literal) => {
        concat!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">",
            "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">",
            "<meta name=\"color-scheme\" content=\"light dark\"><title>", $title, "</title><style>",
            ":root{--bg:#fbfaf8;--fg:#191714;--mute:#77716a}",
            "@media(prefers-color-scheme:dark){:root{--bg:#0e0d0c;--fg:#f4f2ef;--mute:#a59f97}}",
            "html,body{height:100%;margin:0}body{display:grid;place-items:center;background:var(--bg);color:var(--fg);",
            "font:500 17px/1.4 system-ui,-apple-system,sans-serif}main{text-align:center;padding:24px}",
            "h1{font-size:20px;margin:14px 0 0}p{margin:6px 0 0;min-height:1.4em;color:var(--mute);font-size:14px}",
            "i{display:inline-block;width:9px;height:9px;border-radius:50%;background:currentColor;animation:b 1.2s ease-in-out infinite}",
            "@keyframes b{50%{opacity:.2}}@media(prefers-reduced-motion:reduce){i{animation:none}}",
            "</style></head><body><main><i aria-hidden=\"true\"></i><h1>", $title, "</h1><p id=\"s\" role=\"status\">", $line, "</p></main>",
            "<script>(function t(){fetch('/healthz',{cache:'no-store'}).then(function(r){if(r.ok){location.reload();return}",
            "return r.json().then(function(j){if((j.phase==='rolled_back')!==", $held, "){location.reload();return}",
            "if(!", $held, ")document.getElementById('s').textContent=j.phase==='migrating_schema'&&j.total?",
            "'Updating its data, step '+j.step+' of '+j.total:''})}).catch(function(){}).then(function(){setTimeout(t,1000)})})()",
            "</script></body></html>"
        )
    };
}

/// The page the clients' address answers while no hub does. Under 2 KB,
/// light and dark, and it reloads by itself once the hub is back.
pub const HOLDING_PAGE: &str = holding_page!("Hub is restarting…", "", "false");

/// The page while the watchdog holds after a reload's build did not come
/// up (phase `rolled_back`): no hub runs until the next reload or deploy.
pub const ROLLED_BACK_PAGE: &str = holding_page!("Update rolled back", "Waiting for a redeploy.", "true");

/// Unix milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The longest `detail` kept from what the hub says, in characters: the
/// holding `/healthz` says it to any origin.
pub const DETAIL_MAX_CHARS: usize = 256;

/// What the hub last said on its pipe.
#[derive(Clone, Debug)]
pub struct Said {
    pub phase: String,
    /// The part of the phase it is in (`booting` `clients`), when it says.
    pub part: Option<String>,
    /// More it said about where it is, when it does.
    pub detail: Option<String>,
    pub step: Option<u64>,
    pub total: Option<u64>,
    pub last: Instant,
    /// When it moved into this phase and part: beats and ticks in the same
    /// one leave it.
    pub phase_since: Instant,
    pub lines: u64,
    pub healthy_since: Option<Instant>,
    /// It said `healthy` at least once this run.
    pub ever_healthy: bool,
    /// When it first said `updating` this run: it is stopping for a swap.
    pub updating_since: Option<Instant>,
}

impl Default for Said {
    fn default() -> Said {
        let now = Instant::now();
        Said { phase: "starting".into(), part: None, detail: None, step: None, total: None, last: now, phase_since: now, lines: 0, healthy_since: None, ever_healthy: false, updating_since: None }
    }
}

impl Said {
    /// Takes one line the hub said, at `now`. Any line is a sign of life.
    /// One with a `phase` moves to it: its `part` when it names one; the
    /// part before when it is a beat or a tick (`kind`) of the same phase
    /// that names none; else none. `detail` is kept while the phase and
    /// part stay, unless a line says another.
    pub fn hear(&mut self, value: &Value, now: Instant) {
        self.last = now;
        self.lines += 1;
        let Some(phase) = value["phase"].as_str() else { return };
        if phase == "healthy" && self.healthy_since.is_none() {
            self.healthy_since = Some(now);
            self.ever_healthy = true;
        }
        if phase != "healthy" {
            self.healthy_since = None;
        }
        if phase == "updating" && self.updating_since.is_none() {
            self.updating_since = Some(now);
        }
        let again = matches!(value["kind"].as_str(), Some("beat" | "tick")) && phase == self.phase;
        // An empty part names none: never `booting:`.
        let part = match value["part"].as_str().filter(|part| !part.is_empty()) {
            Some(part) => Some(part.to_owned()),
            None if again => self.part.clone(),
            None => None,
        };
        let moved = phase != self.phase || part != self.part;
        if moved {
            self.phase_since = now;
            self.detail = None;
        }
        if let Some(detail) = value["detail"].as_str() {
            // `/healthz` says it to anyone while holding: kept short.
            self.detail = Some(detail.chars().take(DETAIL_MAX_CHARS).collect());
        }
        self.phase = phase.to_owned();
        self.part = part;
        self.step = value["step"].as_u64();
        self.total = value["total"].as_u64();
    }

    /// The phase with its part: `booting:clients`, or `binding`.
    pub fn phase_part(&self) -> String {
        match &self.part {
            Some(part) => format!("{}:{part}", self.phase),
            None => self.phase.clone(),
        }
    }
}

/// How long what a hub said right before it ended is waited for, once it
/// has: only while something it started still holds its pipe open, since the
/// pipe ends with the hub otherwise. Not at all when the watchdog is told to
/// stop.
const LAST_LINES: Duration = Duration::from_millis(100);
/// The most read of the pipe once that wait is over: what a pipe holds, so
/// one that never stops writing on it is not listened to for ever.
#[cfg(unix)]
const PIPE_HOLDS: usize = 64 * 1024;

/// The hub's status pipe, as [`Watchdog::spawn`] hands it on: its read end.
#[cfg(windows)]
type StatusPipe = fs::File;
/// The hub's status pipe, as [`Watchdog::spawn`] hands it on: its read end,
/// and the pipe its reader is woken with. That one is made before the hub is
/// started, so no hub runs that cannot be listened to.
#[cfg(unix)]
struct StatusPipe {
    read: fs::File,
    woken: std::io::PipeReader,
    wake: Wake,
}

#[cfg(unix)]
impl StatusPipe {
    fn new(read: fs::File, (woken, wake): (std::io::PipeReader, std::io::PipeWriter)) -> StatusPipe {
        StatusPipe { read, woken, wake: Wake(wake) }
    }
}

/// Wakes the status pipe's reader once dropped. By a byte, not only the
/// pipe's end: a program started just as the pipe was made may hold a copy
/// of this end (macOS makes no pipe closed on exec from the start).
#[cfg(unix)]
struct Wake(std::io::PipeWriter);

#[cfg(unix)]
impl Drop for Wake {
    fn drop(&mut self) {
        let _ = self.0.write_all(&[0]);
    }
}

/// Hears what the hub says on its pipe, on a thread of its own. The hub's
/// end is no sure end of the pipe: what it started may have inherited the
/// write end and live on, so [`StatusReader::finish`] never waits for that.
struct StatusReader {
    /// Answers the pipe once it is done with it.
    #[cfg(unix)]
    thread: std::thread::JoinHandle<fs::File>,
    #[cfg(windows)]
    thread: std::thread::JoinHandle<()>,
    /// Set once the hub has ended: until when its last lines are waited for.
    #[cfg(unix)]
    until: Arc<OnceLock<Instant>>,
    /// Dropped once `until` is set: the reader sleeps until the hub says
    /// something, or this.
    #[cfg(unix)]
    wake: Wake,
    #[cfg(windows)]
    said: Arc<Mutex<Said>>,
    /// Set, with `said` held, once the reader was left behind: what it reads
    /// after is of a run that is over.
    #[cfg(windows)]
    left: Arc<OnceLock<()>>,
    /// Hung up as the thread ends.
    #[cfg(windows)]
    ended: std::sync::mpsc::Receiver<()>,
}

impl StatusReader {
    #[cfg(unix)]
    fn start(pipe: StatusPipe, said: Arc<Mutex<Said>>) -> StatusReader {
        let StatusPipe { read, woken, wake } = pipe;
        let until = Arc::<OnceLock<Instant>>::default();
        let told = until.clone();
        let thread = spawn_quiet(move || {
            read_lines(read, Some(woken), &told, |line| {
                let Ok(value) = serde_json::from_slice::<Value>(line) else { return };
                said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hear(&value, Instant::now());
            })
        });
        StatusReader { thread, until, wake }
    }

    /// A read of the pipe cannot be given up on Windows as it can on Unix.
    #[cfg(windows)]
    fn start(pipe: StatusPipe, said: Arc<Mutex<Said>>) -> StatusReader {
        let left = Arc::<OnceLock<()>>::default();
        let (ends, ended) = std::sync::mpsc::channel::<()>();
        let (heard, gone) = (said.clone(), left.clone());
        let thread = std::thread::spawn(move || {
            let _ends = ends;
            for line in BufReader::new(pipe).lines() {
                let Ok(line) = line else { break };
                let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
                let mut heard = heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if gone.get().is_some() {
                    break;
                }
                heard.hear(&value, Instant::now());
            }
        });
        StatusReader { thread, said, left, ended }
    }

    /// Once the hub has ended: its last lines are heard, and the pipe let go
    /// ([`LAST_LINES`] at most, whoever else still holds it).
    #[cfg(unix)]
    fn finish(self) {
        let _ = self.until.set(Instant::now() + if stopping() { Duration::ZERO } else { LAST_LINES });
        drop(self.wake);
        let _ = self.thread.join();
    }

    /// Stops listening to a hub that runs on, once what is on the pipe by now
    /// is heard, and answers the pipe. The hub writes a line whole, so none
    /// is cut in two.
    #[cfg(unix)]
    fn pause(self) -> fs::File {
        let _ = self.until.set(Instant::now());
        drop(self.wake);
        self.thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    /// Once the hub has ended: its last lines are heard ([`LAST_LINES`] at
    /// most). While something else still holds the pipe, its reader is left
    /// behind, and nothing it reads counts any more.
    #[cfg(windows)]
    fn finish(self) {
        let wait = if stopping() { Duration::ZERO } else { LAST_LINES };
        if self.ended.recv_timeout(wait) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let _said = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = self.left.set(());
            return;
        }
        let _ = self.thread.join();
    }
}

/// Reads `pipe` line by line into `hear` until every write end is closed,
/// or, once its writer has ended, `until` has come or the watchdog is told to
/// stop: what is on the pipe already is still read then, and nothing more is
/// waited for. The writer has ended once `woken` says so ([`Wake`]), or
/// already with none; with no `until` set by then, nothing is waited for.
/// Answers the pipe.
#[cfg(unix)]
fn read_lines<P: Read + AsRawFd>(mut pipe: P, mut woken: Option<std::io::PipeReader>, until: &OnceLock<Instant>, mut hear: impl FnMut(&[u8])) -> P {
    let mut line = Vec::new();
    let mut read = [0u8; 4096];
    let mut left = PIPE_HOLDS;
    loop {
        let now = Instant::now();
        let wait = match &woken {
            Some(_) => None,
            None if stopping() => Some(Duration::ZERO),
            None => Some(until.get().map_or(Duration::ZERO, |until| until.saturating_duration_since(now))),
        };
        let over = wait == Some(Duration::ZERO);
        // Rounded up: a wait under a millisecond is no busy loop.
        let wait_ms = wait.map_or(-1, |wait| wait.as_micros().div_ceil(1000).try_into().unwrap_or(libc::c_int::MAX));
        // With no `woken`, the second one is -1, which poll passes over.
        let mut fds = [pipe.as_raw_fd(), woken.as_ref().map_or(-1, |woken| woken.as_raw_fd())].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // SAFETY: two descriptors, open here, for the length of the call.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait_ms) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if fds[1].revents != 0 {
            woken = None;
        }
        if fds[0].revents == 0 {
            if over {
                break;
            }
            continue;
        }
        if left == 0 {
            break;
        }
        let some = match pipe.read(&mut read) {
            Ok(0) => break,
            Ok(some) => some,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if over {
            left = left.saturating_sub(some);
        }
        for part in read[..some].split_inclusive(|byte| *byte == b'\n') {
            line.extend_from_slice(part);
            if line.ends_with(b"\n") {
                hear(&line);
                line.clear();
            }
        }
    }
    // A last line with no end to it.
    if !line.is_empty() {
        hear(&line);
    }
    pipe
}

/// Whether a hub that said `said` last has said nothing for longer than
/// `stall` at `now`: it is then killed as stalled. Awake time only (the
/// [`Instant`]s of [`Said::hear`]): a machine asleep stalls no hub.
pub fn stalled(said: &Said, now: Instant, stall: Duration) -> bool {
    now.saturating_duration_since(said.last) > stall
}

/// Whether a hub that said `said` has been healthy, without a break, for
/// the whole `probation` at `now`: its own stage of the probation is then
/// through, once `/healthz` agrees. Awake time only, as [`stalled`]: a
/// sleep counts toward neither.
pub fn through_probation(said: &Said, now: Instant, probation: Duration) -> bool {
    said.healthy_since.is_some_and(|since| now.saturating_duration_since(since) >= probation)
}

/// The hub's crashes in a row before it was healthy, and how its last run
/// ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crashes {
    pub count: u32,
    pub last_exit: Option<String>,
    /// Where the last run was when it ended (`booting:clients`).
    pub last_phase: Option<String>,
    /// Why the last run ended, in words ([`Ended::why`]).
    pub last_error: Option<String>,
    /// When the next start is (Unix ms), while the watchdog waits for it.
    pub next_retry_at: Option<i64>,
    /// The hub running is a build seen healthy: the watchdog never gives
    /// up on it.
    pub known_good: bool,
}

/// The wait before starting a hub again after `crashes` stops in a row:
/// [`BASE_BACKOFF_MS`] doubled `crashes` times, never above `max`.
pub fn backoff(crashes: u32, max: Duration) -> Duration {
    // 250 ms << 40 is far above any cap; the shift never overflows.
    let ms = BASE_BACKOFF_MS.saturating_mul(1u64 << crashes.min(40));
    Duration::from_millis(ms).min(max)
}

/// How the watchdog runs.
#[derive(Clone, Debug)]
pub struct Options {
    pub data: PathBuf,
    /// The folder of the hub's binaries.
    pub install: PathBuf,
    /// The clients' address the watchdog holds (`127.0.0.1:7420`).
    pub clients: String,
    pub stall: Duration,
    pub probation: Duration,
    /// Crashes in a row, before the hub was ever healthy, after which the
    /// watchdog gives up; 0 never does. A known good build is never given
    /// up on.
    pub max_crashes: u32,
    /// The longest wait between starts of a hub that keeps stopping.
    pub max_backoff: Duration,
    /// How long a hub stopping, or draining for a reload, may take. Above
    /// pill-hub's drain budget (see [`DEFAULT_STOP_GRACE_MS`]), or a slow
    /// but healthy drain is killed.
    pub stop_grace: Duration,
    /// How long a hub is healthy before it is passed a reload.
    pub reload_settle: Duration,
    /// How long a reload waits with the hub still healthy before it is
    /// passed on.
    pub reload_grace: Duration,
    /// How long the gateway's stage of a probation waits for the gateway
    /// the update replaces to make way ([`DEFAULT_GATEWAY_DRAIN_MS`]).
    pub gateway_drain: Duration,
    /// How long it waits for the new gateway to say hello once it is
    /// started ([`DEFAULT_GATEWAY_START_MS`]).
    pub gateway_start: Duration,
    /// How long the new gateway must stay `ready` before the update is
    /// through ([`DEFAULT_GATEWAY_SETTLE_MS`]; 0 passes on the first).
    pub gateway_settle: Duration,
    /// How long a new `pill-watchdog` put in place may take to say it can
    /// take over ([`DEFAULT_SELF_CHECK_MS`]).
    pub self_check: Duration,
    /// How often one put in place is looked for while the hub runs on
    /// ([`DEFAULT_RECHECK_MS`]).
    pub recheck: Duration,
    /// The process that started the watchdog (the desktop app): when it
    /// goes away, the watchdog stops the hub and its gateway.
    pub parent: Option<i32>,
    /// More arguments for `pill-hub run`.
    pub hub_args: Vec<String>,
}

impl Options {
    pub fn from_env(data: PathBuf, clients: String) -> Options {
        Options::from_vars(data, clients, |name| std::env::var(name).ok())
    }

    /// [`Options::from_env`], with the variables read through `var`.
    pub fn from_vars(data: PathBuf, clients: String, var: impl Fn(&str) -> Option<String>) -> Options {
        let ms = |name: &str, default: u64| var(name).and_then(|v| v.trim().parse().ok()).unwrap_or(default);
        let install = var("PILL_WATCHDOG_INSTALL")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)))
            .unwrap_or_else(|| PathBuf::from("."));
        Options {
            data,
            install,
            clients,
            stall: Duration::from_millis(ms("PILL_WATCHDOG_STALL_MS", DEFAULT_STALL_MS)),
            probation: Duration::from_millis(ms("PILL_WATCHDOG_PROBATION_MS", DEFAULT_PROBATION_MS)),
            max_crashes: ms("PILL_WATCHDOG_MAX_CRASHES", DEFAULT_MAX_CRASHES as u64).min(u32::MAX as u64) as u32,
            max_backoff: Duration::from_millis(ms("PILL_WATCHDOG_MAX_BACKOFF_MS", DEFAULT_MAX_BACKOFF_MS).clamp(MIN_MAX_BACKOFF_MS, MAX_MAX_BACKOFF_MS)),
            stop_grace: Duration::from_millis(ms("PILL_WATCHDOG_STOP_GRACE_MS", DEFAULT_STOP_GRACE_MS)),
            reload_settle: Duration::from_millis(ms("PILL_WATCHDOG_RELOAD_SETTLE_MS", DEFAULT_RELOAD_SETTLE_MS)),
            reload_grace: Duration::from_millis(ms("PILL_WATCHDOG_RELOAD_GRACE_MS", DEFAULT_RELOAD_GRACE_MS)),
            gateway_drain: Duration::from_millis(ms("PILL_WATCHDOG_GATEWAY_DRAIN_MS", DEFAULT_GATEWAY_DRAIN_MS)),
            gateway_start: Duration::from_millis(ms("PILL_WATCHDOG_GATEWAY_START_MS", DEFAULT_GATEWAY_START_MS)),
            gateway_settle: Duration::from_millis(ms("PILL_WATCHDOG_GATEWAY_SETTLE_MS", DEFAULT_GATEWAY_SETTLE_MS)),
            self_check: Duration::from_millis(ms("PILL_WATCHDOG_SELF_CHECK_MS", DEFAULT_SELF_CHECK_MS)),
            recheck: Duration::from_millis(ms("PILL_WATCHDOG_RECHECK_MS", DEFAULT_RECHECK_MS)),
            parent: None,
            hub_args: Vec::new(),
        }
    }
}

/// A swap on probation: what to put back if the new hub does not come up.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    pub from: String,
    pub to: String,
    /// The names put in place, each with its old one at `<name>.prev`.
    /// Relative to the install folder (`../share/pill/app` for the app),
    /// or absolute where `PILL_HUB_APP` or `PILL_HUB_PLUGINS` named the
    /// folder (`<install>.join` of one is itself, so either reads back).
    pub swapped: Vec<String>,
    /// Names that are new in this release (no `.prev`).
    #[serde(default)]
    pub added: Vec<String>,
    pub snapshot: PathBuf,
    pub at: i64,
    /// A hub of a new version put in place by someone else (the desktop
    /// app's own update): there are no old binaries to put back.
    #[serde(default)]
    pub bundled: bool,
    /// A probation a reload started (not a start): if it fails, the
    /// watchdog holds until the next reload instead of exiting 4.
    #[serde(default)]
    pub reloaded: bool,
    /// Which stage of the probation it is in: the hub's own, or, once the
    /// hub is through, its gateway's replacement ([`Stage`]). A
    /// `pending.json` from before the stages, or with one this watchdog
    /// does not know, is the hub's.
    #[serde(default, deserialize_with = "stage_or_hub")]
    pub stage: Stage,
    /// The gateway's stage was entered, or the hub said in its own that it
    /// had started a new gateway already, in this run of the hub or one
    /// before a reload or a restart of the watchdog: a gateway from the
    /// new program may be running, and a rollback stops it. Kept when the
    /// stage goes back to the hub's.
    #[serde(default)]
    pub gateway_entered: bool,
    /// The rollback under way, and why: written before anything is put
    /// back. A stop in its middle (the old binaries back, the databases
    /// moved aside and not all copied back) rolls back again at the next
    /// start, rather than run the old build on probation as the new one on
    /// what the failed run left, or on no databases at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_back: Option<String>,
    /// That rollback's own name, random, written with `rolling_back` and
    /// echoed in the `last.json` it ends with: what tells the next start a
    /// rollback was finished ([`rollback_said`]), never a clock,
    /// which may have gone back since an earlier rollback of the same two
    /// versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback_id: Option<String>,
    /// Every folder the rollback moved the databases aside to, oldest
    /// first, each written down before anything is moved to it
    /// ([`failed_folder`]): a rollback resumed after a stop in the middle of
    /// its move moves the rest (and what it had copied back) to a folder of
    /// its own, so the failed run's databases may be split over several.
    /// `last.json` lists them all (`kept_folders`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<PathBuf>,
}

/// The marker a rollback writes to `pending.json` before it puts anything
/// back ([`Pending::rolling_back`]): why (a resumed one keeps its own), its
/// name (kept; one missing or empty, as only a hand-edited file has, is
/// given `new_id()`), and `folder`, where this run of it moves the
/// databases aside, after the folders an earlier run of it used.
pub fn rollback_marker(pending: &Pending, why: &str, folder: &Path, new_id: impl FnOnce() -> String) -> Pending {
    let id = pending.rollback_id.clone().filter(|id| !id.is_empty()).unwrap_or_else(new_id);
    let mut kept = pending.kept.clone();
    // Listed once: a stop before the folder was made, then a resume on the
    // same stamp, names the same one again.
    if !kept.iter().any(|dir| dir == folder) {
        kept.push(folder.to_path_buf());
    }
    Pending { rolling_back: Some(pending.rolling_back.clone().unwrap_or_else(|| why.to_owned())), rollback_id: Some(id), kept, ..pending.clone() }
}

/// The folders of `marked` (a [`rollback_marker`]) that were made, oldest
/// first: a stop before one was leaves it named and nothing moved to it. The
/// hub takes one it is told of and cannot find for one taken away since.
fn folders_made(marked: &Pending) -> Vec<&PathBuf> {
    marked.kept.iter().filter(|dir| dir.is_dir()).collect()
}

/// The `last.json` a rollback ends with, for `marked` (its
/// [`rollback_marker`]): rolled back, why, what went wrong (`problems`),
/// its name (`rollback_id`), and where the failed run's databases are:
/// `kept_folders`, each folder of the marker that was made, oldest first,
/// and `kept`, the first of them (where the move began). One that went wrong
/// also names the snapshot it put back (`snapshots`): it may be the only
/// whole copy of the databases from before the update, so it is never
/// deleted while `last.json` names it ([`backups_in`]).
pub fn rollback_last(marked: &Pending, why: &str, problems: &[String], at: i64) -> Value {
    let kept = folders_made(marked);
    let mut last = json!({ "result": "rolled_back", "from": marked.from, "to": marked.to, "reason": why, "problems": problems, "kept": kept.first(), "kept_folders": kept, "rollback_id": marked.rollback_id, "at": at });
    if !problems.is_empty() {
        last["snapshots"] = json!([marked.snapshot]);
    }
    last
}

/// The reason of a swap the watchdog was stopped in the middle of.
const SWAP_INTERRUPTED: &str = "the watchdog stopped in the middle of the swap";

/// How the reason of a swap that was not made begins; what follows may be an
/// OS error or a path.
const SWAP_NOT_MADE: &str = "the swap was not made: ";

/// Every reason a rollback is made for ([`Ended::why`], and a swap cut
/// short) in the watchdog's own fixed words, but for a `/healthz` body:
/// `{n}` a number, `{w}` a code word ([`fits`]).
const ROLLBACK_REASONS: &[&str] = &[
    SWAP_INTERRUPTED,
    "it exited ({n})",
    "it exited ({n}) before it was healthy",
    "it exited ({n}) during the gateway's probation",
    "it was killed (signal {n}) before it was healthy",
    "it was killed (signal {n}) during the gateway's probation",
    "it said nothing for too long while {w}",
    "it said nothing for too long while {w}:{w}",
    "/healthz said nothing",
    "/healthz said nothing {n} times in a row while the gateway was {w}",
    "/healthz said failures on and off for longer than {n} s once the gateway was ready",
    "/healthz said gateway_upgrade starting for longer than {n} s: the new pill-gateway did not say hello on the hub's link",
    "/healthz said gateway_upgrade {w} for longer than {n} s: the gateway the update replaces did not make way",
    "/healthz said gateway_upgrade degraded: the new pill-gateway did not come up (it never said hello on the hub's link, or kept exiting)",
];

/// What may follow a `/healthz` body in a reason: nothing (the hub's own
/// stage), or where the gateway's was (the first, from a watchdog that
/// waited out no failure).
const ROLLBACK_BODY_ENDS: &[&str] = &["", " while the gateway was {w}", " for {n} s while the gateway was {w}"];

/// The words and the numbers of a `/healthz` body a rollback's reason is
/// said with.
const ROLLBACK_BODY_SAYS: &[&str] = &["status", "phase", "part", "gateway_upgrade", "runner", "runner_lag_ms", "runner_rev_lag"];

/// A code word (`migrating_schema`): short, and never a path, a name or a
/// sentence.
fn is_code_word(word: &str) -> bool {
    (1..=40).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether `text` is `template` with a number for each `{n}` (no longer than
/// an `i64` is written) and a code word for each `{w}`, and nothing else.
fn fits(template: &str, text: &str) -> bool {
    let Some(at) = template.find('{') else { return template == text };
    let (Some(rest), after) = (text.strip_prefix(&template[..at]), &template[at + 3..]) else { return false };
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).unwrap_or(rest.len());
    let (hole, rest) = rest.split_at(end);
    let filled = if template[at..].starts_with("{n}") { hole.len() <= 20 && hole.parse::<i64>().is_ok() } else { is_code_word(hole) };
    filled && fits(after, rest)
}

/// Why `last` (a `last.json`) says an update was rolled back, fit to be
/// shown: the watchdog's own words, a `/healthz` body cut to its state words
/// and numbers, and of a swap that was not made only that. One reader beside
/// the writer ([`Ended::why`]), and of the reason alone, so one an older
/// watchdog wrote reads too. None for any other result, and for a reason in words that are not the watchdog's (an
/// OS error, a path), which stays in the log.
pub fn rollback_detail(last: &Value) -> Option<String> {
    let reason = last["reason"].as_str().filter(|_| last["result"] == "rolled_back")?;
    if ROLLBACK_REASONS.iter().any(|template| fits(template, reason)) {
        return Some(reason.to_owned());
    }
    if reason.starts_with(SWAP_NOT_MADE) {
        return Some("the swap could not be made".to_owned());
    }
    let body = reason.strip_prefix("/healthz said ").filter(|said| said.starts_with('{'))?;
    let mut values = serde_json::Deserializer::from_str(body).into_iter::<Value>();
    let health = values.next()?.ok()?;
    let end = &body[values.byte_offset()..];
    if !ROLLBACK_BODY_ENDS.iter().any(|template| fits(template, end)) {
        return None;
    }
    let says: Vec<String> = ROLLBACK_BODY_SAYS
        .iter()
        .filter_map(|key| match &health[*key] {
            Value::String(word) if is_code_word(word) => Some(format!("{key} {word}")),
            Value::Number(number) if number.is_u64() => Some(format!("{key} {number}")),
            _ => None,
        })
        .collect();
    (!says.is_empty()).then(|| format!("/healthz said {}{end}", says.join(", ")))
}

/// What `<data>/upgrade/last.json` says: null where there is none, and an
/// error, naming the file, where one is there that cannot be read.
pub fn last_said(data: &Path) -> Result<Value, String> {
    said_in(data, "last.json")
}

/// What a rollback did not put back, as `last.json` says it until an update
/// goes through ([`rollback_left`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RollbackLeft {
    /// What went wrong in the rollback `last.json` is of, with its paths and
    /// OS errors: for the log. None where it was an earlier one that did.
    pub problems: Vec<String>,
    /// The snapshots kept for it: each maybe the only whole copy of the
    /// databases from before an update. None from a watchdog that named none.
    pub snapshots: Vec<PathBuf>,
}

/// What `last` (a `last.json`) says a rollback did not put back, by its
/// `problems`, by the `snapshots` still needed, or by its `unclean`
/// ([`unclean`]), both of which the words of a later update that was not made
/// say on ([`rollback_last`]). None where all was, or an update has gone
/// through since.
pub fn rollback_left(last: &Value) -> Option<RollbackLeft> {
    if last["result"] == "done" {
        return None;
    }
    let problems: Vec<String> = last["problems"].as_array().into_iter().flatten().filter_map(|said| said.as_str().map(str::to_owned)).collect();
    let snapshots = folders_in(&last["snapshots"]);
    (unclean(last) || !problems.is_empty() || !snapshots.is_empty()).then_some(RollbackLeft { problems, snapshots })
}

/// Whether `last` (a `last.json`) is of a rollback that went wrong and names
/// no snapshot for it (a swap cut short whose binaries did not all go back),
/// or says one before it was (`unclean`). With no snapshot to be named on,
/// that is all a later `last.json` can tell it by.
fn unclean(last: &Value) -> bool {
    last["unclean"] == true || (last["problems"].as_array().is_some_and(|problems| !problems.is_empty()) && folders_in(&last["snapshots"]).is_empty())
}

impl RollbackLeft {
    /// Whether the rollback `last.json` is of failed at the databases, not
    /// at something beside them alone (its marker, the binaries).
    pub fn databases_failed(&self) -> bool {
        self.problems.iter().any(|said| said.starts_with(DATABASES_PROBLEM))
    }

    /// The [`snapshots`](Self::snapshots) still on the disk, each where it
    /// is, then those that are not there any more (moved or deleted by hand).
    /// `last.json` names them by whole paths, so one not at its own is looked
    /// for by its name in the `backups` of `data`, the hub's folder: that may
    /// have been moved, and a prune keeps them by name ([`backups_in`]). One
    /// that cannot be looked at may still be there, so it is among the first.
    pub fn kept_and_gone(&self, data: &Path) -> (Vec<PathBuf>, Vec<&Path>) {
        let (mut kept, mut gone) = (Vec::new(), Vec::new());
        for dir in &self.snapshots {
            let places: Vec<PathBuf> = std::iter::once(dir.clone()).chain(dir.file_name().map(|name| data.join("backups").join(name))).collect();
            let there = places.iter().find(|place| place.exists()).or_else(|| places.iter().find(|place| place.try_exists().is_err()));
            match there {
                Some(place) => kept.push(place.clone()),
                None => gone.push(dir.as_path()),
            }
        }
        (kept, gone)
    }

    /// It in a line fit to be shown: fixed words, and each snapshot still
    /// there ([`kept_and_gone`](Self::kept_and_gone), of the hub's folder
    /// `data`) by its name in `backups` alone. Never a problem's own words,
    /// which hold paths and OS errors.
    pub fn detail(&self, data: &Path) -> String {
        let what = if self.databases_failed() {
            LEFT_DATABASES
        } else if self.problems.is_empty() {
            LEFT_EARLIER
        } else {
            LEFT_BESIDE
        };
        let plain = |name: &&str| name.starts_with("pre-") && name.len() <= 80 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b));
        let (kept, _) = self.kept_and_gone(data);
        let kept: Vec<String> = kept.iter().filter_map(|dir| dir.file_name()?.to_str()).filter(plain).take(3).map(|name| format!("backups/{name}")).collect();
        if kept.is_empty() {
            return what.to_owned();
        }
        format!("{what}; the databases from before the update are kept in {}", kept.join(", "))
    }
}

/// How each [`RollbackLeft::detail`] begins. The hub's saved rollout books
/// hold these words, and [`why_of`] cuts them off again: should one change,
/// its old words must stay in the list there, or a book saved before shows
/// them as part of why the update was rolled back.
const LEFT_DATABASES: &str = "not every database was put back";
const LEFT_EARLIER: &str = "an earlier rollback did not finish cleanly";
const LEFT_BESIDE: &str = "the rollback did not finish cleanly";

/// Why an update was rolled back, then what `last` (a `last.json`) says a
/// rollback left in the hub's folder `data`, each where there is one to show.
pub fn why_and_left(why: Option<String>, last: &Value, data: &Path) -> Option<String> {
    let said: Vec<String> = why.into_iter().chain(rollback_left(last).map(|left| left.detail(data))).collect();
    (!said.is_empty()).then(|| said.join("; "))
}

/// The why alone of what [`why_and_left`] said: what was left then may not
/// be now. None where it gave none. No [`rollback_detail`] holds the words
/// what was left begins with.
pub fn why_of(said: &str) -> Option<&str> {
    let lefts = [LEFT_DATABASES, LEFT_EARLIER, LEFT_BESIDE];
    if lefts.iter().any(|left| said.starts_with(left)) {
        return None;
    }
    Some(lefts.iter().filter_map(|left| said.find(&format!("; {left}"))).min().map_or(said, |end| &said[..end]))
}

/// How a rollback's problem with the databases begins; what follows is an OS
/// error.
const DATABASES_PROBLEM: &str = "the databases: ";

/// The binaries' own, of [`unswap`]'s error: they did not all go back.
fn binaries_problem(err: &std::io::Error) -> String {
    format!("the binaries: {err}")
}

/// A swap the hub asked for that was not made, as `last.json` says it.
struct NotMade {
    /// `refused` where nothing had moved, `rolled_back` where it may have.
    result: &'static str,
    reason: String,
    /// Why what had moved did not all go back; none where it did.
    problems: Vec<String>,
}

impl NotMade {
    fn refused(reason: String) -> Self {
        Self { result: "refused", reason, problems: Vec::new() }
    }

    /// One undone, `not_back` why not all of it was.
    fn undone(reason: String, not_back: Option<&std::io::Error>) -> Self {
        Self { result: "rolled_back", reason, problems: not_back.map(binaries_problem).into_iter().collect() }
    }
}

impl From<SwapError> for NotMade {
    fn from(err: SwapError) -> Self {
        Self::undone(format!("the swap: {}", err.why), err.not_back.as_ref())
    }
}

/// What a rollback answers ([`Watchdog::roll_back_on`]).
struct RolledBack {
    /// What went wrong, as `last.json` says it; none where all went back.
    problems: Vec<String>,
    /// The prune it leaves running, if any.
    prune: Option<std::thread::JoinHandle<()>>,
}

/// The log's line of a swap to `to` cut short and undone at the next start,
/// with the `problems` that had.
fn swap_cut_short(to: &str, problems: &[String]) -> String {
    let left = if problems.is_empty() { "the old binaries are back".to_owned() } else { format!("the old binaries did not all go back: {}", problems.join("; ")) };
    format!("it stopped in the middle of the swap to {to}; {left}")
}

/// The log's line of a build `to` rolled back with none to start in its
/// place: whether its databases went back, by the `problems` that had.
fn did_not_come_up(to: &str, problems: &[String]) -> String {
    match problems.iter().find_map(|problem| problem.strip_prefix(DATABASES_PROBLEM)) {
        Some(err) => format!("{to} did not come up; {LEFT_DATABASES}: {err}"),
        None => format!("{to} did not come up; databases put back"),
    }
}

/// Where a restore of the databases is said to the hub
/// (`<data>/upgrade/restored.json`, [`restored_marker`]): the hub reads it
/// as it starts and names it in node welcomes while it is recent (within
/// `HUB_RESTORE_RECENT_MS`, a day), so a node that finds
/// the hub holds less of a thread than it acknowledged knows whether a
/// restore is why. Only a restore writes it, and the next writes it again,
/// naming those before it too ([`restored_marker`]): never a database file,
/// so no restore puts an older one back.
pub fn restored_path(data: &Path) -> PathBuf {
    upgrade_dir(data).join("restored.json")
}

/// What [`restored_path`] says of `marked`'s restore (its
/// [`rollback_marker`]), done at `at`: its name (`rollback_id`), the two
/// versions, when (`at`), when the copy put back was made (`copy_at`,
/// the swap's `pending.at`: the snapshot is made just before it), and where
/// the failed run's databases are (`kept_folders`, as [`rollback_last`] says
/// them: `last.json` names the last rollback's alone). `before`
/// is what the file said until now: its restore, and those it named, are
/// kept as `earlier`, the oldest first and at most
/// [`EARLIER_RESTORES_MOST`], so one the hub never started whole after is
/// not lost to the next. A rollback resumed is never named as its own
/// earlier one.
pub fn restored_marker(marked: &Pending, at: i64, before: Option<&Value>) -> Value {
    let mut said = json!({ "rollback_id": marked.rollback_id, "from": marked.from, "to": marked.to, "at": at, "copy_at": marked.at, "kept_folders": folders_made(marked) });
    let mut earlier: Vec<Value> = before.and_then(|before| before["earlier"].as_array().cloned()).unwrap_or_default();
    earlier.extend(before.cloned().map(|mut last| {
        if let Some(last) = last.as_object_mut() {
            last.remove("earlier");
        }
        last
    }));
    earlier.retain(|one| parse_restored(one).is_some_and(|one| Some(&one.rollback_id) != marked.rollback_id.as_ref()));
    earlier.drain(..earlier.len().saturating_sub(EARLIER_RESTORES_MOST));
    if !earlier.is_empty() {
        said["earlier"] = Value::Array(earlier);
    }
    said
}

/// How many restores before the last [`restored_marker`] names. More than
/// there are databases kept of: [`KEEP_FAILED`] failed runs' folders, and the
/// last rollback's, are all a prune leaves, and fewer on a disk short of room
/// ([`make_room`]). Not held for these: nothing here says which of them the
/// hub has put right, which is nearly always all of them, and each is a whole
/// copy of its databases. The hub still goes far past the revisions of one
/// whose folders are gone, and has its sandbox jobs put right by its own
/// notes: a name and two times are worth keeping without the databases.
pub const EARLIER_RESTORES_MOST: usize = 8;

/// A restore as [`restored_marker`] says it, read back (the hub's, as it
/// starts): one reader beside the one writer, so the two never drift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    /// The rollback's name (`rollback_id`), never empty.
    pub rollback_id: String,
    /// When the databases were put back (ms since the epoch); 0 when not said.
    pub at: i64,
    /// When the copy put back was made (ms since the epoch); 0 when not said.
    pub copy_at: i64,
    /// The folders the failed run's databases were moved to, oldest first;
    /// none when not said (a watchdog from before it was).
    pub kept_folders: Vec<PathBuf>,
}

/// What [`restored_marker`] wrote, read back: None for one that names no
/// rollback.
pub fn parse_restored(said: &Value) -> Option<Restored> {
    let rollback_id = said["rollback_id"].as_str().map(str::trim).filter(|id| !id.is_empty())?.to_owned();
    let kept_folders = said["kept_folders"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
    Some(Restored { rollback_id, at: said["at"].as_i64().unwrap_or(0), copy_at: said["copy_at"].as_i64().unwrap_or(0), kept_folders })
}

/// Every restore [`restored_marker`] named, the oldest first and the one it
/// was written for last: none where that names no rollback.
pub fn parse_restores(said: &Value) -> Vec<Restored> {
    let Some(last) = parse_restored(said) else { return Vec::new() };
    let earlier = said["earlier"].as_array().into_iter().flatten().filter_map(parse_restored).filter(|one| one.rollback_id != last.rollback_id);
    earlier.chain([last.clone()]).collect()
}

/// Whether `last` (`last.json`) already says `pending`'s rollback is done,
/// and done whole: rolled back, the same `from` and `to`, naming this very
/// rollback (`rollback_id`, never empty; one from an earlier rollback of
/// the same two versions never passes, whatever the clocks said), with no
/// problems (a restore that failed is tried again: the old hub has not
/// run).
pub fn rollback_said(pending: &Pending, last: &Value) -> bool {
    let Some(id) = pending.rollback_id.as_deref().filter(|id| !id.is_empty()) else { return false };
    last["result"] == "rolled_back"
        && last["from"] == pending.from.as_str()
        && last["to"] == pending.to.as_str()
        && last["rollback_id"].as_str() == Some(id)
        && last["problems"].as_array().is_some_and(|problems| problems.is_empty())
}

/// A name no other rollback has: two std hashes, seeded at random per
/// call, of the process, the time and the release.
fn new_rollback_id(to: &str) -> String {
    use std::hash::BuildHasher;
    let seed = (std::process::id(), now_ms(), to);
    let (a, b) = (std::collections::hash_map::RandomState::new().hash_one(seed), std::collections::hash_map::RandomState::new().hash_one(seed));
    format!("{a:016x}{b:016x}")
}

/// The stage of a probation, as `pending.json` says it (`stage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// The new hub's own: the gateway the update replaces is left as it
    /// is, so a rollback finds it untouched.
    #[default]
    Hub,
    /// The hub is through; the gateway is replaced, and the update rolled
    /// back if the new one does not come up.
    Gateway,
}

/// Any value at all reads: only `"gateway"` is the gateway's stage, so a
/// `stage` of a shape this watchdog does not know never loses what a
/// rollback would put back.
fn stage_or_hub<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Stage, D::Error> {
    let said: Option<Value> = serde::Deserialize::deserialize(from)?;
    Ok(if said.as_ref().and_then(Value::as_str) == Some("gateway") { Stage::Gateway } else { Stage::Hub })
}

/// What a hub's `/healthz` says of replacing its gateway after an update
/// (`gateway_upgrade`), as the probation reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatewayUpgrade {
    /// Nothing to wait for: `none`, `ready`, nothing said (a hub from
    /// before it said), or a word this watchdog does not know.
    Settled,
    /// The gateway the update replaces is left as it is for the hub's
    /// probation, or being looked at.
    Waiting,
    /// It is making way.
    Draining,
    /// The new one is started and has not said hello yet.
    Starting,
    /// The new one is in trouble: it never said hello, or keeps exiting.
    Degraded,
}

impl GatewayUpgrade {
    pub fn of(health: &Value) -> GatewayUpgrade {
        match health["gateway_upgrade"].as_str() {
            Some("waiting") => GatewayUpgrade::Waiting,
            Some("draining") => GatewayUpgrade::Draining,
            Some("starting") => GatewayUpgrade::Starting,
            Some("degraded") => GatewayUpgrade::Degraded,
            _ => GatewayUpgrade::Settled,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            GatewayUpgrade::Settled => "ready",
            GatewayUpgrade::Waiting => "waiting",
            GatewayUpgrade::Draining => "draining",
            GatewayUpgrade::Starting => "starting",
            GatewayUpgrade::Degraded => "degraded",
        }
    }
}

/// Why the gateway's stage failed when the hub says the new gateway is in
/// trouble.
fn degraded_said() -> String {
    "gateway_upgrade degraded: the new pill-gateway did not come up (it never said hello on the hub's link, or kept exiting)".into()
}

/// The end of the hub's own stage of a probation: `/healthz` asked once the
/// hub has been healthy for all of it ([`through_probation`]), and again
/// while it fails. The first healthy answer ends it. Judged by the
/// [`Instant`]s it is given, as [`GatewayProbe`].
pub struct HubProbe {
    /// How long `/healthz` may fail: [`GATEWAY_UNHEALTHY_GRACE`], never
    /// longer than the probation itself.
    grace: Duration,
    /// Since when it has failed, or not answered.
    failing_since: Option<Instant>,
    unanswered: u32,
    next: Instant,
}

impl HubProbe {
    /// Begun at `now`, for a hub through its whole `probation`.
    pub fn new_at(probation: Duration, now: Instant) -> HubProbe {
        HubProbe { grace: GATEWAY_UNHEALTHY_GRACE.min(probation), failing_since: None, unanswered: 0, next: now }
    }

    /// Takes what `/healthz` said (none: it did not answer) at `now`:
    /// `Some(Ok)` with where the gateway's replacement is once the hub is
    /// healthy, or at once when that is `degraded`, healthy or not;
    /// `Some(Err)` with what it said once it has failed for the whole grace,
    /// or not answered [`GATEWAY_UNANSWERED`] times in a row; None while it
    /// is asked again. What failed is said with no more words than before
    /// there was a grace: the hub that reads it ([`rollback_detail`]) is the
    /// older one put back.
    pub fn hear(&mut self, health: Option<&Value>, now: Instant) -> Option<Result<GatewayUpgrade, String>> {
        if let Some(h) = health {
            self.unanswered = 0;
            let gateway = GatewayUpgrade::of(h);
            if h["status"] == 200 && h["ok"] == true || gateway == GatewayUpgrade::Degraded {
                return Some(Ok(gateway));
            }
        } else {
            self.unanswered += 1;
        }
        let failing = now.saturating_duration_since(*self.failing_since.get_or_insert(now));
        (failing >= self.grace || self.unanswered >= GATEWAY_UNANSWERED).then(|| Err(health.map_or_else(|| "nothing".into(), Value::to_string)))
    }
}

/// The waits of the gateway's stage ([`Options`]).
#[derive(Clone, Copy, Debug)]
pub struct GatewayBudgets {
    pub drain: Duration,
    pub start: Duration,
    pub settle: Duration,
}

impl GatewayBudgets {
    pub fn of(options: &Options) -> GatewayBudgets {
        GatewayBudgets { drain: options.gateway_drain, start: options.gateway_start, settle: options.gateway_settle }
    }
}

/// The gateway's stage of a probation, under way. Every wait it judges is
/// of the [`Instant`]s it is given: the time the machine was awake
/// (`CLOCK_MONOTONIC` on Linux, `CLOCK_UPTIME_RAW` on macOS), so a sleep or
/// a suspend in its middle is counted as neither the gateway's health nor
/// its failure.
pub struct GatewayProbe {
    since: Instant,
    /// When the new gateway was first said to be started.
    starting: Option<Instant>,
    /// Since when it has been said `ready` without a break.
    ready_since: Option<Instant>,
    /// When it was first said `ready` since it was last said anything else,
    /// failures between or not.
    first_ready: Option<Instant>,
    /// Since when `/healthz` has failed without a healthy answer between.
    unhealthy_since: Option<Instant>,
    last: GatewayUpgrade,
    next: Instant,
    unanswered: u32,
}

impl GatewayProbe {
    fn new(said: GatewayUpgrade) -> GatewayProbe {
        GatewayProbe::new_at(said, Instant::now())
    }

    /// The stage begun at `now`, the gateway said `said`.
    pub fn new_at(said: GatewayUpgrade, now: Instant) -> GatewayProbe {
        GatewayProbe { since: now, starting: (said == GatewayUpgrade::Starting).then_some(now), ready_since: None, first_ready: None, unhealthy_since: None, last: said, next: now + GATEWAY_POLL, unanswered: 0 }
    }

    /// Takes what `/healthz` said (none: it did not answer) at `now`:
    /// `Some(Ok)` when the gateway is through (`ready` for the whole
    /// settle), `Some(Err)` with why when the stage failed, None while it
    /// goes on. An answer that is not healthy fails it only once they have
    /// gone on for [`GATEWAY_UNHEALTHY_GRACE`]; one that says the gateway is
    /// `degraded` does at once, healthy or not.
    pub fn hear(&mut self, health: Option<Value>, now: Instant, budgets: GatewayBudgets) -> Option<Result<(), String>> {
        let GatewayBudgets { drain, start, settle } = budgets;
        match health {
            None => {
                self.unanswered += 1;
                if self.unanswered >= GATEWAY_UNANSWERED {
                    return Some(Err(format!("nothing {} times in a row while the gateway was {}", self.unanswered, self.last.word())));
                }
            }
            Some(h) => {
                self.unanswered = 0;
                let healthy = h["status"] == 200 && h["ok"] == true;
                // One that fails and names no stage says nothing of it,
                // rather than that it is ready.
                if healthy || h["gateway_upgrade"].is_string() {
                    self.last = GatewayUpgrade::of(&h);
                }
                match self.last {
                    GatewayUpgrade::Degraded => return Some(Err(degraded_said())),
                    GatewayUpgrade::Settled => {
                        self.first_ready.get_or_insert(now);
                    }
                    GatewayUpgrade::Starting => {
                        // Ready, then started again: it fell over. The start's
                        // budget, from the first start, bounds how often.
                        self.ready_since = None;
                        self.first_ready = None;
                        self.starting.get_or_insert(now);
                    }
                    GatewayUpgrade::Waiting | GatewayUpgrade::Draining => {
                        self.ready_since = None;
                        self.first_ready = None;
                    }
                }
                if healthy {
                    self.unhealthy_since = None;
                    if self.last == GatewayUpgrade::Settled && now.saturating_duration_since(*self.ready_since.get_or_insert(now)) >= settle {
                        return Some(Ok(()));
                    }
                } else {
                    // Not `ready` without a break: the settle begins again.
                    self.ready_since = None;
                    let failing = now.saturating_duration_since(*self.unhealthy_since.get_or_insert(now));
                    if failing >= GATEWAY_UNHEALTHY_GRACE {
                        return Some(Err(format!("{h} for {} s while the gateway was {}", failing.as_secs(), self.last.word())));
                    }
                }
            }
        }
        if self.last == GatewayUpgrade::Settled {
            // Ready, not yet for long enough: neither budget runs out while
            // it is. A hub that keeps failing in between, never for the
            // whole grace, is not waited for without end.
            let most = start.saturating_add(settle);
            return match self.first_ready {
                Some(at) if self.unhealthy_since.is_some() && now.saturating_duration_since(at) > most => {
                    Some(Err(format!("failures on and off for longer than {} s once the gateway was ready", most.as_secs())))
                }
                _ => None,
            };
        }
        match self.starting {
            Some(at) if now.saturating_duration_since(at) > start => {
                Some(Err(format!("gateway_upgrade starting for longer than {} s: the new pill-gateway did not say hello on the hub's link", start.as_secs())))
            }
            None if now.saturating_duration_since(self.since) > drain => {
                Some(Err(format!("gateway_upgrade {} for longer than {} s: the gateway the update replaces did not make way", self.last.word(), drain.as_secs())))
            }
            _ => None,
        }
    }
}

static STOPPING: AtomicBool = AtomicBool::new(false);
/// The watchdog's run is over ([`mark_finished`]).
static FINISHED: Mutex<bool> = Mutex::new(false);
static FINISHED_SAID: std::sync::Condvar = std::sync::Condvar::new();

/// Says the watchdog's run is over, its hub stopped: a Windows console
/// closing, or the machine shutting down, waits for it before the process
/// is ended.
pub fn mark_finished() {
    *FINISHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    FINISHED_SAID.notify_all();
}

/// Waits until [`mark_finished`].
#[cfg(windows)]
fn wait_finished() {
    let mut finished = FINISHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    while !*finished {
        finished = FINISHED_SAID.wait(finished).unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}
static CHILD: AtomicI32 = AtomicI32::new(0);
/// A reload asked (SIGHUP) that no hub has been started or signalled for
/// yet.
static RELOAD: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_stop(signal: libc::c_int) {
    STOPPING.store(true, Ordering::SeqCst);
    let pid = CHILD.load(Ordering::SeqCst);
    if pid > 0 {
        // SAFETY: kill is async-signal-safe.
        unsafe {
            libc::kill(pid, signal);
        }
    }
}

/// SIGHUP: only noted here. The hub is passed it from [`Watchdog::run_once`],
/// once a run, after it has said `healthy` and the reload settle and grace
/// have passed: a pill-hub older than the one that handles SIGHUP from
/// before it starts says `healthy` and only then installs its handler
/// (before, it would die of it), and a second SIGHUP while it drains makes
/// it exit without draining.
#[cfg(unix)]
extern "C" fn on_reload(_signal: libc::c_int) {
    RELOAD.store(true, Ordering::SeqCst);
}

/// SIGTERM and SIGINT are passed to the hub and stop the watchdog once the
/// hub has stopped. SIGHUP reloads the hub and leaves the watchdog running,
/// unless the watchdog was started with it ignored (`nohup`): then it stays
/// ignored.
///
/// On Windows, the console's control events that end a program (Ctrl+C,
/// Ctrl+Break, the console closed, a shutdown) stop the watchdog, the hub
/// asked first ([`request_stop`]); there is no reload.
#[cfg(windows)]
pub fn install_signals() {
    windows::install_ctrl_handler();
}

/// Stops the watchdog as SIGTERM does: the hub is asked to stop (on
/// Windows, Ctrl+Break to its own process group), and the watchdog stops
/// once it has.
pub fn request_stop() {
    #[cfg(unix)]
    on_stop(libc::SIGTERM);
    #[cfg(not(unix))]
    {
        STOPPING.store(true, Ordering::SeqCst);
        request_stop_child();
    }
}

/// Asks the hub running now, if one does, to stop: SIGTERM, or on Windows
/// Ctrl+Break to its process group. A hub that does not is killed once
/// the stop's grace is over.
fn request_stop_child() {
    let pid = CHILD.load(Ordering::SeqCst);
    if pid <= 0 {
        return;
    }
    #[cfg(unix)]
    // SAFETY: a plain signal to our own child.
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    #[cfg(windows)]
    if !windows::request_stop(pid as u32) {
        eprintln!("pill-watchdog: the hub (process {pid}) could not be asked to stop (no console to share): it is killed once the stop's grace is over");
    }
}

/// SIGTERM and SIGINT are passed to the hub and stop the watchdog once the
/// hub has stopped. SIGHUP reloads the hub and leaves the watchdog running,
/// unless the watchdog was started with it ignored (`nohup`): then it stays
/// ignored.
#[cfg(unix)]
pub fn install_signals() {
    // SAFETY: installing handlers that only touch atomics and call kill;
    // sigaction with no new action only reads the current one.
    unsafe {
        libc::signal(libc::SIGTERM, on_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_stop as *const () as libc::sighandler_t);
        let mut old: libc::sigaction = std::mem::zeroed();
        if libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN {
            eprintln!("pill-watchdog: started with SIGHUP ignored; it stays ignored, and there are no reloads");
        } else {
            libc::signal(libc::SIGHUP, on_reload as *const () as libc::sighandler_t);
        }
    }
    // Held back while a watchdog ran this program in its place.
    reexec::hear_signals();
}

/// Whether the watchdog has been told to stop.
pub fn stopping() -> bool {
    STOPPING.load(Ordering::SeqCst)
}

/// Watches the process that started the watchdog. When it is gone (even
/// killed, with no chance to say so), the watchdog stops as on SIGTERM.
///
/// On Windows, a handle to the parent is waited on: a process id used again
/// is never taken for it, and one gone already stops the watchdog at once.
#[cfg(windows)]
pub fn watch_parent(pid: i32) {
    let Ok(id) = u32::try_from(pid) else {
        request_stop();
        return;
    };
    windows::watch(id, move || {
        eprintln!("pill-watchdog: the process that started it ({pid}) is gone; stopping");
        request_stop();
    });
}

/// Watches the process that started the watchdog. When it is gone (even
/// killed, with no chance to say so), the watchdog stops as on SIGTERM.
#[cfg(unix)]
pub fn watch_parent(pid: i32) {
    // SAFETY: getppid has no preconditions.
    let ours = unsafe { libc::getppid() } == pid;
    spawn_quiet(move || loop {
        std::thread::sleep(Duration::from_millis(250));
        let gone = if ours {
            // Our parent died: we were handed to another one.
            // SAFETY: as above.
            unsafe { libc::getppid() != pid }
        } else {
            // SAFETY: signal 0 only asks whether the process is there.
            let asked = unsafe { libc::kill(pid, 0) };
            asked != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        };
        if gone {
            eprintln!("pill-watchdog: the process that started it ({pid}) is gone; stopping");
            on_stop(libc::SIGTERM);
            return;
        }
    });
}

/// Sleeps, waking early when the watchdog is told to stop or to reload.
/// Answers whether it woke for a reload.
fn nap(total: Duration) -> bool {
    let until = Instant::now() + total;
    while !stopping() {
        if RELOAD.swap(false, Ordering::SeqCst) {
            return true;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    false
}

fn upgrade_dir(data: &Path) -> PathBuf {
    data.join("upgrade")
}

/// What `upgrade/<name>` says: null where there is none, and an error where
/// one is there that cannot be read, which is never taken for none.
fn said_in(data: &Path, name: &str) -> Result<Value, String> {
    let path = upgrade_dir(data).join(name);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// The folders a list in one of those files names.
fn folders_in(list: &Value) -> Vec<PathBuf> {
    list.as_array().into_iter().flatten().filter_map(|dir| dir.as_str().map(PathBuf::from)).collect()
}

/// Writes a JSON file whole, flushed to disk with its folder, so a power
/// cut leaves the old one or the new one.
fn write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(format!("{value}\n").as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        if let Ok(dir) = fs::File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// The files of the hub's folder that are its databases: every SQLite
/// file at its top (`record.db`, `transcripts.db`, `keys.db`, `usage.db`,
/// `sessions.db`, with their `-wal`, `-shm` and `-journal`), and its keys'
/// files.
///
/// A `-journal` goes with its database both ways. SQLite stays in
/// rollback-journal mode where WAL cannot be used, and a run cut off in
/// the middle of a write leaves a hot journal: copied with the database it
/// belongs to, it is played back on it; left behind beside a restored
/// database, it would be played back onto that one, bringing back the
/// failed run's pages.
///
/// Never the hub's notes of its sandboxes and their jobs
/// (`sandbox-*.json`), left out on purpose: they name what runs, and bills,
/// at a provider now, whatever the databases are put back to. An older copy
/// of them would forget a sandbox made since, and nothing would destroy it.
/// The hub weighs them against a restore ([`restored_path`]) as it starts.
pub fn database_files(data: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            [".db", ".db-wal", ".db-shm", ".db-journal", ".key"].iter().any(|end| name.ends_with(end))
        })
        .collect();
    out.sort();
    out
}

/// Copies the hub's databases to `<data>/backups/pre-<version>/`, with a
/// list of what it holds, and deletes the snapshots beyond the newest
/// [`KEEP_SNAPSHOTS`] before it answers. The hub is stopped while this
/// runs. Each file is a copy-on-write clone where the disk makes them
/// ([`copy_file_cow_or_regular`]), else a plain copy.
pub fn snapshot(data: &Path, version: &str) -> std::io::Result<PathBuf> {
    let made = snapshot_with(data, version, None, reflink_allowed())?;
    prune_snapshots(data, std::slice::from_ref(&made.dir), &stale_warm(data), &free_bytes);
    Ok(made.dir)
}

/// What a snapshot made, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotReport {
    /// `<data>/backups/pre-<version>`, or `pre-<version>_<n>` beside one
    /// that is still needed.
    pub dir: PathBuf,
    /// `reflink` (every file a copy-on-write clone), `warm_pinned` (the
    /// hub's warm copy of every database it pinned was whole), `warm_delta`
    /// (some of it patched block by block), or `copy`.
    pub method: &'static str,
    /// Bytes written for it.
    pub copied_bytes: u64,
    /// Bytes it holds that were not written: cloned, or already in the
    /// warm copy.
    pub reused_bytes: u64,
}

/// [`snapshot`] for a swap: with the warm copy the hub made while it was
/// still up (`warm`, from `request.json`; one that is not a warm folder of
/// `<data>/backups` for this version is passed over, never failing the
/// swap), and without deleting old snapshots, which
/// [`prune_in_background`] does once `pending.json` protects this one: but
/// for those whose room the copy needs ([`room_for_copy`]). What a restore
/// left half copied goes first, for its room.
pub fn snapshot_for_swap(data: &Path, version: &str, warm: Option<&Path>) -> std::io::Result<SnapshotReport> {
    sweep_restoring(data);
    snapshot_with(data, version, warm, reflink_allowed())
}

/// [`snapshot_for_swap`], with copy-on-write clones tried only if
/// `allow_reflink`.
pub fn snapshot_with(data: &Path, version: &str, warm: Option<&Path>, allow_reflink: bool) -> std::io::Result<SnapshotReport> {
    snapshot_using(data, version, warm, allow_reflink, &copy_file_with, &free_bytes)
}

/// [`snapshot_with`], each database not taken from the warm copy copied
/// with `copy` ([`copy_file_with`] but in tests, which make it fail), on a
/// disk with `free` bytes free ([`free_bytes`] but in tests).
fn snapshot_using(data: &Path, version: &str, warm: Option<&Path>, allow_reflink: bool, copy: &dyn Fn(&Path, &Path, bool) -> std::io::Result<bool>, free: &dyn Fn(&Path) -> Option<u64>) -> std::io::Result<SnapshotReport> {
    let version = version.trim_start_matches('v');
    let backups = data.join("backups");
    private::make_dir(&backups)?;
    let dir = snapshot_folder(data, version);
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // Never taken for an old one by a prune running beside it.
    let _building = Building::enter(&dir);
    let warm = warm.and_then(|warm| match validate_warm(data, warm, version) {
        Ok(found) => Some(found),
        Err(why) => {
            eprintln!("pill-watchdog: the warm snapshot {} is not used: {why}", warm.display());
            None
        }
    });
    // One of the same version from before goes aside in one rename, and
    // is deleted with the old ones, never while the hub is down.
    if fs::symlink_metadata(&dir).is_ok() && fs::rename(&dir, trash_path(&backups, &name)).is_err() {
        remove_any(&dir)?;
    }
    let copying = Copying::Snapshot { warm: warm.as_ref().map(|(warm, _)| warm.as_path()) };
    room_for_copy(data, &[], copying, bytes_to_copy(data, warm.as_ref()), allow_reflink, free);
    match build_snapshot(data, &dir, warm, allow_reflink, copy) {
        Ok(made) => Ok(made),
        Err(err) => {
            // A folder cut off halfway is never left to be taken for a
            // snapshot, nor for the warm copy it may have been: it goes
            // while `_building` still keeps a prune off it.
            discard_partial(&backups, &dir, &name);
            Err(err)
        }
    }
}

/// Where the snapshot before `version` is made: `backups/pre-<version>`, in
/// place of one there from before. But never of one `last.json` names
/// ([`rollback_last`]), maybe the only whole copy there is: that one stays
/// under its name, and the new one is `pre-<version>_2`, `_3`, … (no version
/// has a `_`). Where `last.json` cannot be read, of none there at all.
fn snapshot_folder(data: &Path, version: &str) -> PathBuf {
    let needed = said_in(data, "last.json").map(|last| folders_in(&last["snapshots"]));
    let base = format!("pre-{version}");
    let mut dir = data.join("backups").join(&base);
    let mut n = 1;
    while match &needed {
        Ok(needed) => needed.iter().any(|need| need.file_name() == dir.file_name()),
        Err(_) => fs::symlink_metadata(&dir).is_ok(),
    } {
        n += 1;
        dir.set_file_name(format!("{base}_{n}"));
    }
    dir
}

/// Fills `dir` (`backups/pre-<version>`) for [`snapshot_with`]: from the
/// warm folder renamed onto it when there is one, else from nothing, each
/// database not taken from it copied with `copy`. An error leaves `dir`
/// as it was cut off, for the caller to put away.
fn build_snapshot(data: &Path, dir: &Path, warm: Option<(PathBuf, WarmManifest)>, allow_reflink: bool, copy: &dyn Fn(&Path, &Path, bool) -> std::io::Result<bool>) -> std::io::Result<SnapshotReport> {
    let dir = dir.to_path_buf();
    let warm = match warm {
        Some((path, manifest)) => match fs::rename(&path, &dir) {
            Ok(()) => Some(manifest),
            Err(err) => {
                eprintln!("pill-watchdog: the warm snapshot {}: {err}", path.display());
                None
            }
        },
        None => None,
    };
    private::make_dir(&dir)?;
    let (mut copied, mut reused) = (0u64, 0u64);
    let (mut pinned, mut patched, mut cloned, mut plain) = (0u32, 0u32, 0u32, 0u32);
    let mut held: Vec<String> = Vec::new();
    for file in database_files(data) {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let dst = dir.join(&name);
        // Only a database the hub copied ahead: never its `-wal`, `-shm`,
        // `-journal` or keys, copied whole here every time.
        let entry = warm.as_ref().filter(|_| name.ends_with(".db")).and_then(|m| m.files.get(&name));
        // Taken from the warm folder only when it is a file of its own:
        // never a link, a second name (patched in place, it would write
        // over whatever other file that name is), nor the live database
        // itself (a hard link would be written by the new hub in place).
        // Else, or gone, copied whole; any other error cuts it off.
        let taken = match entry {
            Some(entry) => {
                let len = fs::metadata(&file)?.len();
                if entry.pinned && warm_copy_is_whole(&file, &dst, entry) {
                    pinned += 1;
                    reused += len;
                    true
                } else {
                    match try_sync_file_delta(&file, &dst) {
                        Ok(Some(written)) => {
                            patched += 1;
                            copied += written;
                            reused += len.saturating_sub(written);
                            true
                        }
                        Ok(None) => false,
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                        Err(err) => return Err(err),
                    }
                }
            }
            None => false,
        };
        if !taken {
            if copy(&file, &dst, allow_reflink)? {
                cloned += 1;
                reused += fs::metadata(&dst)?.len();
            } else {
                plain += 1;
                copied += fs::metadata(&dst)?.len();
            }
            // So a power cut right after does not lose it.
            if let Ok(f) = fs::File::open(&dst) {
                let _ = f.sync_all();
            }
        } else {
            private::tighten_file(&dst)?;
        }
        held.push(name);
    }
    // What the warm folder held that is not the hub's now (a `-wal` or
    // `-journal` gone since, `warm.json`) never goes back with it.
    for entry in fs::read_dir(&dir)?.flatten() {
        if !held.iter().any(|name| entry.file_name().to_str() == Some(name)) {
            remove_any(&entry.path())?;
        }
    }
    if let Ok(folder) = fs::File::open(&dir) {
        let _ = folder.sync_all();
    }
    let method = if warm.is_some() && pinned + patched > 0 {
        if patched == 0 {
            "warm_pinned"
        } else {
            "warm_delta"
        }
    } else if cloned > 0 && plain == 0 {
        "reflink"
    } else {
        "copy"
    };
    write_json(&dir.join("snapshot.json"), &json!({ "files": held, "at": now_ms(), "method": method, "copied_bytes": copied, "reused_bytes": reused }))?;
    Ok(SnapshotReport { dir, method, copied_bytes: copied, reused_bytes: reused })
}

/// One prune at a time in this process: a background one and [`snapshot`]'s
/// never race. One that deletes takes [`Pruning`], other processes' kept out
/// too.
static PRUNING: Mutex<()> = Mutex::new(());

/// The file in `<data>/backups` that whoever deletes there holds locked, so
/// the hub's prunes and the watchdog's run one at a time. Empty, its owner's
/// alone, and left there: a lock on a file deleted and made anew would keep
/// nobody out. No backup's name, nor one a sweep takes.
pub const PRUNE_LOCK: &str = ".prune.lock";

/// The longest the hub waits for another prune to end ([`PRUNE_LOCK`]), which
/// it can do without: it then deletes nothing.
pub const PRUNE_WAIT: Duration = Duration::from_secs(60);

/// How often who waits for another prune to end looks again.
const PRUNE_POLL: Duration = Duration::from_millis(50);

/// The right to delete in a `backups` folder, for as long as it is held:
/// [`PRUNING`] first, then the lock on its [`PRUNE_LOCK`], always in that
/// order. Neither is held while the other is waited for, so nothing else that
/// takes [`PRUNING`] alone (the backups' keys written anew:
/// [`refresh_key_backups`]) ever waits for another process.
struct Pruning {
    /// None where it could not be had, or there is no `backups` yet. Let go
    /// before `_one`.
    file: Option<fs::File>,
    _one: std::sync::MutexGuard<'static, ()>,
}

impl Pruning {
    /// Waits for every other prune to end, however long it takes. A lock file
    /// that cannot be had is said, and this process's own prunes alone are
    /// then kept out: the disk may be too full to make it, which is when the
    /// watchdog has to delete. Who can do without asks [`Pruning::alone`].
    fn enter(data: &Path) -> Pruning {
        loop {
            if let Some(one) = Pruning::unless(data, &|| false) {
                return one;
            }
        }
    }

    /// [`Pruning::enter`], given up (None) once `over` says so.
    fn unless(data: &Path, over: &dyn Fn() -> bool) -> Option<Pruning> {
        let backups = data.join("backups");
        let path = backups.join(PRUNE_LOCK);
        let mut said = false;
        while !over() {
            let one = match PRUNING.try_lock() {
                Ok(one) => Some(one),
                Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            if let Some(one) = one {
                match lock_prunes(&backups) {
                    Ok(Turn::Ours(file)) => return Some(Pruning { file: Some(file), _one: one }),
                    Ok(Turn::NoBackups) => return Some(Pruning { file: None, _one: one }),
                    Ok(Turn::Anothers) => {
                        if !std::mem::replace(&mut said, true) {
                            eprintln!("pill-watchdog: another process deletes old backups ({} is locked): waiting for it", path.display());
                        }
                    }
                    Err(err) => {
                        eprintln!("pill-watchdog: {} cannot be locked against another process's prune: {err}", path.display());
                        return Some(Pruning { file: None, _one: one });
                    }
                }
                // Let go before the next look.
                drop(one);
            }
            std::thread::sleep(PRUNE_POLL);
        }
        None
    }

    /// Whether other processes' prunes are kept out too.
    fn alone(&self) -> bool {
        self.file.is_some()
    }
}

/// Whose turn it is to delete in a `backups` folder ([`lock_prunes`]).
enum Turn {
    /// This process's, for as long as the file is open.
    Ours(fs::File),
    /// Another's, which has the lock.
    Anothers,
    /// There is no such folder.
    NoBackups,
}

/// Locks `backups`' [`PRUNE_LOCK`], made where it is not there, unless another
/// process has it; the system lets go of a dead one's. Never waits for it.
/// Never through a link, nor a file with a second name.
fn lock_prunes(backups: &Path) -> std::io::Result<Turn> {
    use std::io::ErrorKind::{AlreadyExists, NotFound};
    let path = backups.join(PRUNE_LOCK);
    // Made, deleted or replaced by another meanwhile: looked at again.
    for _ in 0..10 {
        let file = match open_own_file(&path, true, |_| true) {
            Ok(Some(file)) => file,
            Ok(None) => return Err(invalid("not a file of its own".into())),
            Err(err) if err.kind() == NotFound => match private::new_file(&path) {
                Ok(_) => continue,
                Err(err) if err.kind() == AlreadyExists => continue,
                Err(err) if err.kind() == NotFound && !backups.exists() => return Ok(Turn::NoBackups),
                Err(err) => return Err(err),
            },
            // Windows, while another process makes it: shared with nobody
            // until it is closed (`ERROR_SHARING_VIOLATION`).
            Err(err) if cfg!(windows) && err.raw_os_error() == Some(32) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(err) => return Err(err),
        };
        // The file opened, whatever is at its name by now.
        private::tighten_open(&file, &path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(Turn::Anothers),
            Err(fs::TryLockError::Error(err)) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(fs::TryLockError::Error(err)) => return Err(err),
        }
        let held = info_of_file(&file)?;
        if info_of_path(&path, false).is_ok_and(|there| same_file(&there, &held)) {
            return Ok(Turn::Ours(file));
        }
    }
    Err(std::io::Error::other("replaced each time it was opened"))
}

/// The snapshot folders being made now: a prune running beside one never
/// takes it for an old one cut off before it was whole.
static BUILDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A snapshot folder in [`BUILDING`] for as long as it is held.
struct Building(PathBuf);

impl Building {
    fn enter(dir: &Path) -> Building {
        BUILDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(dir.to_path_buf());
        Building(dir.to_path_buf())
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        let mut building = BUILDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(at) = building.iter().position(|d| *d == self.0) {
            building.remove(at);
        }
    }
}

/// [`prune_snapshots`] on a thread of its own, so deleting old snapshots
/// (gigabytes) never adds to the time the hub is down. Called once
/// `pending.json` names `kept`. Prunes run one at a time.
pub fn prune_in_background(data: &Path, kept: &Path) -> std::thread::JoinHandle<()> {
    prune_keeping(data, vec![kept.to_path_buf()], Arc::new(free_bytes))
}

/// [`free_bytes`], but in tests, which say what a disk has free.
type Free = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// [`prune_in_background`], never deleting any of `kept`, on a disk with
/// `free` bytes free. The warm snapshots it deletes are those there as it is
/// called, before the thread begins: never one the hub makes meanwhile.
fn prune_keeping(data: &Path, kept: Vec<PathBuf>, free: Free) -> std::thread::JoinHandle<()> {
    prune_these(data, kept, stale_warm(data), free)
}

/// [`prune_keeping`], deleting the `stale` warm snapshots and no other.
fn prune_these(data: &Path, kept: Vec<PathBuf>, stale: Vec<WarmFolder>, free: Free) -> std::thread::JoinHandle<()> {
    let (data, running) = (data.to_path_buf(), PruneRuns::begin());
    spawn_quiet(move || {
        let _running = running;
        prune_snapshots(&data, &kept, &stale, &*free);
    })
}

/// How many prunes run on a thread of their own, or wait to.
static PRUNES: AtomicUsize = AtomicUsize::new(0);

/// One of [`PRUNES`], for as long as it is held.
struct PruneRuns;

impl PruneRuns {
    fn begin() -> PruneRuns {
        PRUNES.fetch_add(1, Ordering::SeqCst);
        PruneRuns
    }
}

impl Drop for PruneRuns {
    fn drop(&mut self) {
        PRUNES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether old backups are being deleted: what would end this program waits
/// for it.
#[cfg(unix)]
fn prunes_running() -> bool {
    PRUNES.load(Ordering::SeqCst) > 0
}

/// Deletes a snapshot folder cut off halfway (`dir`, named `name` in
/// `backups`): put aside in one rename first, so no part of it is ever
/// seen under its own name again, else deleted where it is. Best effort:
/// what cannot be deleted is said, and the error that cut it off is the
/// one answered.
fn discard_partial(backups: &Path, dir: &Path, name: &str) {
    let trash = trash_path(backups, name);
    let (at, gone) = match fs::rename(dir, &trash) {
        Ok(()) => (trash.as_path(), remove_any(&trash)),
        Err(_) => (dir, remove_any(dir)),
    };
    if let Err(err) = gone {
        eprintln!("pill-watchdog: the snapshot cut off at {} is not deleted: {err}", at.display());
    }
}

/// A name in `backups` to put `name` aside under before it is deleted:
/// `.trash-<name>-<ms>` (`.trash-<ms>` for one named `.trash-*` already,
/// never nested), with `-2`, `-3`, … when taken.
fn trash_path(backups: &Path, name: &str) -> PathBuf {
    let base = if name.starts_with(".trash-") { format!(".trash-{}", now_ms()) } else { format!(".trash-{name}-{}", now_ms()) };
    let mut path = backups.join(&base);
    let mut n = 1;
    while fs::symlink_metadata(&path).is_ok() {
        n += 1;
        path = backups.join(format!("{base}-{n}"));
    }
    path
}

/// Whether a folder of `backups` is a warm snapshot the hub made
/// (`.pre-<version>.warm`).
fn is_warm_name(name: &str) -> bool {
    name.len() > ".pre-.warm".len() && name.starts_with(".pre-") && name.ends_with(".warm")
}

/// A `pre-*` or `failed-*` folder of `backups`, as a prune found it.
struct Backup {
    dir: PathBuf,
    /// When it was made; the oldest (0) where it does not say.
    at: i64,
    /// What a failed run left (`failed-*`), not a snapshot.
    failed: bool,
    /// Never deleted, whatever the count or the room.
    protected: bool,
}

/// The `at` of a snapshot's `snapshot.json`; the oldest (0) for one without
/// it, cut off before it was whole.
fn snapshot_at(dir: &Path) -> i64 {
    fs::read(dir.join("snapshot.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["at"].as_i64()).unwrap_or(0)
}

/// What room is made for on the backups' disk while no hub runs
/// ([`room_for_copy`]).
#[derive(Clone, Copy)]
enum Copying<'a> {
    /// A swap's snapshot, made from this warm copy if any.
    Snapshot { warm: Option<&'a Path> },
    /// The databases a rollback copies back. It moves the failed run's aside
    /// and writes `last.json` anew, so what an earlier rollback left is not
    /// the newest any more. A hub that never put that one right still looks
    /// for it (`restored.json`), and takes what it held for lost once it is
    /// gone.
    Restore,
}

/// The snapshots and the failed runs' folders in `backups`, each newest
/// first. Protected, each by its name: `kept`; the snapshot
/// `upgrade/pending.json` would put back, and the folders the rollback it
/// says is under way moves the databases to; the snapshots `last.json` says
/// are needed still ([`rollback_last`]); and, but for a rollback about to
/// write it anew (`superseded`), those the last rollback moved them to
/// (`kept_folders`), which the hub reads as it starts again, at a later start
/// where it could not at the first. None, said, where one of the two files
/// is there and cannot be read: what is needed is not known then.
fn backups_in(data: &Path, kept: &[PathBuf], superseded: bool) -> Option<(Vec<Backup>, Vec<Backup>)> {
    // In this order: a rollback names its folder in `pending.json` before it
    // makes it, and in `last.json` before `pending.json` goes, so one found
    // here is named in what is read after.
    let entries: Vec<fs::DirEntry> = fs::read_dir(data.join("backups")).into_iter().flatten().flatten().collect();
    let said = said_in(data, "pending.json").and_then(|pending| said_in(data, "last.json").map(|last| (pending, last)));
    let (pending, last) = match said {
        Ok(said) => said,
        Err(err) => {
            eprintln!("pill-watchdog: no old backup is deleted, as what is needed is not known: {err}");
            return None;
        }
    };
    let mut needed = kept.to_vec();
    needed.extend(pending["snapshot"].as_str().map(PathBuf::from));
    needed.extend(folders_in(&pending["kept"]));
    needed.extend(folders_in(&last["snapshots"]));
    if last["result"] == "rolled_back" && !superseded {
        needed.extend(folders_in(&last["kept_folders"]));
        // As a watchdog before `kept_folders` said it.
        needed.extend(last["kept"].as_str().map(PathBuf::from));
    }
    let (mut snapshots, mut left) = (Vec::new(), Vec::new());
    for entry in entries {
        let (dir, name) = (entry.path(), entry.file_name());
        let protected = needed.iter().any(|need| need.file_name() == Some(name.as_os_str()));
        let Some(name) = name.to_str() else { continue };
        if name.starts_with("pre-") && dir.is_dir() {
            snapshots.push(Backup { at: snapshot_at(&dir), dir, failed: false, protected });
        } else if let Some(at) = failed_at(name).filter(|_| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
            left.push(Backup { dir, at, failed: true, protected });
        }
    }
    for list in [&mut snapshots, &mut left] {
        list.sort_by_key(|backup| std::cmp::Reverse(backup.at));
    }
    Some((snapshots, left))
}

/// Deletes an old backup the one way a folder there is
/// ([`remove_folder_aside`]): put aside in one rename first, so one cut
/// short is never taken for a snapshot. Never a snapshot being made now, nor
/// one made anew under that name since it was found.
fn discard(data: &Path, old: &Backup) {
    let aside = {
        let building = BUILDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !old.failed && (building.contains(&old.dir) || snapshot_at(&old.dir) != old.at) {
            return;
        }
        put_aside(&old.dir, &[data], |from, to| fs::rename(from, to))
    };
    let what = if old.failed { "what an old failed run left," } else { "the old snapshot" };
    match aside.and_then(|at| at.map_or(Ok(()), |at| delete_aside(&at, &[data]))) {
        Ok(()) => eprintln!("pill-watchdog: deleted {what} {}", old.dir.display()),
        Err(err) => eprintln!("pill-watchdog: {what} {}: {err}", old.dir.display()),
    }
}

/// Deletes the `.trash-*` left in `backups`, and the hub's warm snapshots
/// (`.pre-*.warm`) that are `stale`. Never through a mount, nor where one
/// cannot be renamed aside, nor a folder holding `data`
/// ([`remove_folder_aside`]).
fn sweep_aside(data: &Path, stale: impl Fn(&fs::DirEntry) -> bool) {
    let backups = data.join("backups");
    // Listed whole first: each `.trash-*` is renamed aside again as it goes.
    let entries: Vec<fs::DirEntry> = fs::read_dir(&backups).into_iter().flatten().flatten().collect();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(".trash-") || (is_warm_name(&name) && stale(&entry)) {
            if let Err(err) = remove_folder_aside(&entry.path(), &[data]) {
                eprintln!("pill-watchdog: the stale {name} in {}: {err}", backups.display());
            }
        }
    }
}

/// Deletes old backups while the disk they are on has less than `want` bytes
/// free (`free`; where that is not known, none), snapshots and failed runs'
/// folders alike, the oldest first and no more than it takes. Always left:
/// the newest of each, and the protected ones ([`backups_in`]); of the failed
/// runs', the protected alone once a rollback is about to leave a newer
/// (`superseded`). The caller holds [`Pruning`].
fn make_room(data: &Path, kept: &[PathBuf], superseded: bool, want: u64, free: &dyn Fn(&Path) -> Option<u64>) {
    let backups = data.join("backups");
    let short = || free(&backups).filter(|free| *free < want);
    let Some(had) = short() else { return };
    let Some((snapshots, left)) = backups_in(data, kept, superseded) else { return };
    let mut old: Vec<Backup> = snapshots.into_iter().skip(1).chain(left.into_iter().skip(usize::from(!superseded))).filter(|backup| !backup.protected).collect();
    old.sort_by_key(|backup| backup.at);
    if !old.is_empty() {
        eprintln!("pill-watchdog: {had} bytes free on the disk of {}, {want} wanted: deleting old backups", backups.display());
    }
    for backup in &old {
        if short().is_none() {
            return;
        }
        discard(data, backup);
    }
}

/// Makes room for the hub's warm snapshot, while it is still up: where the
/// disk `backups` is on has less than `want` bytes free, what was put aside
/// goes, then old backups, the oldest first and no more than it takes
/// ([`make_room`]: never the newest of each kind, nor one still needed). The
/// hub's own warm folders are left to [`clean_stale_warm`].
///
/// The hub can do without, so nothing at all is deleted unless it is sure to
/// be safe: not while an update is on probation or being rolled back
/// (`upgrade/pending.json` is there, whatever it says), nor where
/// `upgrade/last.json` cannot be read, nor where the watchdog's prunes cannot
/// be kept out ([`PRUNE_LOCK`]), or are not through within [`PRUNE_WAIT`].
/// Once the update is `called_off`, it waits no longer and deletes no more.
pub fn make_room_for_warm(data: &Path, want: u64, called_off: &dyn Fn() -> bool) {
    make_room_for_warm_with(data, want, &free_bytes, called_off, PRUNE_WAIT);
}

/// [`make_room_for_warm`], on a disk with `free` bytes free, waiting for
/// another prune no longer than `wait`: tests say what theirs has.
pub fn make_room_for_warm_with(data: &Path, want: u64, free: &dyn Fn(&Path) -> Option<u64>, called_off: &dyn Fn() -> bool, wait: Duration) {
    let backups = data.join("backups");
    let roomy = || free(&backups).is_none_or(|free| free >= want);
    if called_off() || roomy() {
        return;
    }
    let Some(one) = prune_within(data, wait, called_off) else { return };
    // The prune waited for may have made the room.
    if !one.alone() || roomy() {
        return;
    }
    let pending = upgrade_dir(data).join("pending.json");
    let settled = match fs::symlink_metadata(&pending) {
        Ok(_) => Err(format!("{}: an update is not through", pending.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => said_in(data, "last.json").map(drop),
        Err(err) => Err(format!("{}: {err}", pending.display())),
    };
    if let Err(why) = settled {
        eprintln!("pill-watchdog: no old backup is deleted for a warm snapshot: {why}");
        return;
    }
    sweep_aside(data, |_| false);
    // Asked before each backup it deletes: called off, no more go.
    make_room(data, &[], false, want, &|dir| if called_off() { None } else { free(dir) });
}

/// [`Pruning`], once every other prune ended; None, said, where one has not
/// within `wait`, or once it is `called_off`.
fn prune_within(data: &Path, wait: Duration, called_off: &dyn Fn() -> bool) -> Option<Pruning> {
    let began = Instant::now();
    let one = Pruning::unless(data, &|| called_off() || began.elapsed() >= wait);
    if one.is_none() {
        let why = if called_off() { "the update was called off" } else { "another prune is still not through" };
        eprintln!("pill-watchdog: nothing is deleted in {}: {why}", data.join("backups").display());
    }
    one
}

/// Makes room, while no hub runs, for a copy of `bytes` bytes that would not
/// fit (with a tenth of it to spare): what was put aside goes, with every
/// warm snapshot but the one it is made from (no hub is there to be making
/// one), then old backups ([`make_room`]), never one of `kept`. Nothing where
/// it fits, or where the disk makes clones, so the hub is not kept down for
/// it.
fn room_for_copy(data: &Path, kept: &[PathBuf], copying: Copying, bytes: u64, allow_reflink: bool, free: &dyn Fn(&Path) -> Option<u64>) {
    let want = bytes.saturating_add(bytes / 10);
    if free(&data.join("backups")).is_none_or(|free| free >= want) || (allow_reflink && reflink_supported(data)) {
        return;
    }
    let _one = Pruning::enter(data);
    let (used, superseded) = match copying {
        Copying::Snapshot { warm } => (warm.and_then(Path::file_name), false),
        Copying::Restore => (None, true),
    };
    sweep_aside(data, |warm| Some(warm.file_name().as_os_str()) != used);
    make_room(data, kept, superseded, want, free);
}

/// The bytes a snapshot of `data` writes where the disk makes no clones: all
/// its databases hold, less what the warm copy it is made from has already.
fn bytes_to_copy(data: &Path, warm: Option<&(PathBuf, WarmManifest)>) -> u64 {
    let len = |path: &Path| fs::metadata(path).map_or(0, |meta| meta.len());
    let warmed = |file: &Path| -> u64 {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        warm.filter(|(_, manifest)| name.ends_with(".db") && manifest.files.contains_key(name)).map_or(0, |(dir, _)| len(&dir.join(name)))
    };
    database_files(data).iter().map(|file| len(file).saturating_sub(warmed(file))).fold(0, u64::saturating_add)
}

/// The bytes free to this user on the disk that holds `dir`. None where it
/// does not say.
#[cfg(unix)]
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    // `statfs` on macOS, whose `statvfs` counts blocks in 32 bits.
    #[cfg(target_os = "macos")]
    use libc::statfs as stat_disk;
    #[cfg(not(target_os = "macos"))]
    use libc::statvfs as stat_disk;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed one is a valid value to fill.
    let mut stat: stat_disk = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated path that outlives the call, and a value to
    // fill.
    if unsafe { stat_disk(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    // The unit the blocks are counted in; some disks (FUSE) leave it 0, and
    // say the size of a block alone.
    #[cfg(target_os = "macos")]
    let unit = 0;
    #[cfg(not(target_os = "macos"))]
    let unit = stat.f_frsize;
    #[allow(clippy::unnecessary_cast)]
    bytes_of(stat.f_bavail as u64, unit as u64, stat.f_bsize as u64)
}

/// The bytes in `blocks` of `unit` bytes, or of `block` where that is 0; not
/// known where both are.
#[cfg(unix)]
fn bytes_of(blocks: u64, unit: u64, block: u64) -> Option<u64> {
    [unit, block].into_iter().find(|size| *size > 0).map(|size| blocks.saturating_mul(size))
}

#[cfg(windows)]
fn free_bytes(dir: &Path) -> Option<u64> {
    windows::free_bytes(dir)
}

/// Deletes the `backups/pre-*` snapshots beyond the newest
/// [`KEEP_SNAPSHOTS`] and the `backups/failed-*` beyond the newest
/// [`KEEP_FAILED`], never a protected one ([`backups_in`]: `kept`, and what
/// a probation or a rollback needs) nor one being made now: every reload
/// into a new build makes a snapshot. What was put aside before goes too, and
/// the `stale` warm snapshots ([`stale_warm`]), none made since
/// ([`sweep_aside`]); only then is the room looked at: while the disk has none
/// for [`ROOM_COPIES`] more copies of the databases, more of the old ones go
/// ([`make_room`]).
fn prune_snapshots(data: &Path, kept: &[PathBuf], stale: &[WarmFolder], free: &dyn Fn(&Path) -> Option<u64>) {
    let _one = Pruning::enter(data);
    if let Some((snapshots, left)) = backups_in(data, kept, false) {
        // The protected ones count toward what is kept.
        let room = KEEP_SNAPSHOTS.saturating_sub(snapshots.iter().filter(|backup| backup.protected).count());
        for old in snapshots.iter().filter(|backup| !backup.protected).skip(room) {
            discard(data, old);
        }
        for old in left.iter().skip(KEEP_FAILED).filter(|backup| !backup.protected) {
            discard(data, old);
        }
    }
    sweep_aside(data, |warm| is_one_of(stale, warm));
    make_room(data, kept, false, bytes_to_copy(data, None).saturating_mul(ROOM_COPIES), free);
}

/// When a [`failed_folder`] named `name` was made, from its name; the oldest
/// (0) where it does not say. None for a folder of another kind.
pub fn failed_at(name: &str) -> Option<i64> {
    let mut parts = name.strip_prefix("failed-")?.rsplit('-').map(|part| part.parse::<i64>().ok());
    // `-<ms>`, or `-<ms>-<n>`.
    let (last, before) = (parts.next().flatten(), parts.next().flatten());
    Some(before.filter(|ms| *ms > 1_000_000_000_000).or(last).unwrap_or(0))
}

/// Puts a snapshot's databases back. What the failed run left (the
/// databases it migrated, a `-wal`, `-shm` or hot `-journal` it left) is
/// moved first to `<data>/backups/failed-<version>-<ms>/`: it is the only
/// copy of anything written while the new hub was up, and is kept until
/// [`KEEP_FAILED`] rollbacks after it have each left theirs, or one has, or
/// is about to, and the disk is short of room ([`make_room`]).
/// Answers that folder.
pub fn restore(data: &Path, snapshot: &Path, failed_version: &str) -> std::io::Result<PathBuf> {
    let kept = failed_folder(data, failed_version, now_ms());
    restore_into(data, snapshot, &kept)?;
    Ok(kept)
}

/// Where a rollback of `failed_version` moves the databases aside:
/// `<data>/backups/failed-<version>-<stamp_ms>`, with `-2`, `-3`, … after
/// it when one of that name is there already (a rollback resumed in the
/// same millisecond, or a clock gone back), so what one move put aside is
/// never mixed with, or overwritten by, another's.
pub fn failed_folder(data: &Path, failed_version: &str, stamp_ms: i64) -> PathBuf {
    let version = failed_version.trim_start_matches('v');
    let base = format!("failed-{}-{stamp_ms}", if version.is_empty() { "unknown" } else { version });
    let backups = data.join("backups");
    let mut folder = backups.join(&base);
    let mut n = 1;
    while fs::symlink_metadata(&folder).is_ok() {
        n += 1;
        folder = backups.join(format!("{base}-{n}"));
    }
    folder
}

/// [`restore`] into the folder `kept` (made here) that the failed run's
/// databases are moved to. Each file comes back as a copy-on-write clone
/// where the disk makes them, else a plain copy: nothing the snapshot holds is
/// touched, so a rollback cut short can be made again from it. Only a
/// `keys.db` being written anew as the hub stopped is put in its place first
/// ([`private::finish_rewrite`]).
pub fn restore_into(data: &Path, snapshot: &Path, kept: &Path) -> std::io::Result<()> {
    restore_with(data, snapshot, kept, reflink_allowed())
}

/// [`restore_into`], with copy-on-write clones tried only if `allow_reflink`.
fn restore_with(data: &Path, snapshot: &Path, kept: &Path, allow_reflink: bool) -> std::io::Result<()> {
    if let Err(err) = private::finish_rewrite(snapshot) {
        eprintln!("pill-watchdog: the keys.db written anew in {} is put back from where it is: {err}", snapshot.display());
    }
    // Where it still is not: taken as it is, with no log of the one before.
    let ready = private::ready_in(snapshot);
    let from = |name: &str| ready.clone().filter(|_| name == private::KEYS_DB).unwrap_or_else(|| snapshot.join(name));
    let listed: Value = serde_json::from_slice(&fs::read(snapshot.join("snapshot.json"))?).map_err(std::io::Error::other)?;
    let held: Vec<String> = listed["files"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).filter(|name| ready.is_none() || !private::is_keys_log(name)).collect();
    // Nothing of the live ones moves for a snapshot that is not whole.
    for name in &held {
        fs::metadata(from(name)).map_err(|err| while_doing(err, format_args!("the snapshot's {name}")))?;
    }
    if let Some(backups) = kept.parent() {
        private::make_dir(backups)?;
    }
    private::make_dir(kept)?;
    for file in database_files(data) {
        let name = file.file_name().unwrap().to_owned();
        fs::rename(&file, kept.join(&name))?;
    }
    for name in held {
        let tmp = data.join(format!("{name}{RESTORING}"));
        let put_back = copy_file_with(&from(&name), &tmp, allow_reflink).and_then(|_| {
            if let Ok(f) = fs::File::open(&tmp) {
                let _ = f.sync_all();
            }
            fs::rename(&tmp, data.join(&name))
        });
        if let Err(err) = put_back {
            // Half a database may have filled the disk, and `last.json`, which
            // says the snapshot is needed still, is written next.
            if let Err(err) = remove_any(&tmp) {
                eprintln!("pill-watchdog: {} is not deleted: {err}", tmp.display());
            }
            return Err(err);
        }
    }
    Ok(())
}

/// What a database's name ends with while [`restore_into`] copies it back.
const RESTORING: &str = ".restoring";

/// Deletes the half-copied databases a restore cut short left in `data`. The
/// caller is the rollback about to copy them back anew, or a swap about to
/// copy the databases, neither with a restore under way.
fn sweep_restoring(data: &Path) {
    for entry in fs::read_dir(data).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().ends_with(RESTORING) && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            if let Err(err) = fs::remove_file(entry.path()) {
                eprintln!("pill-watchdog: {} is not deleted: {err}", entry.path().display());
            }
        }
    }
}

// Fast snapshots. A swap's snapshot is made while no hub runs, so its time
// is time the clients' address answers only the holding page. It is cut
// three ways:
// - a copy-on-write clone of each file (APFS `clonefile(2)`, Btrfs, XFS
//   or bcachefs `FICLONE`): a few milliseconds whatever the size, and its
//   own file, which a write to the live one never reaches. Never a hard
//   link: SQLite writes its files in place, and would write the backup.
// - on a disk without them, the hub copies its big databases ahead
//   (`backups/.pre-<version>.warm`, said in `request.json` as
//   `warm_snapshot`) while it is still up, and pins each one written in a
//   WAL with a read from an empty log: from then until it exits, nothing
//   is checkpointed into it, so it is the same file at the swap as the
//   copy. Here, a database it pinned whose file is still the one it saw
//   (`FileStamp`) is taken as it is; any other is patched block by block
//   ([`sync_file_delta`]); logs, journals and keys are copied whole.
// - old snapshots are deleted once the new hub is started.

/// Set to `1`, no copy-on-write clone is tried, here nor by the hub: a
/// snapshot is a plain copy, or the hub's warm one, as on a disk that has
/// none. For tests on one that has them.
pub const NO_REFLINK_ENV: &str = "PILL_WATCHDOG_NO_REFLINK";

/// The blocks [`sync_file_delta`] compares and writes by.
pub const DELTA_CHUNK: usize = 256 * 1024;

/// What a warm snapshot's folder holds, beside its copies.
pub const WARM_MANIFEST: &str = "warm.json";

/// What the watchdog tells the hub it runs it can do, comma-separated
/// (`PILL_WATCHDOG_FEATURES`; also `features` in `watchdog.json`). A hub
/// run by a watchdog too old to say it makes no warm snapshot: that one
/// would never take it, and copy every database again while the hub is
/// down.
pub const WATCHDOG_FEATURES_ENV: &str = "PILL_WATCHDOG_FEATURES";

/// The watchdog takes the hub's warm snapshot (`warm_snapshot` in
/// `request.json`).
pub const FEATURE_WARM_SNAPSHOT: &str = "warm_snapshot";

/// The watchdog swaps the node's app (`node_app` in `request.json`,
/// [`NODE_APP`]). One too old to say so would pass the name over, and delete
/// the new app with the staging folder.
pub const FEATURE_NODE_APP: &str = "node_app";

/// All this watchdog does of them.
const FEATURES: &[&str] = &[FEATURE_WARM_SNAPSHOT, FEATURE_NODE_APP];

/// Whether the watchdog that runs this process takes a warm snapshot
/// ([`WATCHDOG_FEATURES_ENV`]), as the environment says it now.
///
/// Hub code never calls it directly: the hub takes the variable out of its
/// environment as it starts (`pill_hub::phase::init_from_env`), so nothing
/// it starts inherits it, and this answers `false` there ever after. Hub
/// code calls `pill_hub::phase::watchdog_supports_warm_snapshot`, which
/// answers what the variable said at the start (and falls back to this
/// only where `init_from_env` never ran).
pub fn watchdog_supports_warm_snapshot() -> bool {
    features_include_warm_snapshot(std::env::var(WATCHDOG_FEATURES_ENV).ok().as_deref())
}

/// Whether a [`WATCHDOG_FEATURES_ENV`] value names [`FEATURE_WARM_SNAPSHOT`].
pub fn features_include_warm_snapshot(raw: Option<&str>) -> bool {
    features_include(raw, FEATURE_WARM_SNAPSHOT)
}

/// Whether a [`WATCHDOG_FEATURES_ENV`] value names `feature`.
pub fn features_include(raw: Option<&str>, feature: &str) -> bool {
    raw.is_some_and(|raw| raw.split(',').any(|named| named.trim() == feature))
}

/// Whether copy-on-write clones may be tried ([`NO_REFLINK_ENV`]).
pub fn reflink_allowed() -> bool {
    !std::env::var(NO_REFLINK_ENV).is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes"))
}

/// Clones `src` to `dst`, which must not exist, copy-on-write: a file of
/// its own whose blocks are shared until either is written. Errs where the
/// disk (or the system) makes none; `dst` is then not left behind.
pub fn reflink(src: &Path, dst: &Path) -> std::io::Result<()> {
    reflink_here(src, dst)
}

#[cfg(target_os = "macos")]
fn reflink_here(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn clonefile(src: *const libc::c_char, dst: *const libc::c_char, flags: u32) -> libc::c_int;
    }
    let from = std::ffi::CString::new(src.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    let to = std::ffi::CString::new(dst.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    // SAFETY: two NUL-terminated paths that outlive the call.
    if unsafe { clonefile(from.as_ptr(), to.as_ptr(), 0) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn reflink_here(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    // `_IOW(0x94, 9, int)`; `Ioctl` is `c_ulong` on glibc, `c_int` on musl.
    #[allow(clippy::unnecessary_cast)]
    const FICLONE: libc::Ioctl = 0x4004_9409 as libc::Ioctl;
    let from = fs::File::open(src)?;
    let mode = private::owner_only(from.metadata()?.permissions().mode());
    let to = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(dst)?;
    // SAFETY: an ioctl on two descriptors held open for the call.
    if unsafe { libc::ioctl(to.as_raw_fd(), FICLONE, from.as_raw_fd()) } != 0 {
        let err = std::io::Error::last_os_error();
        drop(to);
        let _ = fs::remove_file(dst);
        return Err(err);
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn reflink_here(_src: &Path, _dst: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// Copies `src` to `dst` (replacing it), its owner's alone whatever `src`
/// is: a copy-on-write clone where the
/// disk makes them and [`NO_REFLINK_ENV`] allows, else a plain copy. Says
/// whether it was a clone. A clone that fails for any reason (no support:
/// `EOPNOTSUPP`, `EXDEV`, `EINVAL`, `ENOTTY`, …) falls back to the copy,
/// which says any real trouble with the disk itself.
pub fn copy_file_cow_or_regular(src: &Path, dst: &Path) -> std::io::Result<bool> {
    copy_file_with(src, dst, reflink_allowed())
}

fn copy_file_with(src: &Path, dst: &Path, allow_reflink: bool) -> std::io::Result<bool> {
    remove_any(dst)?;
    if allow_reflink {
        match reflink(src, dst) {
            Ok(()) => {
                // A clone keeps its source's mode.
                private::tighten_file(dst)?;
                return Ok(true);
            }
            Err(_) => {
                let _ = fs::remove_file(dst);
            }
        }
    }
    private::copy_file(src, dst)?;
    Ok(false)
}

/// Whether the disk under `data` makes copy-on-write clones into
/// `data/backups` (and [`NO_REFLINK_ENV`] allows them): tried on a small
/// file, removed after.
pub fn reflink_supported(data: &Path) -> bool {
    if !reflink_allowed() {
        return false;
    }
    let backups = data.join("backups");
    if private::make_dir(&backups).is_err() {
        return false;
    }
    let probe = data.join(format!(".reflink-probe-{}", std::process::id()));
    let clone = backups.join(format!(".reflink-probe-{}", std::process::id()));
    let _ = fs::remove_file(&clone);
    let made = fs::write(&probe, b"pill").is_ok() && reflink(&probe, &clone).is_ok();
    let _ = fs::remove_file(&probe);
    let _ = fs::remove_file(&clone);
    made
}

/// Reads as much of `buf` as `file` has from `at` on.
fn read_full_at(file: &fs::File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match read_at(file, &mut buf[got..], at + got as u64) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(got)
}

/// Makes `dst` the same bytes as `src`, writing only the
/// [`DELTA_CHUNK`]-sized blocks that differ, cut to `src`'s length, and
/// flushed to disk. Answers the bytes written. A `dst` that is not a file
/// of its own ([`try_sync_file_delta`]) is refused (`InvalidInput`) and
/// left as it is; one not there is `NotFound`.
pub fn sync_file_delta(src: &Path, dst: &Path) -> std::io::Result<u64> {
    try_sync_file_delta(src, dst)?.ok_or_else(|| invalid(format!("{} is not a file of its own: a link, a folder, a second name of another file or of {}", dst.display(), src.display())))
}

/// [`sync_file_delta`], answering `None` (with nothing read or written)
/// where `dst` is not a file of its own: a symbolic link (never followed),
/// a folder, a fifo, a socket or a device (opened without waiting on it,
/// or not opened at all, never read), a file with a second name anywhere
/// (patched in place, it would write over whatever other file that name
/// is), or `src` itself. Each is looked at on the descriptor opened, so
/// nothing can be swapped in between. `NotFound` where `src` or `dst` is
/// not there; any other error (a full disk, say) is as it came.
///
/// It opens `src` and closes it again: never call it on a live SQLite
/// database of the calling process (closing any descriptor of a file drops
/// every POSIX lock the process holds on it). With `src` open already, call
/// [`try_sync_file_delta_from`].
pub fn try_sync_file_delta(src: &Path, dst: &Path) -> std::io::Result<Option<u64>> {
    let from = fs::File::open(src)?;
    try_sync_file_delta_from(&from, dst)
}

/// [`try_sync_file_delta`] from `from`, a file opened already (and left
/// open: never closed here, nor its offset moved; it is read with `pread`).
/// `NotFound` only where `dst` is not there. `dst` is opened only to be
/// patched, and closed again either way: `None` for one that is not a file
/// of its own, after the descriptor shows it, so a caller that must never
/// close a descriptor of some file (a live database's second name at
/// `dst`) looks at `dst` first.
pub fn try_sync_file_delta_from(from: &fs::File, dst: &Path) -> std::io::Result<Option<u64>> {
    Ok(try_sync_file_delta_kept(from, dst)?.map(|(written, _)| written))
}

/// [`try_sync_file_delta_from`], answering the bytes written and the
/// descriptor of `dst` it patched (opened to read and write), so a caller
/// looks at the copy it made (`fstat`, [`header_100b_hex_of_file`]) without
/// ever opening `dst` again by name.
pub fn try_sync_file_delta_kept(from: &fs::File, dst: &Path) -> std::io::Result<Option<(u64, fs::File)>> {
    let from_info = info_of_file(from)?;
    let Some(to) = open_own_file(dst, true, |info| !same_file(info, &from_info))? else { return Ok(None) };
    let written = delta_into(from, from_info.len, &to)?;
    Ok(Some((written, to)))
}

/// Opens `path` (to write too when `write`) without following a link or
/// waiting on a fifo, and answers it only when the descriptor is a regular
/// file with no other name that `also` takes; `None` where it is not.
///
/// A link is refused by the open itself (`ELOOP`), as is a folder opened
/// to write (`EISDIR`); a folder opened only to read opens, and is refused
/// by its descriptor (`fstat`: not a regular file). Any other error from
/// the open but `NotFound` (a socket's `ENXIO`, a device that cannot be
/// opened, `EACCES` on another's file, a BSD's `EMLINK` or `EFTYPE` for a
/// link) is looked at by name (`lstat`, never followed): `None` where that
/// is not a regular file of its own; the error itself where it is one, so
/// a real error on a file the caller could use is never taken for `None`.
///
/// On Windows the name itself is opened (`FILE_FLAG_OPEN_REPARSE_POINT`),
/// and its handle refuses a symbolic link or junction (a reparse point) and
/// a folder alike.
fn open_own_file(path: &Path, write: bool, also: impl FnOnce(&FileInfo) -> bool) -> std::io::Result<Option<fs::File>> {
    let file = match open_no_follow(path, write) {
        Ok(file) => file,
        #[cfg(unix)]
        Err(err) if matches!(err.raw_os_error(), Some(libc::ELOOP | libc::EISDIR)) => return Ok(None),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Err(err),
        Err(err) => {
            return match info_of_path(path, false) {
                Ok(info) if !info.is_file || !sole_link(&info) => Ok(None),
                _ => Err(err),
            }
        }
    };
    let info = info_of_file(&file)?;
    Ok((info.is_file && sole_link(&info) && also(&info)).then_some(file))
}

/// Opens `path` never through a link at it, nor waiting on a fifo.
fn open_no_follow(path: &Path, write: bool) -> std::io::Result<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).write(write).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
    }
    #[cfg(windows)]
    {
        windows::open_no_follow(path, write)
    }
}

/// Writes into `to` the blocks of `from`'s first `len` bytes that differ,
/// cuts it there and flushes it. Answers the bytes written.
fn delta_into(from: &fs::File, len: u64, to: &fs::File) -> std::io::Result<u64> {
    let (mut want, mut have) = (vec![0u8; DELTA_CHUNK], vec![0u8; DELTA_CHUNK]);
    let (mut at, mut written) = (0u64, 0u64);
    while at < len {
        let size = ((len - at) as usize).min(DELTA_CHUNK);
        let got = read_full_at(from, &mut want[..size], at)?;
        if got == 0 {
            // Cut shorter meanwhile: what it holds now is what is kept.
            break;
        }
        let there = read_full_at(to, &mut have[..got], at)?;
        if there != got || want[..got] != have[..got] {
            write_all_at(to, &want[..got], at)?;
            written += got as u64;
        }
        at += got as u64;
    }
    to.set_len(at)?;
    to.sync_all()?;
    Ok(written)
}

/// The first 100 bytes of a file (an SQLite database's header), in hex.
///
/// It opens `path` and closes it again: on a live SQLite database of the
/// calling process, call [`header_100b_hex_of_file`] on a descriptor kept
/// open instead.
pub fn header_100b_hex(path: &Path) -> std::io::Result<String> {
    header_100b_hex_of_file(&fs::File::open(path)?)
}

/// [`header_100b_hex`] of a file opened already, read from its start with
/// `pread` (as much as it has, up to 100 bytes): its offset never moves,
/// so a descriptor shared or read again answers the same.
pub fn header_100b_hex_of_file(file: &fs::File) -> std::io::Result<String> {
    let mut head = [0u8; 100];
    let got = read_full_at(file, &mut head, 0)?;
    Ok(head[..got].iter().map(|b| format!("{b:02x}")).collect())
}

/// What tells one state of a file from another without reading it: its
/// device, inode, length, times and SQLite header. A database the hub
/// pinned is taken from its warm copy only if its stamp is the same at the
/// swap as when the copy was made.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileStamp {
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub mtime_sec: i64,
    pub mtime_nsec: i64,
    pub ctime_sec: i64,
    pub ctime_nsec: i64,
    pub header_100b_hex: String,
}

impl FileStamp {
    /// The stamp of the file `path` names (a link followed). It opens the
    /// file and closes it again: on a live SQLite database of the calling
    /// process, call [`FileStamp::of_file`] on a descriptor kept open.
    pub fn of(path: &Path) -> std::io::Result<FileStamp> {
        Self::of_file(&fs::File::open(path)?)
    }

    /// The stamp of a file opened already, all read on its descriptor
    /// (`fstat`, and [`header_100b_hex_of_file`]), which is left open.
    pub fn of_file(file: &fs::File) -> std::io::Result<FileStamp> {
        let info = info_of_file(file)?;
        Ok(FileStamp {
            dev: info.dev,
            ino: info.ino,
            len: info.len,
            mtime_sec: info.mtime.0,
            mtime_nsec: info.mtime.1,
            ctime_sec: info.ctime.0,
            ctime_nsec: info.ctime.1,
            header_100b_hex: header_100b_hex_of_file(file)?,
        })
    }
}

/// A warm snapshot's `warm.json`: the version it is for, and each
/// database it holds a copy of.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WarmManifest {
    pub version: String,
    #[serde(default)]
    pub at: i64,
    #[serde(default)]
    pub files: std::collections::BTreeMap<String, WarmEntry>,
}

/// One database's copy in a warm snapshot.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WarmEntry {
    /// The copy's length and header, as the hub left it.
    pub len: u64,
    pub header_100b_hex: String,
    /// The hub held the database pinned from the copy until it exited.
    #[serde(default)]
    pub pinned: bool,
    /// The live database's stamp when it was pinned.
    #[serde(default)]
    pub stamp: Option<FileStamp>,
}

/// Where the hub copies its databases ahead of the swap to `version`:
/// `<data>/backups/.pre-<version>.warm`.
pub fn warm_dir(data: &Path, version: &str) -> PathBuf {
    data.join("backups").join(format!(".pre-{}.warm", version.trim_start_matches('v')))
}

/// Writes a warm snapshot's `warm.json` whole, flushed to disk.
pub fn write_warm_manifest(dir: &Path, manifest: &WarmManifest) -> std::io::Result<()> {
    write_json(&dir.join(WARM_MANIFEST), &serde_json::to_value(manifest).map_err(std::io::Error::other)?)
}

/// Deletes every warm snapshot (`backups/.pre-*.warm`): left by an update
/// called off, a hub cut short, or a watchdog too old to take them. Each
/// goes aside in one rename first (`.trash-*`), then is deleted. What
/// others put aside is the watchdog's prune's to delete.
///
/// A warm-named folder that is a mount point, or `data` itself or a folder
/// holding it (mounted over the warm name, or reached so through a link),
/// is left as it is, with a word, never deleted through: as is one that
/// cannot be renamed aside (`EBUSY`: a mount point on the same disk), never
/// deleted where it is instead ([`remove_folder_aside`]).
///
/// It waits for a prune under way ([`PRUNE_LOCK`]), no longer than
/// [`PRUNE_WAIT`] nor once it is `called_off`: none is deleted then. One on a
/// thread of its own is to be [`clean_these_warm`].
pub fn clean_stale_warm(data: &Path, called_off: &dyn Fn() -> bool) {
    sweep_warm(data, |_| true, called_off, PRUNE_WAIT);
}

/// A warm snapshot's folder as it was found ([`stale_warm`]): its name and
/// what tells it from another made there since, whatever the clock said
/// then. One written to since (a file made or deleted in it) is another too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarmFolder {
    name: std::ffi::OsString,
    info: FileInfo,
}

impl WarmFolder {
    /// The folder `entry` is, if it has a warm snapshot's name.
    fn of(entry: &fs::DirEntry) -> Option<WarmFolder> {
        let name = entry.file_name();
        is_warm_name(&name.to_string_lossy()).then(|| info_of_path(&entry.path(), false).ok()).flatten().map(|info| WarmFolder { name, info })
    }
}

/// The warm snapshots there now (`backups/.pre-*.warm`): what a sweep on a
/// thread of its own is to delete, looked up before the thread begins, so it
/// never takes one begun meanwhile.
pub fn stale_warm(data: &Path) -> Vec<WarmFolder> {
    fs::read_dir(data.join("backups")).into_iter().flatten().flatten().filter_map(|entry| WarmFolder::of(&entry)).collect()
}

/// [`clean_stale_warm`], of `these` alone, each only while it is still the
/// very folder found.
pub fn clean_these_warm(data: &Path, these: &[WarmFolder]) {
    sweep_warm(data, |warm| is_one_of(these, warm), &|| false, PRUNE_WAIT);
}

/// Whether `entry` is still one of the folders `these` were.
fn is_one_of(these: &[WarmFolder], entry: &fs::DirEntry) -> bool {
    !these.is_empty() && WarmFolder::of(entry).is_some_and(|now| these.contains(&now))
}

/// Deletes the warm snapshots that are `stale` ([`clean_stale_warm`]),
/// waiting for another prune no longer than `wait`.
fn sweep_warm(data: &Path, stale: impl Fn(&fs::DirEntry) -> bool, called_off: &dyn Fn() -> bool, wait: Duration) {
    let backups = data.join("backups");
    let found = || -> Vec<fs::DirEntry> { fs::read_dir(&backups).into_iter().flatten().flatten().filter(|entry| is_warm_name(&entry.file_name().to_string_lossy()) && stale(entry)).collect() };
    // Most often there is none, and nothing to wait for.
    if found().is_empty() {
        return;
    }
    let Some(_one) = prune_within(data, wait, called_off) else { return };
    let mut aside = Vec::new();
    for entry in found() {
        match put_aside(&entry.path(), &[data], |from, to| fs::rename(from, to)) {
            Ok(Some(at)) => aside.push(at),
            Ok(None) => {}
            Err(err) => eprintln!("pill-watchdog: a stale warm snapshot: {err}"),
        }
    }
    for path in aside {
        if let Err(err) = delete_aside(&path, &[data]) {
            eprintln!("pill-watchdog: a stale warm snapshot: {err}");
        }
    }
}

/// Deletes the folder `dir` (a warm snapshot, an old snapshot, what was put
/// aside for deleting) the one way the hub and the watchdog delete one,
/// never a live database's: a link or a file there goes by its name (never
/// what a link names); a folder is put aside in one rename first
/// (`.trash-<name>-<ms>` beside it; `.trash-<ms>` for one named `.trash-*`
/// already, renamed again all the same), then deleted. A folder that is a
/// mount point (on another disk than the folder it is in), or one of `live`
/// or a folder holding one (by device and inode, however reached), is
/// refused and left as it is, before and after the rename; one that cannot
/// be renamed aside (`EBUSY`: a mount point on the same disk) is left too,
/// never deleted where it is. Only the folder itself is looked at, not what
/// is in it. The error says what was left.
pub fn remove_folder_aside(dir: &Path, live: &[&Path]) -> std::io::Result<()> {
    match put_aside(dir, live, |from, to| fs::rename(from, to))? {
        Some(at) => delete_aside(&at, live),
        None => Ok(()),
    }
}

/// The first half of [`remove_folder_aside`], renaming with `rename`:
/// answers where the folder is now, to be deleted ([`delete_aside`]), or
/// `None` once nothing is left to delete (gone already, before or by the
/// rename, as another sweep makes it; or a link or a file, deleted by its
/// name).
///
/// One named `.trash-*` already is renamed again too: a mount point on the
/// same disk shares its device with the folder it is in, so only the
/// rename (`EBUSY`) tells it, never [`kept_folder`].
fn put_aside(path: &Path, live: &[&Path], rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<Option<PathBuf>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(std::io::Error::new(err.kind(), format!("{}: {err}", path.display()))),
    };
    if !meta.is_dir() {
        return remove_name(path).map(|()| None);
    }
    refuse_kept(path, live)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let trash = trash_path(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")), &name);
    match rename(path, &trash) {
        Ok(()) => Ok(Some(trash)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(std::io::Error::new(err.kind(), format!("{} cannot be put aside ({err}): left as it is, never deleted where it is", path.display()))),
    }
}

/// The second half of [`remove_folder_aside`]: deletes what was put aside
/// at `path`, looked at again first (a folder swapped in since is refused
/// as before).
fn delete_aside(path: &Path, live: &[&Path]) -> std::io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(std::io::Error::new(err.kind(), format!("{}: {err}", path.display()))),
    };
    if !meta.is_dir() {
        return remove_name(path);
    }
    refuse_kept(path, live)?;
    match fs::remove_dir_all(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other.map_err(|err| std::io::Error::new(err.kind(), format!("{}: {err}", path.display()))),
    }
}

/// Deletes the name `path` (a file, or a link: never what it names); one
/// gone already is no error.
fn remove_name(path: &Path) -> std::io::Result<()> {
    match remove_link_or_file(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other.map_err(|err| std::io::Error::new(err.kind(), format!("{}: {err}", path.display()))),
    }
}

/// Refused (`InvalidInput`, saying why) when the folder `dir` is never to
/// be deleted ([`kept_folder`]).
fn refuse_kept(dir: &Path, live: &[&Path]) -> std::io::Result<()> {
    match kept_folder(dir, live) {
        Some(why) => Err(invalid(format!("{} is {why}: left as it is, never deleted", dir.display()))),
        None => Ok(()),
    }
}

/// Why the folder `dir` (not a link) is never to be deleted, if it is not:
/// a mount point (on another device than the folder it is in: deleting it
/// would empty what is mounted there), or one of the folders `live` or a
/// folder holding one. Where that cannot be told, it is kept too.
fn kept_folder(dir: &Path, live: &[&Path]) -> Option<String> {
    let parent = dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    match (info_of_path(dir, false), info_of_path(parent, true)) {
        (Ok(here), Ok(above)) if here.dev == above.dev => {}
        (Ok(_), Ok(_)) => return Some("a mount point".into()),
        _ => return Some("a folder that cannot be looked up".into()),
    }
    live.iter().find(|folder| holds_dir(dir, folder)).map(|folder| format!("the live folder {} or holds it", folder.display()))
}

/// Whether `outer` is the folder `inner`, or one `inner` is in (each by
/// device and inode, `inner` followed through links); true where that
/// cannot be told.
fn holds_dir(outer: &Path, inner: &Path) -> bool {
    let Ok(inner) = fs::canonicalize(inner) else { return true };
    let Ok(outer) = info_of_path(outer, true) else { return true };
    inner.ancestors().any(|folder| info_of_path(folder, true).map_or(true, |m| (m.dev, m.ino) == (outer.dev, outer.ino)))
}

/// The warm snapshot `warm` names, if it may be used for the swap to
/// `version`: a folder (not a link) right in `<data>/backups`, named
/// `.pre-<…>.warm`, whose `warm.json` is for that version. Answers where
/// it really is, and its manifest.
pub fn validate_warm(data: &Path, warm: &Path, version: &str) -> Result<(PathBuf, WarmManifest), String> {
    let backups = data.join("backups").canonicalize().map_err(|e| format!("the backups folder: {e}"))?;
    let meta = fs::symlink_metadata(warm).map_err(|e| e.to_string())?;
    if !meta.file_type().is_dir() {
        return Err("not a folder".into());
    }
    let real = warm.canonicalize().map_err(|e| e.to_string())?;
    if real.parent() != Some(backups.as_path()) {
        return Err(format!("not in {}", backups.display()));
    }
    if !real.file_name().and_then(|n| n.to_str()).is_some_and(is_warm_name) {
        return Err("not named .pre-<version>.warm".into());
    }
    let manifest: WarmManifest = serde_json::from_slice(&fs::read(real.join(WARM_MANIFEST)).map_err(|e| format!("{WARM_MANIFEST}: {e}"))?).map_err(|e| format!("{WARM_MANIFEST}: {e}"))?;
    if manifest.version.trim_start_matches('v') != version.trim_start_matches('v') {
        return Err(format!("it is for {}, not {version}", manifest.version));
    }
    Ok((real, manifest))
}

/// Whether a file has no name but the one it was looked up by: a hard
/// link anywhere else (to another database, say) is a second name.
fn sole_link(info: &FileInfo) -> bool {
    info.nlink == 1
}

/// Whether two files' identities are of the very same file (one inode).
fn same_file(a: &FileInfo, b: &FileInfo) -> bool {
    (a.dev, a.ino) == (b.dev, b.ino)
}

/// Whether the warm copy `dst` of a database the hub pinned is surely the
/// database `src` is now: `src` is the very file it pinned, unchanged
/// (every part of its [`FileStamp`]), and the copy is still as the hub left
/// it, a file of its own (never a link, a second name, nor `src` itself)
/// of that length and header, all read on the one descriptor opened.
fn warm_copy_is_whole(src: &Path, dst: &Path, entry: &WarmEntry) -> bool {
    let Some(stamp) = entry.stamp.as_ref() else { return false };
    if !FileStamp::of(src).is_ok_and(|now| now == *stamp) {
        return false;
    }
    let whole = |info: &FileInfo| (info.dev, info.ino) != (stamp.dev, stamp.ino) && info.len == entry.len && info.len == stamp.len;
    let Ok(Some(copy)) = open_own_file(dst, false, whole) else { return false };
    header_100b_hex_of_file(&copy).is_ok_and(|h| h == entry.header_100b_hex && h == stamp.header_100b_hex)
}

/// The variables that name, to the hub the watchdog runs, where it reads a
/// release's folder instead of near its program: the web app
/// (`PILL_HUB_APP`) and the built-in plugins (`PILL_HUB_PLUGINS`). The hub
/// inherits the watchdog's environment, so a swap puts that folder there.
pub const OVERRIDES: &[(&str, &str)] = &[("app", "PILL_HUB_APP"), ("plugins", "PILL_HUB_PLUGINS")];

/// What of a staged release goes where: `(name in the staging folder,
/// path relative to the install folder)`. Only the programs and the
/// release's folders; `LICENSE`, `README.md` and the like stay out. The
/// app and the plugins go where `PILL_HUB_APP` and `PILL_HUB_PLUGINS` say
/// when they are set, read as the hub reads them (a value that is not
/// UTF-8 is unset); see [`plan_with_overrides`]. `data`, the hub's data
/// folder, is one no override may hold.
pub fn plan(install: &Path, staged: &Path, data: Option<&Path>) -> std::io::Result<Vec<(String, String)>> {
    let app = std::env::var("PILL_HUB_APP").ok();
    let plugins = std::env::var("PILL_HUB_PLUGINS").ok();
    plan_with_overrides(install, staged, data, app.as_deref(), plugins.as_deref())
}

/// Where the hub looks for each of a release's folders near its program's
/// folder when no variable names it, first to last, and where one goes
/// when none is there: `crate pill-hub`'s `front::app_near` for the app (a
/// folder with an `index.html`) and `config::plugins_near` for the plugins
/// (any folder). Kept in step with those by a test on each side.
/// Cua Driver's folder goes where pill-node looks for it first
/// (`crate pill-node`'s `cua::discover::candidates`: `../share/pill/cua/`,
/// then `cua/` beside the programs).
pub const SEARCH: &[(&str, &[&str], bool)] = &[
    ("app", &["app", "../share/pill/app", "../Resources/app"], true),
    ("plugins", &["plugins", "../plugins", "../Resources/plugins", "../share/pill/plugins"], false),
    ("cua", &["../share/pill/cua", "cua"], false),
];

/// Where a release's folder `name` goes when no variable names it: the
/// first place the hub would read it from ([`SEARCH`]), else
/// `../share/pill/<name>`, where `install.sh` puts it. A folder the hub
/// looks for in no other place (`harnesses`) stays where the install has
/// it, beside the programs.
pub fn default_place(install: &Path, name: &str) -> String {
    let fallback = format!("../share/pill/{name}");
    match SEARCH.iter().find(|(n, _, _)| *n == name) {
        Some((_, places, needs_index)) => places
            .iter()
            .find(|to| {
                let at = install.join(to);
                if *needs_index {
                    at.join("index.html").is_file()
                } else {
                    at.is_dir()
                }
            })
            .map(|to| (*to).to_owned())
            .unwrap_or(fallback),
        None if install.join(name).is_dir() => name.to_owned(),
        None => fallback,
    }
}

/// [`plan`], with the folders the hub reads its app and its plugins from
/// given, not read from the environment. One unset or empty (whitespace
/// alone) goes where the hub would find it ([`default_place`]). One set is
/// where that folder goes, as an absolute path (a relative one is read
/// from the current folder, which the hub shares): whitespace around it,
/// trailing `/` and `\`, and `.` parts are dropped. Refused
/// (`InvalidInput`, naming the variable and the folder) before anything
/// moves: one that names the root, has a `..` part or no parent; holds
/// the install, the staging or the data folder; is inside the other
/// override or holds it; is a mount point; or sits in a folder this
/// process may not write. A default place outside the install (as
/// `../share/pill/app`) is refused the same way when it is a mount point
/// or sits in a folder this process may not write; one inside it, only
/// when it is a mount point. `install` must be canonical: whether a
/// default place is outside it is read lexically, folding its `..` parts
/// ([`outside_install`]).
pub fn plan_with_overrides(install: &Path, staged: &Path, data: Option<&Path>, app: Option<&str>, plugins: Option<&str>) -> std::io::Result<Vec<(String, String)>> {
    let mut targets: Vec<(&str, &str, String)> = Vec::new();
    for ((name, var), given) in OVERRIDES.iter().zip([app, plugins]) {
        if let Some(target) = override_target(var, given, install, staged, data)? {
            let real = |p: &str| Path::new(p).canonicalize().unwrap_or_else(|_| PathBuf::from(p));
            if let Some((_, other, theirs)) = targets.iter().find(|(_, _, t)| {
                let (a, b) = (Path::new(t), Path::new(&target));
                let (ra, rb) = (real(t), real(&target));
                a.starts_with(b) || b.starts_with(a) || ra.starts_with(&rb) || rb.starts_with(&ra)
            }) {
                return Err(invalid(format!("{var} ({target}) and {other} ({theirs}) are the same folder or one holds the other; each swap would move the other's")));
            }
            targets.push((name, var, target));
        }
    }
    let mut out = Vec::new();
    let mut names: Vec<String> = fs::read_dir(staged)?.flatten().filter_map(|e| e.file_name().to_str().map(str::to_owned)).filter(|n| !n.starts_with('.')).collect();
    names.sort();
    for name in names {
        let path = staged.join(&name);
        let program = name.strip_suffix(".exe").unwrap_or(&name);
        // As it is itself, never what a link names: a release holds none at
        // its top, and one would be swapped in for what it points at.
        let kind = fs::symlink_metadata(&path)?.file_type();
        if BINARIES.contains(&program) && kind.is_file() {
            out.push((name.clone(), name));
        } else if SHARED.contains(&name.as_str()) && kind.is_dir() {
            let to = match targets.iter().find(|(n, _, _)| *n == name) {
                Some((_, _, target)) => target.clone(),
                None => {
                    let to = default_place(install, &name);
                    let (what, fix) = (format!("the {name} folder's default place"), default_place_fix(&name));
                    // Checked as an override is: an unwritable
                    // `<install>/../plugins` refuses here, not half way.
                    // One inside the install is the install's own to
                    // write, but a mount point there cannot move aside
                    // either.
                    match outside_install(install, &to) {
                        Some(at) => {
                            if let Some(parent) = at.parent() {
                                may_swap_at(&what, &at, parent, &fix)?;
                            }
                        }
                        None => not_a_mount_point(&what, &install.join(&to), install, &fix)?,
                    }
                    to
                }
            };
            out.push((name, to));
        }
    }
    Ok(out)
}

/// Where the staged [`NODE_APP`] goes, as [`plan`] says the rest: over `app`,
/// the installed one the request names, its path written plainly (no `/` after
/// it and no `.` in it: the system would follow a link named so, and
/// `<app>.prev` would be a name inside the app). Refused (`InvalidInput`) before
/// anything moves: one that is not the whole path of a real folder of that
/// name (a link would be renamed, and the app it names left as it is); holds
/// the install, the staging or the data folder; is in, or holds, what
/// `planned` moves; is a mount point, or sits in a folder this process may
/// not write; or a staged one that is no app with the node's program.
fn plan_node_app(install: &Path, staged: &Path, data: &Path, app: &str, planned: &[(String, String)]) -> std::io::Result<(String, String)> {
    use std::path::Component;
    let plain: PathBuf = Path::new(app.trim_end_matches(['/', '\\']))
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();
    let at = plain.as_path();
    let refused = |why: &str| Err(invalid(format!("the node's app ({app}) {why}")));
    if !at.is_absolute() || at.components().any(|c| c == Component::ParentDir) || at.file_name().is_none_or(|name| name != NODE_APP) {
        return refused(&format!("is not the whole path of a {NODE_APP}"));
    }
    if !fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir()) {
        return refused("is not a folder of its own");
    }
    let new = staged.join(NODE_APP);
    if !fs::symlink_metadata(&new).is_ok_and(|meta| meta.is_dir()) || !fs::symlink_metadata(new.join(NODE_APP_PROGRAM)).is_ok_and(|meta| meta.is_file()) {
        return refused(&format!("has no new one: the release's {NODE_APP} holds no {NODE_APP_PROGRAM}"));
    }
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let here = real(at);
    for (what, inside) in [("the install folder", install), ("the staging folder", staged), ("the hub's data folder", data)] {
        if real(inside).starts_with(&here) {
            return refused(&format!("is or holds {what} ({})", inside.display()));
        }
    }
    for (name, to) in planned {
        let other = real(&install.join(to));
        if here.starts_with(&other) || other.starts_with(&here) {
            return refused(&format!("and where the release's {name} goes ({}) are the same folder or one holds the other", other.display()));
        }
    }
    let Some(parent) = at.parent() else { return refused("has no folder") };
    may_swap_at("the node's app", at, parent, "mount its volume a folder above")?;
    Ok((NODE_APP.to_owned(), at.display().to_string()))
}

/// What to do when release folder `name`'s default place is a mount
/// point: name another folder with its variable ([`OVERRIDES`]), or, for
/// one no variable moves, mount above it.
fn default_place_fix(name: &str) -> String {
    match OVERRIDES.iter().find(|(n, _)| *n == name) {
        Some((_, var)) => format!("set {var} to a folder inside it"),
        None => "mount its volume a folder above, so the folder is a plain one".to_owned(),
    }
}

fn invalid(why: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, why)
}

/// The same error, with what was being done when it came.
fn while_doing(err: std::io::Error, what: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(err.kind(), format!("{what}: {err}"))
}

/// Whether this process may make and remove entries in the folder `dir`
/// (write and search, by its effective ids, as a rename checks).
///
/// On Windows, a file of its own made there and removed again: the folder's
/// access list says what its read-only bit does not.
#[cfg(windows)]
fn may_write(dir: &Path) -> bool {
    windows::may_write(dir)
}

/// Whether this process may make and remove entries in the folder `dir`
/// (write and search, by its effective ids, as a rename checks).
#[cfg(unix)]
fn may_write(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: a NUL-terminated path that outlives the call.
    unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), libc::W_OK | libc::X_OK, libc::AT_EACCESS) == 0 }
}

/// The absolute folder `given` names for `var`, as [`plan_with_overrides`]
/// says; `None` when it is unset or empty.
fn override_target(var: &str, given: Option<&str>, install: &Path, staged: &Path, data: Option<&Path>) -> std::io::Result<Option<String>> {
    use std::path::Component;
    let Some(given) = given.map(str::trim).filter(|g| !g.is_empty()) else { return Ok(None) };
    let trimmed = given.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(invalid(format!("{var} names the root ({given:?}); the hub's folder must be one of its own")));
    }
    let path = Path::new(trimmed);
    if path.components().any(|c| c == Component::ParentDir) {
        return Err(invalid(format!("{var} has a `..` in it ({given:?}); name the folder plainly")));
    }
    let absolute = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
    // `components` drops `.` parts and doubled `/`, so `<to>.prev` sits
    // beside the folder, never inside it.
    let clean: PathBuf = absolute.components().filter(|c| *c != Component::CurDir).collect();
    let (Some(parent), Some(_)) = (clean.parent(), clean.file_name()) else {
        return Err(invalid(format!("{var} names no folder of its own ({given:?})")));
    };
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let resolved = real(&clean);
    let holders = [("the install folder", Some(install)), ("the staging folder", Some(staged)), ("the hub's data folder", data)];
    for (what, inside) in holders.into_iter().filter_map(|(what, inside)| Some((what, inside?))) {
        if real(inside).starts_with(&resolved) || inside.starts_with(&clean) {
            return Err(invalid(format!("{var} ({}) is or holds {what} ({}); the swap would move it", clean.display(), inside.display())));
        }
    }
    may_swap_at(var, &clean, parent, "name a folder inside it")?;
    let text = clean.to_str().ok_or_else(|| invalid(format!("{var} is not UTF-8")))?;
    Ok(Some(text.to_owned()))
}

/// Whether the swap may rename the folder `at` (in `parent`) aside and put
/// the new one there; refused (`InvalidInput`, naming `what` and `at`,
/// then `fix` for a mount point) before anything moves when it may not.
fn may_swap_at(what: &str, at: &Path, parent: &Path, fix: &str) -> std::io::Result<()> {
    not_a_mount_point(what, at, parent, fix)?;
    // The folder is renamed aside and the new one put there: its parent
    // (or, while that is not there yet, the nearest folder above it that
    // is, where it will be made) must be writable.
    let writable_at = parent.ancestors().find(|dir| dir.exists()).unwrap_or(parent);
    if !may_write(writable_at) {
        return Err(invalid(format!("{what} ({}): its folder {} is not writable by the watchdog; the swap could not move it", at.display(), writable_at.display())));
    }
    Ok(())
}

/// Refused (`InvalidInput`, naming `what` and `at`, then `fix`) when the
/// folder `at` (in `parent`) is a mount point: one cannot be renamed aside
/// (`EBUSY`); a link to one can.
fn not_a_mount_point(what: &str, at: &Path, parent: &Path, fix: &str) -> std::io::Result<()> {
    if let (Ok(here), Ok(here_info), Ok(above)) = (fs::symlink_metadata(at), info_of_path(at, false), info_of_path(parent, true)) {
        if !here.file_type().is_symlink() && here_info.dev != above.dev {
            return Err(invalid(format!("{what} ({}) is a mount point; the swap renames the folder, so {fix}", at.display())));
        }
    }
    Ok(())
}

/// The folder `to` (relative to `install`, as [`default_place`] says)
/// names, with its `..` parts taken back lexically; `Some` only when it is
/// outside `install`. `install` is the canonical folder the swap is made
/// in, so no link sits under a `..`.
fn outside_install(install: &Path, to: &str) -> Option<PathBuf> {
    use std::path::Component;
    let mut at = install.to_path_buf();
    for part in Path::new(to).components() {
        match part {
            Component::ParentDir => {
                at.pop();
            }
            Component::CurDir => {}
            other => at.push(other),
        }
    }
    (!at.starts_with(install)).then_some(at)
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    if path.is_dir() && !path.is_symlink() {
        fs::remove_dir_all(path)
    } else if path.exists() || path.is_symlink() {
        remove_link_or_file(path)
    } else {
        Ok(())
    }
}

/// Whether `name`, as [`plan_node_app`] gives one, is the node's app.
fn is_node_app(name: &str) -> bool {
    Path::new(name).file_name().is_some_and(|name| name == NODE_APP)
}

/// Takes what a swap put at `at` out of the way of the old one coming back:
/// removed, but for the node's app, which a node the failed hub let go of
/// may still run in ([`NODE_APP`]). That is renamed to `<app>.failed`.
fn set_aside(name: &str, at: &Path) -> std::io::Result<()> {
    if !is_node_app(name) || fs::symlink_metadata(at).is_err() {
        return remove_any(at).map_err(|e| while_doing(e, format_args!("removing {}", at.display())));
    }
    let failed = at.with_file_name(format!("{NODE_APP}.failed"));
    remove_any(&failed).map_err(|e| while_doing(e, format_args!("removing {}", failed.display())))?;
    fs::rename(at, &failed).map_err(|e| while_doing(e, format_args!("moving {} aside to {}", at.display(), failed.display())))
}

/// Tells LaunchServices of the app now at each of `names` that is the
/// node's, so macOS ties `dev.pill.node` and what it was granted to that one
/// (as `pill-node` does after its own swap). Not waited for, and nothing
/// hangs on it: macOS finds the app by itself, later.
fn refresh_launch_services(names: &[String]) {
    const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    if !cfg!(target_os = "macos") {
        return;
    }
    for app in names.iter().filter(|name| is_node_app(name)) {
        match Command::new(LSREGISTER).arg("-f").arg(app).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(mut child) => {
                spawn_quiet(move || child.wait());
            }
            Err(err) => eprintln!("pill-watchdog: LaunchServices was not told of {app}: {err}"),
        }
    }
}

/// Removes the name `path`: a file, or a link (never what it names). On
/// Windows a folder's link (a directory symbolic link, a junction) is
/// removed as the folder entry it is.
fn remove_link_or_file(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    if windows::is_dir_link(path) {
        return fs::remove_dir(path);
    }
    fs::remove_file(path)
}

/// Moves `from` to `at` with one `rename`. Across disks (`EXDEV`: a folder
/// `PILL_HUB_APP` or `PILL_HUB_PLUGINS` names on another disk than the
/// install), it is copied whole to `<at>.incoming` beside `at` first, and
/// that is renamed into place, so `at` is never there by halves. What is
/// left of `from` goes with the staging folder.
fn move_in(from: &Path, at: &Path, rename: impl Fn(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    match rename(from, at) {
        Err(err) if cross_device(&err) => {
            let name = at.file_name().ok_or_else(|| invalid(format!("{} names no file", at.display())))?;
            let incoming = at.with_file_name(format!("{}.incoming", name.to_string_lossy()));
            remove_any(&incoming)?;
            let copied = copy_tree(from, &incoming).and_then(|()| rename(&incoming, at));
            if copied.is_err() {
                let _ = remove_any(&incoming);
            }
            copied
        }
        other => other,
    }
}

/// Copies a file, a folder with all it holds, or a link (as a link).
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(fs::read_link(from)?, to)
        }
        #[cfg(windows)]
        {
            windows::symlink_like(from, &fs::read_link(from)?, to)
        }
    } else if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::set_permissions(to, meta.permissions())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

/// Why [`swap_planned`] did not make a swap.
#[derive(Debug)]
pub struct SwapError {
    /// What could not be done.
    pub why: std::io::Error,
    /// Why what had moved by then did not all go back ([`unswap`]). None
    /// where it did, or nothing had moved.
    pub not_back: Option<std::io::Error>,
}

impl From<std::io::Error> for SwapError {
    fn from(why: std::io::Error) -> Self {
        Self { why, not_back: None }
    }
}

impl std::fmt::Display for SwapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.why)?;
        match &self.not_back {
            Some(err) => write!(f, " (and what had moved did not all go back: {err})"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for SwapError {}

/// Puts the programs and folders of `staged` where `planned` says
/// ([`plan`], with the data folder, or [`plan_with_overrides`]), keeping
/// what was there as `<name>.prev`. One rename each, on the same disk
/// (else a copy beside it first; see `move_in`). `before` is told what
/// will move, before the first rename, so it can be written down and
/// undone after a stop half way. One that fails half way is undone here,
/// and its error says whether all of it was.
pub fn swap_planned(install: &Path, staged: &Path, planned: Vec<(String, String)>, before: impl FnOnce(&[String], &[String]) -> std::io::Result<()>) -> Result<(Vec<String>, Vec<String>), SwapError> {
    swap_planned_with(install, staged, planned, before, unswap)
}

/// [`swap_planned`], one that fails half way undone by `undo` ([`unswap`]).
fn swap_planned_with(
    install: &Path,
    staged: &Path,
    planned: Vec<(String, String)>,
    before: impl FnOnce(&[String], &[String]) -> std::io::Result<()>,
    undo: impl FnOnce(&Path, &[String], &[String]) -> std::io::Result<()>,
) -> Result<(Vec<String>, Vec<String>), SwapError> {
    // Old `.prev` from the swap before go first, so after a stop any
    // `.prev` there is one this swap made.
    // So is a `.incoming` a copy across disks left when it was stopped, and
    // the node's app a rollback set aside.
    for (_, to) in &planned {
        let failed = is_node_app(to).then(|| format!("{to}.failed"));
        for left in [format!("{to}.prev"), format!("{to}.incoming")].into_iter().chain(failed) {
            let left = install.join(left);
            remove_any(&left).map_err(|e| while_doing(e, format_args!("removing {}", left.display())))?;
        }
    }
    let (mut swapped, mut added) = (Vec::new(), Vec::new());
    for (_, to) in &planned {
        // A link counts as there even when what it names is not: a
        // dangling one is set aside as `<to>.prev` and put back, never
        // taken for new and removed on the way back.
        if fs::symlink_metadata(install.join(to)).is_ok() {
            swapped.push(to.clone());
        } else {
            added.push(to.clone());
        }
    }
    before(&swapped, &added)?;
    for (from, to) in &planned {
        let (from, at) = (staged.join(from), install.join(to));
        let moved = (|| {
            if swapped.contains(to) {
                let prev = install.join(format!("{to}.prev"));
                fs::rename(&at, &prev).map_err(|e| while_doing(e, format_args!("moving {} aside to {}", at.display(), prev.display())))?;
            } else if let Some(dir) = at.parent() {
                fs::create_dir_all(dir).map_err(|e| while_doing(e, format_args!("making {}", dir.display())))?;
            }
            move_in(&from, &at, |a, b| fs::rename(a, b)).map_err(|e| while_doing(e, format_args!("moving {} to {}", from.display(), at.display())))
        })();
        if let Err(why) = moved {
            // Half-done: what was moved goes back before the error is said.
            return Err(SwapError { why, not_back: undo(install, &swapped, &added).err() });
        }
    }
    Ok((swapped, added))
}

/// Puts the `.prev` files back; the node's app they take the place of is
/// kept aside ([`set_aside`]), the rest is removed. One that fails does not stop the rest: all
/// that can go back does (the old hub, whatever became of the app), and the
/// error names each file or folder that did not.
pub fn unswap(install: &Path, swapped: &[String], added: &[String]) -> std::io::Result<()> {
    let mut failed: Vec<std::io::Error> = added.iter().filter_map(|name| set_aside(name, &install.join(name)).err()).collect();
    for name in swapped {
        let prev = install.join(format!("{name}.prev"));
        // A link kept aside counts, whether or not what it names is there.
        if !prev.exists() && !prev.is_symlink() {
            continue;
        }
        let now = install.join(name);
        let back = set_aside(name, &now).and_then(|()| fs::rename(&prev, &now).map_err(|e| while_doing(e, format_args!("moving {} back to {}", prev.display(), now.display()))));
        failed.extend(back.err());
    }
    // One error that says them all, of the first one's kind.
    match failed.first() {
        Some(first) => Err(std::io::Error::new(first.kind(), failed.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))),
        None => Ok(()),
    }
}

/// What the clients' address says on `/healthz` while no hub answers it.
/// While the hub keeps crashing before it is healthy, the phase is
/// `crashed`, unless the run now is migrating (then its step shows).
/// `part`, `detail` and `phase_elapsed_ms` are the run now's (or the last
/// one's, while waiting to start again); `last_phase` and `last_error`
/// how the last run ended; `next_retry_ms` how long until the next start,
/// while waiting for it.
pub fn holding_health(said: &Said, crashes: &Crashes) -> Value {
    let phase = if said.phase == "healthy" {
        "updating"
    } else if crashes.count > 0 && said.phase != "migrating_schema" {
        "crashed"
    } else {
        said.phase.as_str()
    };
    json!({
        "ok": false,
        "phase": phase,
        "step": said.step,
        "total": said.total,
        "lines": said.lines,
        "holding": true,
        "crash_count": crashes.count,
        "last_exit": crashes.last_exit,
        "part": said.part,
        "detail": said.detail,
        "phase_elapsed_ms": said.phase_since.elapsed().as_millis() as u64,
        "last_phase": crashes.last_phase,
        "last_error": crashes.last_error,
        "next_retry_ms": crashes.next_retry_at.map(|at| at.saturating_sub(now_ms()).max(0)),
        "known_good": crashes.known_good,
    })
}

/// Answers one connection on the clients' address while no hub does.
fn hold(mut stream: TcpStream, said: &Mutex<Said>, crashes: &Mutex<Crashes>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_nonblocking(false);
    let mut buf = Vec::new();
    let mut byte = [0u8; 512];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        match stream.read(&mut byte) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&byte[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let answer = holding_answer(&head, || {
        let said = said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let crashes = crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        holding_health(&said, &crashes)
    });
    let _ = stream.write_all(answer.as_bytes());
    let _ = stream.flush();
}

/// The paths of the clients' address any origin may read while the
/// watchdog holds it, as the hub's own answers allow: a screen probing a
/// way to its hub reads `/pill.json` and `/healthz` from its own origin.
const HOLDING_PUBLIC: [&str; 2] = ["/pill.json", "/healthz"];

/// The whole answer to the request whose head is `head` while no hub
/// answers: `/healthz` and `/pill.json` readable from any origin (and a
/// preflight before them answered), never with credentials; anything else
/// the holding page. `health` is asked only when it is said.
pub fn holding_answer(head: &str, health: impl FnOnce() -> Value) -> String {
    let mut words = head.split_whitespace();
    let method = words.next().unwrap_or("GET");
    let target = words.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let public = HOLDING_PUBLIC.contains(&path);
    if method == "OPTIONS" && public {
        return "HTTP/1.1 204 No Content\r\naccess-control-allow-origin: *\r\naccess-control-allow-methods: GET, HEAD\r\naccess-control-allow-headers: *\r\naccess-control-max-age: 600\r\nallow: GET, HEAD, OPTIONS\r\ncache-control: no-store\r\nconnection: close\r\n\r\n".to_owned();
    }
    let path = target;
    // The page and `/healthz` say the same phase: the page's script reloads
    // it whenever they do not agree.
    let health = health();
    let (kind, body) = if path.starts_with("/healthz") {
        ("application/json", health.to_string())
    } else if path.starts_with("/pill.json") {
        ("application/json", json!({ "url": "/", "restarting": true }).to_string())
    } else {
        ("text/html; charset=utf-8", if health["phase"] == "rolled_back" { ROLLED_BACK_PAGE } else { HOLDING_PAGE }.to_owned())
    };
    let cors = if public { "access-control-allow-origin: *\r\n" } else { "" };
    format!(
        "HTTP/1.1 503 Service Unavailable\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: no-store\r\nretry-after: 1\r\n{cors}connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Answers the clients' address whenever `serving` is set and the address
/// is held (on Windows, not while a hub has it).
fn holding(listener: Arc<Mutex<Option<TcpListener>>>, serving: Arc<AtomicBool>, said: Arc<Mutex<Said>>, crashes: Arc<Mutex<Crashes>>) {
    spawn_quiet(move || loop {
        if !serving.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        let accepted = match listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            Some(listener) => listener.accept(),
            None => Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
        };
        match accepted {
            Ok((stream, _)) => {
                let (said, crashes) = (said.clone(), crashes.clone());
                spawn_quiet(move || hold(stream, &said, &crashes));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(15)),
        }
    });
}

/// What tells one file of a program from another of the same version: its
/// size, inode and time. A deploy puts a new one in place by a rename, so
/// a new build is a new inode.
fn program_id(program: &Path) -> Option<Value> {
    let info = info_of_path(program, true).ok()?;
    Some(json!({ "size": info.len, "ino": info.ino, "mtime": info.mtime.0, "mtime_nsec": info.mtime.1 }))
}

/// Asks `/healthz` on the clients' address.
pub fn healthz(address: &str) -> Option<Value> {
    let mut stream = TcpStream::connect_timeout(&address.parse().ok()?, Duration::from_secs(3)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").ok()?;
    let mut all = Vec::new();
    stream.read_to_end(&mut all).ok()?;
    let text = String::from_utf8_lossy(&all);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let mut value: Value = serde_json::from_str(body).ok()?;
    value["status"] = json!(head.split_whitespace().nth(1)?.parse::<u16>().ok()?);
    Some(value)
}

/// How one run of the hub ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// `healthy`: it was healthy (and through its probation, if on one).
    /// `during_gateway`: it was through its own probation and ended in its
    /// gateway's, so not `healthy` (the update is rolled back) but not
    /// "before it was healthy" either.
    Exited { code: Option<i32>, signal: Option<i32>, healthy: bool, during_gateway: bool },
    /// It said nothing for the stall window, in this phase and part.
    Stalled { phase: String, part: Option<String> },
    /// It said healthy, and `/healthz` did not, at the end of probation.
    Unhealthy { said: String },
}

impl Ended {
    pub fn why(&self) -> String {
        match self {
            Ended::Exited { code: Some(code), during_gateway: true, .. } => format!("it exited ({code}) during the gateway's probation"),
            Ended::Exited { signal: Some(sig), during_gateway: true, .. } => format!("it was killed (signal {sig}) during the gateway's probation"),
            Ended::Exited { code: Some(code), healthy: false, .. } => format!("it exited ({code}) before it was healthy"),
            Ended::Exited { signal: Some(sig), healthy: false, .. } => format!("it was killed (signal {sig}) before it was healthy"),
            Ended::Exited { code, signal, .. } => format!("it exited ({})", code.or(*signal).unwrap_or(-1)),
            Ended::Stalled { phase, part: Some(part) } => format!("it said nothing for too long while {phase}:{part}"),
            Ended::Stalled { phase, part: None } => format!("it said nothing for too long while {phase}"),
            Ended::Unhealthy { said } => format!("/healthz said {said}"),
        }
    }

    /// The short fixed words `/healthz` says for it: `exit 1`, `signal 9`,
    /// `stalled`, `unhealthy`.
    pub fn short(&self) -> String {
        match self {
            Ended::Exited { code: Some(code), .. } => format!("exit {code}"),
            Ended::Exited { signal: Some(sig), .. } => format!("signal {sig}"),
            Ended::Exited { .. } => "exit".into(),
            Ended::Stalled { .. } => "stalled".into(),
            Ended::Unhealthy { .. } => "unhealthy".into(),
        }
    }
}

/// The last line of JSON a self-check said on `out`, once it has ended, for
/// [`version_of`]. As with the hub's status pipe, the program's end is no
/// sure end of its output: what it started may hold it open and live on,
/// which is never waited for ([`LAST_LINES`] at most).
#[cfg(unix)]
fn self_check_said(out: std::process::ChildStdout) -> Option<Vec<u8>> {
    let mut last = None;
    read_lines(out, None, &OnceLock::from(Instant::now() + LAST_LINES), |line| keep_json(&mut last, line));
    last
}

/// On Windows, where a read cannot be given up, only what is on the pipe by
/// now is read. That is all the program said: it has ended, and nothing it
/// wrote was still on its way. As on Unix, one that says more than a pipe
/// holds does not end, and is given up on.
#[cfg(windows)]
fn self_check_said(mut out: std::process::ChildStdout) -> Option<Vec<u8>> {
    let mut said = vec![0; windows::waiting_in(&out).ok()?];
    out.read_exact(&mut said).ok()?;
    let mut last = None;
    for line in said.split(|byte| *byte == b'\n') {
        keep_json(&mut last, line);
    }
    last
}

/// Keeps `line` as the `last` one when it is a JSON object's.
fn keep_json(last: &mut Option<Vec<u8>>, line: &[u8]) {
    if line.trim_ascii_start().starts_with(b"{") {
        *last = Some(line.to_vec());
    }
}

/// What a `pill-hub` program says it is (`pill-hub self-check`), or None
/// when it does not answer within 30 seconds or the watchdog is told to
/// stop meanwhile. Something it leaves running with its output open is not
/// waited for. The self-check gets the watchdog's environment: with
/// `PILL_APP_VERSION` set (the desktop app's bundle) it says that version,
/// not its build's.
pub fn version_of(program: &Path) -> Option<String> {
    let mut child = Command::new(program).arg("self-check").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let out = child.stdout.take();
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < until && !stopping() => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let said: Value = serde_json::from_slice(&self_check_said(out?)?).ok()?;
    said["version"].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned)
}

pub struct Watchdog {
    pub options: Options,
    /// The clients' address, held: handed to each hub on Unix, answered
    /// meanwhile by [`holding`].
    #[cfg(unix)]
    listener: TcpListener,
    /// The clients' address, held while no hub has it: Windows hands no
    /// socket on to a child, so it is let go just before a hub starts (the
    /// hub binds it itself) and taken again once that hub has ended.
    #[cfg(windows)]
    listener: Arc<Mutex<Option<TcpListener>>>,
    /// The address bound first (its port fixed, even for `:0`): the one
    /// every hub is given and taken again.
    address: String,
    serving: Arc<AtomicBool>,
    said: Arc<Mutex<Said>>,
    crashes: Arc<Mutex<Crashes>>,
    /// The hub running now was passed a reload's SIGHUP.
    reloading: AtomicBool,
    /// The hub running now was killed for draining too long for a reload.
    reload_killed: AtomicBool,
    /// The hub running now said, on probation, that it started a new
    /// gateway in place of the one the update replaces: a rollback stops
    /// it, so the old hub starts its own, and the next hub on probation
    /// watches it (kept as [`Pending::gateway_entered`]).
    gateway_replaced: AtomicBool,
    /// When the last run ended, and when it first said `updating` in it.
    last_exit: Mutex<Option<(Instant, Option<Instant>)>>,
    /// The swap under way, timed from the old hub saying `updating` to the
    /// new one healthy.
    swap_clock: Mutex<Option<SwapClock>>,
    /// Its standard output and error, which the hub inherits: followed to
    /// the fresh file once the hub has moved them aside (`.old`), before
    /// each start ([`pill_stdio_log::Watch::follow`]).
    #[cfg(unix)]
    stdio: Mutex<pill_stdio_log::Watch>,
    /// Its own program, and a new one put in its place ([`reexec`]).
    #[cfg(unix)]
    own: reexec::Own,
    /// Held while the watchdog runs: one per hub folder.
    _lock: fs::File,
}

/// How long each phase of a swap took ([`Watchdog::swap_to`] on): said
/// once the new hub is healthy, and kept in `last.json` once it is through
/// its probation (`timings`).
#[derive(Clone, Debug)]
struct SwapClock {
    to: String,
    /// The old hub saying `updating` to its exit: its drain. 0 when it said
    /// none.
    stop_ms: u64,
    snapshot_ms: u64,
    method: &'static str,
    copied_bytes: u64,
    reused_bytes: u64,
    /// When the old hub exited.
    exited: Instant,
    /// When the snapshot was done.
    snapshot_done: Instant,
    /// When the new hub was started first.
    spawned: Option<Instant>,
    /// What it all came to, once the new hub said `healthy`.
    timings: Option<Value>,
}

fn millis_of(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Takes `<data>/watchdog.lock`, or says which watchdog holds it.
fn lock(data: &Path) -> std::io::Result<fs::File> {
    fs::create_dir_all(data)?;
    let file = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(data.join("watchdog.lock"))?;
    // `flock` on Unix, `LockFileEx` on Windows: held for as long as the
    // file is open.
    if let Err(err) = file.try_lock() {
        if let fs::TryLockError::Error(err) = err {
            return Err(err);
        }
        let held = fs::read(data.join("watchdog.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["pid"].as_i64());
        return Err(std::io::Error::other(format!(
            "another pill-watchdog runs for {}{}",
            data.display(),
            held.map(|pid| format!(" (process {pid})")).unwrap_or_default()
        )));
    }
    Ok(file)
}

/// What a start begins with: what the program this process ran before held,
/// where it ran this one in its place ([`reexec`]).
struct Begun {
    #[cfg(unix)]
    own: reexec::Own,
    lock: Option<fs::File>,
    listener: Option<TcpListener>,
}

impl Watchdog {
    /// Takes the hub's folder and binds the clients' address. Nothing is
    /// served until [`Watchdog::run`]. Where a watchdog ran this program in
    /// its place, both are the ones it held, and its hub is taken over
    /// ([`reexec`]).
    pub fn bind(options: Options) -> std::io::Result<Watchdog> {
        #[cfg(unix)]
        let begun = reexec::begin(&options);
        #[cfg(windows)]
        let begun = Begun { lock: None, listener: None };
        Watchdog::bind_with(options, begun)
    }

    fn bind_with(options: Options, begun: Begun) -> std::io::Result<Watchdog> {
        let lock = match begun.lock {
            Some(lock) => lock,
            None => lock(&options.data)?,
        };
        let listener = match begun.listener {
            Some(listener) => listener,
            None => TcpListener::bind(&options.clients).map_err(|e| std::io::Error::new(e.kind(), format!("the clients' address {}: {e}", options.clients)))?,
        };
        listener.set_nonblocking(true)?;
        let address = listener.local_addr().map(|a| a.to_string()).unwrap_or_default();
        #[cfg(windows)]
        let listener = Arc::new(Mutex::new(Some(listener)));
        let watchdog = Watchdog { options, listener, address, serving: Arc::new(AtomicBool::new(true)), said: Arc::default(), crashes: Arc::default(), reloading: AtomicBool::new(false), reload_killed: AtomicBool::new(false), gateway_replaced: AtomicBool::new(false), last_exit: Mutex::new(None), swap_clock: Mutex::new(None), _lock: lock,
            #[cfg(unix)]
            stdio: Mutex::new(pill_stdio_log::Watch::new("pill-watchdog", &[libc::STDOUT_FILENO, libc::STDERR_FILENO])),
            #[cfg(unix)]
            own: begun.own,
        };
        #[cfg(unix)]
        if let Some(hub) = watchdog.own.hub() {
            // It is healthy, and has its address: a stop held back until now
            // is passed to it. One that has ended is neither.
            CHILD.store(hub as i32, Ordering::SeqCst);
            watchdog.serving.store(false, Ordering::SeqCst);
            watchdog.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hear(&json!({ "phase": "healthy" }), Instant::now());
        }
        #[allow(unused_mut)]
        let mut info = json!({ "pid": std::process::id(), "clients": watchdog.address(), "parent": watchdog.options.parent, "features": FEATURES, "at": now_ms() });
        #[cfg(unix)]
        {
            // The file it runs, where a release replaces it, and how many
            // this process ran before: whether the one on disk is taken up.
            let (program, execs) = watchdog.own.said();
            info["program"] = json!(program);
            info["execs"] = json!(execs);
        }
        if let Err(err) = write_json(&watchdog.options.data.join("watchdog.json"), &info) {
            eprintln!("pill-watchdog: watchdog.json: {err}");
        }
        Ok(watchdog)
    }

    pub fn address(&self) -> String {
        self.address.clone()
    }

    /// The hub keeps the files its output goes to (launchd's
    /// `pill-hub.out.log`, `pill-hub.err.log`, which it inherits from here)
    /// bounded: past its limit it moves one to `.old` and opens a fresh one
    /// for itself. This process is left on `.old`, and a hub started from
    /// here would be too: on a file no one moves again, which grows with no
    /// end. So before each start the watchdog follows its own to the fresh
    /// file, and the hub is handed that.
    #[cfg(unix)]
    fn follow_stdio(&self) {
        let followed = self.stdio.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).follow();
        // `writeln!`, not `eprintln!`: a full disk or a broken stderr must
        // not panic the start of the hub.
        let mut stderr = std::io::stderr();
        for (path, done) in followed {
            let _ = match done {
                Ok(_) => writeln!(stderr, "pill-watchdog: {} was moved aside by the hub; writing to the fresh one", path.display()),
                Err(err) => writeln!(stderr, "pill-watchdog: {} was moved aside by the hub; the fresh one could not be opened: {err}", path.display()),
            };
        }
    }

    fn hub_program(&self) -> PathBuf {
        self.options.install.join(hub_file_name())
    }

    /// Starts the hub once with a status pipe, its write end handed on
    /// (`PILL_HUB_STATUS_HANDLE`), in a process group of its own (a stop is
    /// passed to it as Ctrl+Break). The clients' address is let go first
    /// for the hub to bind ([`Watchdog::hold_again`] takes it back).
    #[cfg(windows)]
    fn spawn(&self) -> std::io::Result<(Child, StatusPipe)> {
        use std::os::windows::process::CommandExt;
        let (read, write) = windows::status_pipe()?;
        let mut command = Command::new(self.hub_program());
        command
            .arg("run")
            .args(&self.options.hub_args)
            .env("PILL_HUB_DATA", &self.options.data)
            .env("PILL_HUB_CLIENTS", self.address())
            .env("PILL_HUB_INSTALL_DIR", &self.options.install)
            .env("PILL_HUB_STATUS_HANDLE", windows::handle_value(&write).to_string())
            .env(WATCHDOG_FEATURES_ENV, FEATURES.join(","))
            .stdin(Stdio::null())
            .creation_flags(windows::CREATE_NEW_PROCESS_GROUP);
        drop(self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take());
        let spawned = command.spawn();
        // The write end is the child's now; ours is closed.
        drop(write);
        match spawned {
            Ok(child) => Ok((child, read)),
            Err(err) => {
                self.hold_again();
                Err(err)
            }
        }
    }

    /// Takes the clients' address back once no hub has it, and answers it
    /// again. A few tries, a moment apart: the hub's socket may take one to
    /// close.
    #[cfg(windows)]
    fn hold_again(&self) {
        let mut held = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.is_some() {
            return;
        }
        let mut last = None;
        for _ in 0..40 {
            match TcpListener::bind(&self.address).and_then(|listener| listener.set_nonblocking(true).map(|()| listener)) {
                Ok(listener) => {
                    *held = Some(listener);
                    return;
                }
                Err(err) => last = Some(err),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(err) = last {
            eprintln!("pill-watchdog: the clients' address {} could not be taken back: {err}", self.address);
        }
    }

    /// Starts the hub once with the socket and a status pipe.
    #[cfg(unix)]
    fn spawn(&self) -> std::io::Result<(Hub, StatusPipe)> {
        self.follow_stdio();
        let wake = std::io::pipe()?;
        let mut fds = [0 as RawFd; 2];
        // SAFETY: a pipe for this process; both ends are closed on exec
        // but for the one the child is handed below.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        for fd in fds {
            // SAFETY: fcntl on descriptors this process just made.
            unsafe {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
        }
        let (read, write) = (fds[0], fds[1]);
        let listen = self.listener.as_raw_fd();
        let mut command = Command::new(self.hub_program());
        command
            .arg("run")
            .args(&self.options.hub_args)
            .env("PILL_HUB_DATA", &self.options.data)
            .env("PILL_HUB_CLIENTS", self.address())
            // The folder it swaps. Not `PILL_HUB_INSTALL`, which is the
            // install command the hub hands to other machines.
            .env("PILL_HUB_INSTALL_DIR", &self.options.install)
            .env("PILL_HUB_CLIENTS_FD", listen.to_string())
            .env("PILL_HUB_STATUS_FD", write.to_string())
            .env(WATCHDOG_FEATURES_ENV, FEATURES.join(","))
            .stdin(Stdio::null());
        // SAFETY: between fork and exec only fcntl, which is async-signal-safe.
        unsafe {
            command.pre_exec(move || {
                for fd in [listen, write] {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
                }
                Ok(())
            });
        }
        let spawned = command.spawn();
        // SAFETY: the write end is the child's now; ours is closed.
        unsafe {
            libc::close(write);
        }
        let child = match spawned {
            Ok(child) => child,
            Err(err) => {
                // SAFETY: our read end, unused.
                unsafe {
                    libc::close(read);
                }
                return Err(err);
            }
        };
        // SAFETY: our read end, owned by the File from here on.
        Ok((Hub::Started(child), StatusPipe::new(unsafe { fs::File::from_raw_fd(read) }, wake)))
    }

    /// Runs the hub until it ends. `on_passed` is called once, when the
    /// hub is healthy; on probation, only once it has been healthy for the
    /// probation and `/healthz` agrees, asked again for a while if it does
    /// not ([`HubProbe`]). With no `pending.json` to move on,
    /// a gateway the hub is still to replace is not waited for.
    pub fn run_once(&self, probation: bool, mut on_passed: impl FnMut()) -> Ended {
        self.run_once_for(probation, &program_id(&self.hub_program()), || false, |_| on_passed())
    }

    /// [`Watchdog::run_once`] for the `pill-hub` read as `file`
    /// ([`program_id`]): `on_passed` is told whether the file on disk just
    /// after the start was still that one, so what came up is surely the
    /// build read, not one put in place in the moment before.
    ///
    /// On probation, once the hub is through its own stage and says its
    /// gateway is still to be replaced, `to_gateway` moves `pending.json`
    /// to the gateway's stage, the hub's sign to replace it; then
    /// `on_passed` waits for the new gateway to be ready, and the run ends
    /// [`Ended::Unhealthy`] if it is not. When `to_gateway` cannot (false),
    /// the hub is through as before.
    ///
    /// A hub the program before this one left running ([`reexec`]) is taken
    /// over instead of started: it is through already, and a reload asked
    /// meanwhile is for it.
    fn run_once_for(&self, probation: bool, file: &Option<Value>, mut to_gateway: impl FnMut() -> bool, mut on_passed: impl FnMut(bool)) -> Ended {
        #[cfg(unix)]
        let taken = self.own.take_hub();
        #[cfg(windows)]
        let taken: Option<(Hub, StatusPipe)> = None;
        let took_over = taken.is_some();
        self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_retry_at = None;
        if !took_over {
            *self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Said::default();
            self.serving.store(true, Ordering::SeqCst);
            // A reload asked before this start is this start: the hub is the
            // one on disk now. One asked from here on is for this hub.
            RELOAD.store(false, Ordering::SeqCst);
        }
        self.reloading.store(false, Ordering::SeqCst);
        self.reload_killed.store(false, Ordering::SeqCst);
        self.gateway_replaced.store(false, Ordering::SeqCst);
        let (mut child, pipe) = match taken.map_or_else(|| self.spawn(), Ok) {
            Ok(running) => running,
            Err(err) => {
                eprintln!("pill-watchdog: {}: {err}", self.hub_program().display());
                return Ended::Exited { code: Some(127), signal: None, healthy: false, during_gateway: false };
            }
        };
        if let Some(clock) = self.swap_clock.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {
            clock.spawned.get_or_insert_with(Instant::now);
        }
        // Read once it runs: the file it was started from was in place.
        let same = program_id(&self.hub_program()) == *file;
        // One taken over may have ended: its process id is not its own then.
        #[cfg(unix)]
        let runs = !child.is_ended();
        #[cfg(windows)]
        let runs = true;
        if runs {
            CHILD.store(child.id() as i32, Ordering::SeqCst);
        }
        // Told to stop between the spawn and here: the handler had no
        // child to pass it to. It had the one taken over.
        if stopping() && !took_over {
            request_stop_child();
        }
        #[cfg_attr(windows, allow(unused_mut))]
        let mut reader = Some(StatusReader::start(pipe, self.said.clone()));
        let mut passed = took_over;
        // A new program of the watchdog's own, looked for once the hub is
        // through: behind one just taken over by this program, later.
        #[cfg(unix)]
        let mut successor = reexec::Successor::look(if took_over { self.options.recheck } else { Duration::ZERO });
        // The end of the hub's own stage of the probation, once it has been
        // healthy for all of it.
        let mut hub: Option<HubProbe> = None;
        // The gateway's stage of the probation, once the hub is through its
        // own.
        let mut gate: Option<GatewayProbe> = None;
        let mut stop_seen: Option<Instant> = None;
        // A reload: first seen while the hub was healthy, and passed on.
        let (mut reload_seen, mut reload_sent): (Option<Instant>, Option<Instant>) = (None, None);
        // Said once a run: a reload held for a hub not healthy yet, and one
        // asked again while the hub drains.
        let (mut told_held, mut told_again) = (false, false);
        let ended = loop {
            if let Ok(Some(status)) = child.try_wait() {
                break Ended::Exited { code: status.code(), signal: exit_signal(&status), healthy: passed, during_gateway: !passed && gate.is_some() };
            }
            let now = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(since) = now.healthy_since {
                self.swap_ready(since);
            }
            // The address is the hub's while it is healthy, the watchdog's
            // otherwise.
            self.serving.store(now.phase != "healthy", Ordering::SeqCst);
            if stopping() {
                // A hub that will not finish draining is killed.
                if stop_seen.get_or_insert_with(Instant::now).elapsed() > self.options.stop_grace {
                    let _ = child.kill();
                }
            } else if reload_sent.is_some_and(|sent| sent.elapsed() > self.options.stop_grace) {
                // A drain for a reload that will not finish is killed too.
                if !self.reload_killed.swap(true, Ordering::SeqCst) {
                    eprintln!("pill-watchdog: the hub did not finish draining for the reload in {:?}; killing it", self.options.stop_grace);
                    let _ = child.kill();
                }
            } else if stalled(&now, Instant::now(), self.options.stall) {
                let _ = child.kill();
                let _ = child.wait();
                break Ended::Stalled { phase: now.phase, part: now.part };
            } else if self.reloading.load(Ordering::SeqCst) {
                if !told_again && RELOAD.load(Ordering::SeqCst) {
                    told_again = true;
                    eprintln!("pill-watchdog: reload asked again while the hub drains; the next start is that reload");
                }
            } else if now.phase == "healthy" {
                if RELOAD.load(Ordering::SeqCst) {
                    let seen = *reload_seen.get_or_insert_with(Instant::now);
                    let settled = now.healthy_since.is_some_and(|since| since.elapsed() >= self.options.reload_settle);
                    if settled && seen.elapsed() >= self.options.reload_grace && RELOAD.swap(false, Ordering::SeqCst) {
                        // A reload: the hub drains and exits 75. Once a
                        // run; one asked again while it drains is the
                        // next start.
                        eprintln!("pill-watchdog: reloading; the hub drains and starts again");
                        self.reloading.store(true, Ordering::SeqCst);
                        reload_sent = Some(Instant::now());
                        // SAFETY: a signal to our own child, still running.
                        #[cfg(unix)]
                        unsafe {
                            libc::kill(child.id() as i32, libc::SIGHUP);
                        }
                    }
                }
            } else {
                // Not healthy (yet, or any more: a hub draining was sent
                // SIGHUP itself). The reload waits, or is the next start.
                reload_seen = None;
                if !told_held && now.phase != "draining" && RELOAD.load(Ordering::SeqCst) {
                    told_held = true;
                    eprintln!("pill-watchdog: reload asked while the hub is {}; it is passed on once the hub is healthy", now.phase);
                }
            }
            // A hub passed a reload is not judged on probation: it drains,
            // and `/healthz` says so. Its next start is on probation again.
            if !passed && !self.reloading.load(Ordering::SeqCst) {
                if let Some(probe) = gate.as_mut() {
                    // The gateway's stage: a hub told to stop is not judged,
                    // nor one that is not healthy on its pipe (a SIGHUP sent
                    // to it straight, by a deploy or to the whole group:
                    // it drains and exits 75, a reload as in its own
                    // stage). One that goes silent instead is stalled.
                    if !stopping() && now.phase == "healthy" && Instant::now() >= probe.next {
                        let said = healthz(&self.address());
                        let heard = Instant::now();
                        probe.next = heard + GATEWAY_POLL;
                        if self.not_judged(&mut child, said.as_ref()) {
                            std::thread::sleep(Duration::from_millis(20));
                            continue;
                        }
                        let was = probe.last;
                        let verdict = probe.hear(said, heard, GatewayBudgets::of(&self.options));
                        if probe.starting.is_some() || probe.last == GatewayUpgrade::Degraded {
                            self.gateway_replaced.store(true, Ordering::SeqCst);
                        }
                        if probe.last != was && verdict.is_none() {
                            eprintln!("pill-watchdog: the hub's gateway is {} now", probe.last.word());
                        }
                        match verdict {
                            None => {}
                            Some(Ok(())) => {
                                eprintln!("pill-watchdog: the new gateway is ready, {} s after the hub was through", probe.since.elapsed().as_secs());
                                passed = true;
                                on_passed(same);
                            }
                            Some(Err(said)) => {
                                eprintln!("pill-watchdog: the gateway's probation failed: {said}");
                                let _ = child.kill();
                                let _ = child.wait();
                                break Ended::Unhealthy { said };
                            }
                        }
                    }
                } else if !probation {
                    if now.healthy_since.is_some() {
                        passed = true;
                        on_passed(same);
                    }
                } else if !through_probation(&now, Instant::now(), self.options.probation) {
                    // Not healthy for all of it, or not any more: what
                    // `/healthz` said before counts for nothing.
                    hub = None;
                } else {
                    let probe = hub.get_or_insert_with(|| HubProbe::new_at(self.options.probation, Instant::now()));
                    // A hub told to stop is not judged, as in the gateway's
                    // stage.
                    if !stopping() && Instant::now() >= probe.next {
                        let said = healthz(&self.address());
                        let heard = Instant::now();
                        probe.next = heard + GATEWAY_POLL;
                        if self.not_judged(&mut child, said.as_ref()) {
                            std::thread::sleep(Duration::from_millis(20));
                            continue;
                        }
                        // A replacement started before the hub was through
                        // (the old gateway exited while it was held, none ran,
                        // or it was stopped for listening elsewhere than it
                        // now must): from this answer on, a rollback stops it,
                        // and the hub a reload starts watches it. A hub that
                        // ends before it is asked here leaves it unknown here:
                        // a reload's hub knows that gateway by what the one
                        // before wrote down (`gateway.program`) and says
                        // `starting` until it says hello, and after a rollback
                        // the old hub finds it on another program file, and
                        // replaces it itself.
                        if said.as_ref().is_some_and(|h| matches!(GatewayUpgrade::of(h), GatewayUpgrade::Starting | GatewayUpgrade::Degraded)) {
                            self.gateway_replaced.store(true, Ordering::SeqCst);
                        }
                        let first = probe.failing_since.is_none();
                        match probe.hear(said.as_ref(), heard) {
                            None => {
                                if first {
                                    eprintln!("pill-watchdog: the hub is healthy on its pipe, but not on /healthz at the end of its probation; asking again for up to {} ms", probe.grace.as_millis());
                                }
                            }
                            Some(Ok(GatewayUpgrade::Settled)) => {
                                passed = true;
                                on_passed(same);
                            }
                            Some(Ok(GatewayUpgrade::Degraded)) => {
                                let _ = child.kill();
                                let _ = child.wait();
                                break Ended::Unhealthy { said: degraded_said() };
                            }
                            Some(Ok(waiting)) => {
                                if to_gateway() {
                                    eprintln!("pill-watchdog: the hub is through its probation; its gateway is {}, and is replaced on probation now", waiting.word());
                                    gate = Some(GatewayProbe::new(waiting));
                                } else {
                                    eprintln!("pill-watchdog: the hub is through its probation; its gateway ({}) is replaced with no probation of its own", waiting.word());
                                    passed = true;
                                    on_passed(same);
                                }
                            }
                            Some(Err(said)) => {
                                eprintln!("pill-watchdog: the hub's probation failed: /healthz said {said}");
                                let _ = child.kill();
                                let _ = child.wait();
                                break Ended::Unhealthy { said };
                            }
                        }
                    }
                }
            }
            #[cfg(unix)]
            if stopping() || self.reloading.load(Ordering::SeqCst) || RELOAD.load(Ordering::SeqCst) {
                // This run of the hub ends: one asked whether it can take
                // over is let go at once.
                successor = reexec::Successor::Done;
            } else if passed {
                self.succeed(&mut successor, &now, &mut child, &mut reader, file);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let exited = Instant::now();
        CHILD.store(0, Ordering::SeqCst);
        // Every way out has the hub ended: its address is the watchdog's
        // to hold again.
        #[cfg(windows)]
        {
            let _ = child.wait();
            self.hold_again();
        }
        self.serving.store(true, Ordering::SeqCst);
        if let Some(reader) = reader {
            reader.finish();
        }
        // Read once its last lines are heard: `updating` may be one.
        let updating = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).updating_since;
        *self.last_exit.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((exited, updating));
        ended
    }

    /// Whether what `/healthz` just said (`health`) is no verdict on the hub,
    /// in either stage of a probation: while it was asked, which may take
    /// seconds, the hub ended (how it did is the verdict, and an exit 75 a
    /// reload), was told to stop, or began to drain. `/healthz` may say it
    /// drains before its pipe does, and give no answer before the hub's exit
    /// can be seen: that is waited for a moment ([`EXIT_SEEN`]).
    fn not_judged(&self, child: &mut Hub, health: Option<&Value>) -> bool {
        let until = Instant::now() + EXIT_SEEN;
        let mut exited = matches!(child.try_wait(), Ok(Some(_)));
        while !exited && health.is_none() && !stopping() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
            exited = matches!(child.try_wait(), Ok(Some(_)));
        }
        exited
            || stopping()
            || health.is_some_and(|h| h["phase"] == "draining")
            || self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phase != "healthy"
    }

    /// The hub of the swap under way said `healthy` (first at `since`):
    /// the swap's phases are said, once.
    fn swap_ready(&self, since: Instant) {
        let mut clock = self.swap_clock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(clock) = clock.as_mut() else { return };
        let Some(spawned) = clock.spawned.filter(|_| clock.timings.is_none()) else { return };
        let start_ms = millis_of(spawned.saturating_duration_since(clock.snapshot_done));
        let ready_ms = millis_of(since.saturating_duration_since(spawned));
        let offline_ms = millis_of(since.saturating_duration_since(clock.exited));
        eprintln!(
            "pill-watchdog: {} is ready (stop_ms={} snapshot_ms={} start_ms={start_ms} ready_ms={ready_ms} offline_ms={offline_ms} snapshot_method={})",
            clock.to, clock.stop_ms, clock.snapshot_ms, clock.method
        );
        clock.timings = Some(json!({
            "stop_ms": clock.stop_ms,
            "snapshot_ms": clock.snapshot_ms,
            "start_ms": start_ms,
            "ready_ms": ready_ms,
            "offline_ms": offline_ms,
            "snapshot_method": clock.method,
            "copied_bytes": clock.copied_bytes,
            "reused_bytes": clock.reused_bytes,
        }));
    }

    /// The timings of the swap to `to`, once it was healthy: taken, for
    /// its `last.json`.
    fn swap_timings(&self, to: &str) -> Option<Value> {
        let mut clock = self.swap_clock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let taken = clock.take()?;
        if taken.to != to {
            return None;
        }
        taken.timings
    }

    fn pending_path(&self) -> PathBuf {
        upgrade_dir(&self.options.data).join("pending.json")
    }

    /// Writes `pending.json` whole.
    fn keep_pending(&self, pending: &Pending) -> bool {
        match write_json(&self.pending_path(), &serde_json::to_value(pending).unwrap()) {
            Ok(()) => true,
            Err(err) => {
                eprintln!("pill-watchdog: pending.json: {err}");
                false
            }
        }
    }

    /// Before a start on probation: one left in the gateway's stage (a
    /// reload, or a watchdog started again, while it was in it) begins with
    /// the hub's again, so the hub now starting holds the gateway as it is
    /// until it is through. What would be put back is kept as it was. One
    /// that does not say a new gateway was started (`gateway_entered`),
    /// where this watchdog knows it was, is written again too: writing that
    /// down failed as the last run ended, and the hub now starting reads it.
    fn hub_stage_again(&self, pending: &Pending) {
        let on_disk: Option<Pending> = fs::read(self.pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let Some(on_disk) = on_disk else { return };
        let in_gateways = on_disk.stage == Stage::Gateway;
        if in_gateways {
            eprintln!("pill-watchdog: {} was on its gateway's probation; it starts again with the hub's", pending.to);
        }
        if in_gateways || (pending.gateway_entered && !on_disk.gateway_entered) {
            self.keep_pending(&Pending { stage: Stage::Hub, ..pending.clone() });
        }
    }

    /// Stops the hub's gateway (`pill-hub gateway stop`, with the `pill-hub`
    /// on disk now), once no hub runs; one that is still there after it (a
    /// wedged one that takes no SIGTERM) is killed ([`stop_gateway_at`]).
    fn stop_gateway(&self) {
        stop_gateway_at(&self.hub_program(), &self.options.data);
    }

    fn intent_path(&self) -> PathBuf {
        upgrade_dir(&self.options.data).join("swap.json")
    }

    fn healthy_path(&self) -> PathBuf {
        upgrade_dir(&self.options.data).join("healthy.json")
    }

    /// The build a reload's probation rolled back while the watchdog holds
    /// for the next reload: a watchdog started again (a service restart, a
    /// reboot) with that same `pill-hub` still on disk holds too.
    fn held_path(&self) -> PathBuf {
        upgrade_dir(&self.options.data).join("held.json")
    }

    /// Writes down the build that ran as the one rolled back: `version`,
    /// with its file's size, inode and time (`file`, read before it ran), so
    /// a fixed build of the same version put in its place is not taken for
    /// it.
    fn keep_held(&self, version: &str, file: Option<&Value>) {
        let marker = json!({ "version": version, "file": file, "at": now_ms() });
        if let Err(err) = write_json(&self.held_path(), &marker) {
            eprintln!("pill-watchdog: held.json: {err}");
        }
    }

    /// The version of the build a reload rolled back and held on
    /// (`held.json`) when the `pill-hub` on disk, of version `running`, is
    /// that same file, and that version is not the last one seen healthy.
    /// `running` is empty when its self-check did not answer (a stop while
    /// it ran, a slow box): the same file is then enough. The marker goes
    /// only when the build on disk is surely another; when the file cannot
    /// be read, it stays.
    fn still_held(&self, running: &str) -> Option<String> {
        let bytes = fs::read(self.held_path()).ok()?;
        let id = program_id(&self.hub_program())?;
        let marker: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let version = marker["version"].as_str().unwrap_or_default().to_owned();
        let held = marker["file"] == id && !version.is_empty() && self.healthy_version().as_deref() != Some(version.as_str());
        if running.is_empty() {
            return held.then_some(version);
        }
        if held && running == version {
            return Some(version);
        }
        let _ = fs::remove_file(self.held_path());
        None
    }

    /// What is on probation as the watchdog starts, before any hub runs and
    /// with none held: what was when it stopped (`pending`, as `pending.json`
    /// says), else the build on disk where it is not the one last known good
    /// ([`Watchdog::probation_for_new_bundle`]). Only once that is known, and
    /// where it is nothing, are old backups deleted
    /// ([`Watchdog::prune_at_start`]): never beside the snapshot a probation
    /// begins with, whose own prune follows it.
    fn begin_run(&self, running: &str, pending: Option<Pending>, free: Free) -> (Option<Pending>, Option<std::thread::JoinHandle<()>>) {
        let pending = pending.or_else(|| self.probation_for_new_bundle(running, false));
        let prune = pending.is_none().then(|| self.prune_at_start(free));
        (pending, prune)
    }

    /// Deletes the old backups the disk has no room for as the watchdog
    /// starts, in the background: an update from before this one's rules, or
    /// databases grown since, may have left it nearly full, and the next
    /// prune comes only once another update is through. Not while an update is
    /// on probation or one rolled back is held: what they need is theirs to
    /// say, and theirs prune once they are through.
    ///
    /// The hub's warm snapshots there by now go first, before the room is
    /// looked at, so no backup makes way for one: no hub runs yet, and a swap
    /// is only asked for by one started after this, which makes its own anew.
    /// That one is never taken: what goes is known before the thread begins.
    fn prune_at_start(&self, free: Free) -> std::thread::JoinHandle<()> {
        prune_keeping(&self.options.data, Vec::new(), free)
    }

    /// Writes `last.json`. The snapshots the one before it said are needed
    /// ([`rollback_last`]) are named on, until an update went through: one
    /// not made, or rolled back, leaves the databases as they were, still
    /// without what a restore before it failed to put back. But for
    /// `put_back`, the one a rollback has now put back whole. A rollback that
    /// went wrong with no snapshot to name is said on as long ([`unclean`]).
    /// Where the one before it cannot be read, what it named is not known:
    /// said.
    fn last(&self, mut value: Value, put_back: Option<&Path>) {
        if value["result"] != "done" {
            let mut needed = folders_in(&value["snapshots"]);
            let before = last_said(&self.options.data).unwrap_or_else(|err| {
                eprintln!("pill-watchdog: a snapshot a rollback did not put back may no longer be kept, as the last.json that would name it cannot be read: {err}");
                Value::Null
            });
            // By its own snapshots, before those of earlier ones join them.
            if unclean(&value) || unclean(&before) {
                value["unclean"] = json!(true);
            }
            for before in folders_in(&before["snapshots"]) {
                if put_back != Some(before.as_path()) && !needed.contains(&before) {
                    needed.push(before);
                }
            }
            if !needed.is_empty() {
                value["snapshots"] = json!(needed);
            }
        }
        if let Err(err) = write_json(&upgrade_dir(&self.options.data).join("last.json"), &value) {
            eprintln!("pill-watchdog: last.json: {err}");
        }
    }

    /// The last version of the hub seen healthy here.
    pub fn healthy_version(&self) -> Option<String> {
        let kept: Value = serde_json::from_slice(&fs::read(self.healthy_path()).ok()?).ok()?;
        kept["version"].as_str().filter(|v| !v.is_empty()).map(str::to_owned)
    }

    /// Writes down `version` as the last seen healthy, with its file's
    /// size, inode and time (`file`, read before it ran).
    fn keep_healthy(&self, version: &str, file: Option<&Value>) {
        if version.is_empty() {
            return;
        }
        if let Err(err) = write_json(&self.healthy_path(), &json!({ "version": version, "file": file, "at": now_ms() })) {
            eprintln!("pill-watchdog: healthy.json: {err}");
        }
    }

    /// What the `pill-hub` on disk, of file `file` ([`program_id`]), says it
    /// is ([`version_of`]). When its self-check does not answer (a box too
    /// busy for it in 30 s), the version `healthy.json` names if that is
    /// the file seen healthy, and None for any other file: a build put in
    /// place since is never taken for the last one seen healthy.
    fn version_here(&self, file: Option<&Value>) -> Option<String> {
        version_of(&self.hub_program()).or_else(|| {
            let kept: Value = serde_json::from_slice(&fs::read(self.healthy_path()).ok()?).ok()?;
            let version = kept["version"].as_str().filter(|v| !v.is_empty())?;
            let same = file.is_some_and(|file| kept["file"] == *file);
            if same {
                eprintln!("pill-watchdog: the hub's self-check did not answer; it is the build seen healthy ({version})");
            }
            same.then(|| version.to_owned())
        })
    }

    /// A swap the watchdog was stopped in the middle of: what it moved is
    /// put back, and the old hub runs.
    fn finish_interrupted_swap(&self) {
        let Ok(bytes) = fs::read(self.intent_path()) else { return };
        let intent: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let to = intent["to"].as_str().unwrap_or_default().to_owned();
        let from = intent["from"].as_str().unwrap_or_default().to_owned();
        let pending: Option<Pending> = fs::read(self.pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if pending.is_some_and(|p| p.to == to) {
            // It got as far as probation: the swap was whole.
            let _ = fs::remove_file(self.intent_path());
            return;
        }
        let names = |key: &str| -> Vec<String> { intent[key].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect() };
        let mut problems = Vec::new();
        if let Err(err) = unswap(&self.options.install, &names("swapped"), &names("added")) {
            problems.push(binaries_problem(&err));
        }
        refresh_launch_services(&names("swapped"));
        let _ = fs::remove_file(self.intent_path());
        eprintln!("pill-watchdog: {}", swap_cut_short(&to, &problems));
        self.last(json!({ "result": "rolled_back", "from": from, "to": to, "reason": SWAP_INTERRUPTED, "problems": problems, "at": now_ms() }), None);
    }

    /// A rollback the watchdog was stopped in the middle of (`pending.json`
    /// says `rolling_back`): made again from the start, which puts back
    /// what was still to be put back (both its steps may be done twice:
    /// a name already back is passed over, and the databases are copied
    /// from the snapshot again). `Some` the watchdog's exit when it then
    /// ends, as the rollback would have had it: a hub put in place by
    /// someone else that did not come up (exit 4). One a reload put there
    /// holds, by its `held.json`, written before the rollback began. One
    /// `last.json` already says was rolled back whole, by its own
    /// `rollback_id` (a stop after it was written, before `pending.json`
    /// went), only loses its `pending.json`.
    fn finish_interrupted_rollback(&self) -> Option<i32> {
        let pending: Pending = fs::read(self.pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok())?;
        let why = pending.rolling_back.clone()?;
        if self.rollback_said(&pending) {
            // Done but for `pending.json` itself: nothing to put back again.
            eprintln!("pill-watchdog: putting {} back in place of {} was done; letting its pending.json go", pending.from, pending.to);
            let _ = fs::remove_file(self.pending_path());
        } else {
            eprintln!("pill-watchdog: it stopped in the middle of putting {} back in place of {}; finishing that", pending.from, pending.to);
            self.roll_back(&pending, &why);
        }
        if pending.gateway_entered {
            // As after any rollback that entered the gateway's stage, or
            // whose hub had started a new gateway in its own: the old hub
            // starts its own old gateway.
            self.stop_gateway();
        }
        (pending.bundled && !pending.reloaded).then_some(EXIT_ROLLED_BACK)
    }

    /// The swap the hub asked for: snapshot, binaries in place, on
    /// probation. When it is not made, `last.json` says so, with the
    /// versions from the request, and what did not go back of one undone.
    fn begin_swap(&self, running: &str) -> Option<Pending> {
        self.begin_swap_with(running, unswap)
    }

    /// [`Watchdog::begin_swap`], a swap that fails half way, or is whole but
    /// cannot be written down, undone by `undo` ([`unswap`]).
    fn begin_swap_with(&self, running: &str, undo: impl Fn(&Path, &[String], &[String]) -> std::io::Result<()>) -> Option<Pending> {
        let path = upgrade_dir(&self.options.data).join("request.json");
        let read = fs::read(&path).map_err(|e| format!("{}: {e}", path.display())).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| format!("{}: {e}", path.display())));
        let _ = fs::remove_file(&path);
        let request = read.as_ref().cloned().unwrap_or(Value::Null);
        let to = request["version"].as_str().unwrap_or_default().to_owned();
        let from = request["from"].as_str().filter(|v| !v.is_empty()).unwrap_or(running).to_owned();
        let made = read.map_err(NotMade::refused).and_then(|request| self.swap_to(&request, &from, &to, undo));
        match made {
            Ok(pending) => Some(pending),
            Err(NotMade { result, reason, problems }) => {
                eprintln!("pill-watchdog: the swap was not made: {reason}");
                if !problems.is_empty() {
                    eprintln!("pill-watchdog: the old binaries did not all go back: {}", problems.join("; "));
                }
                self.last(json!({ "result": result, "from": from, "to": to, "reason": format!("{SWAP_NOT_MADE}{reason}"), "problems": problems, "at": now_ms() }), None);
                None
            }
        }
    }

    fn swap_to(&self, request: &Value, from: &str, to: &str, undo: impl Fn(&Path, &[String], &[String]) -> std::io::Result<()>) -> Result<Pending, NotMade> {
        let refused = NotMade::refused;
        if to.is_empty() {
            return Err(refused("no version".into()));
        }
        let staged = PathBuf::from(request["staged"].as_str().ok_or_else(|| refused("no staged folder".into()))?);
        // Only a folder the hub unpacked beside its binaries.
        let real = staged.canonicalize().map_err(|e| refused(format!("{}: {e}", staged.display())))?;
        let install = self.options.install.canonicalize().map_err(|e| refused(e.to_string()))?;
        if !real.starts_with(&install) || !real.strip_prefix(&install).ok().and_then(|r| r.components().next()).and_then(|c| c.as_os_str().to_str()).is_some_and(|c| c.starts_with(".staging-")) {
            return Err(refused(format!("{} is not a staging folder of {}", real.display(), install.display())));
        }
        if !fs::symlink_metadata(real.join(hub_file_name())).is_ok_and(|meta| meta.is_file()) {
            return Err(refused("the staging folder holds no pill-hub".into()));
        }
        // Where each folder goes is checked before the snapshot: a
        // `PILL_HUB_APP` that cannot be swapped refuses, with nothing moved.
        let mut planned = plan(&install, &real, Some(&self.options.data)).map_err(|e| refused(format!("where the release goes: {e}")))?;
        // The node's app, where the hub stopped the node that ran from it.
        if let Some(app) = request["node_app"].as_str().filter(|app| !app.is_empty()) {
            let app = plan_node_app(&install, &real, &self.options.data, app, &planned).map_err(|e| refused(format!("where the release goes: {e}")))?;
            planned.push(app);
        }
        let (exited, updating) = self.last_exit.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or((Instant::now(), None));
        let warm = request["warm_snapshot"].as_str().filter(|w| !w.is_empty()).map(PathBuf::from);
        let began = Instant::now();
        let made = snapshot_for_swap(&self.options.data, to, warm.as_deref()).map_err(|e| refused(format!("the snapshot: {e}")))?;
        let snapshot_done = Instant::now();
        let snap = made.dir.clone();
        let intent = self.intent_path();
        let before = |swapped: &[String], added: &[String]| write_json(&intent, &json!({ "from": from, "to": to, "swapped": swapped, "added": added, "snapshot": snap, "at": now_ms() }));
        let (swapped, added) = swap_planned_with(&install, &real, planned, before, &undo).map_err(|e| {
            let _ = fs::remove_file(&intent);
            NotMade::from(e)
        })?;
        let pending = Pending { from: from.to_owned(), to: to.to_owned(), swapped, added, snapshot: snap, at: now_ms(), bundled: false, reloaded: false, stage: Stage::Hub, gateway_entered: false, rolling_back: None, rollback_id: None, kept: Vec::new() };
        if let Err(err) = write_json(&self.pending_path(), &serde_json::to_value(&pending).unwrap()) {
            let not_back = undo(&install, &pending.swapped, &pending.added).err();
            let _ = fs::remove_file(&intent);
            return Err(NotMade::undone(format!("pending.json: {err}"), not_back.as_ref()));
        }
        let _ = fs::remove_file(&intent);
        refresh_launch_services(&pending.swapped);
        // `pending.json` protects the new snapshot: the old ones go while
        // the new hub starts.
        prune_in_background(&self.options.data, &pending.snapshot);
        // The staging folder, with what was left in it (`LICENSE`, …).
        if let Some(top) = real.strip_prefix(&install).ok().and_then(|r| r.components().next()) {
            let _ = fs::remove_dir_all(install.join(top));
        }
        let snapshot_ms = millis_of(snapshot_done.saturating_duration_since(began));
        eprintln!(
            "pill-watchdog: swapped to {}; the databases are copied to {} (method={} snapshot_ms={snapshot_ms} copied_bytes={} reused_bytes={})",
            pending.to,
            pending.snapshot.display(),
            made.method,
            made.copied_bytes,
            made.reused_bytes
        );
        let stop_ms = updating.map(|since| millis_of(exited.saturating_duration_since(since))).unwrap_or(0);
        *self.swap_clock.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(SwapClock {
            to: pending.to.clone(),
            stop_ms,
            snapshot_ms,
            method: made.method,
            copied_bytes: made.copied_bytes,
            reused_bytes: made.reused_bytes,
            exited,
            snapshot_done,
            spawned: None,
            timings: None,
        });
        Ok(pending)
    }

    /// A `pill-hub` of another version than the last one seen healthy,
    /// put in place by someone else: its databases are copied first and it
    /// runs on probation.
    fn probation_for_new_bundle(&self, running: &str, reloaded: bool) -> Option<Pending> {
        let healthy = self.healthy_version()?;
        if running.is_empty() || healthy == running {
            return None;
        }
        let began = Instant::now();
        let made = match snapshot_for_swap(&self.options.data, running, None) {
            Ok(made) => made,
            Err(err) => {
                eprintln!("pill-watchdog: the snapshot before {running}: {err}");
                return None;
            }
        };
        let snapshot_ms = millis_of(began.elapsed());
        let snap = made.dir.clone();
        let pending = Pending { from: healthy, to: running.to_owned(), swapped: Vec::new(), added: Vec::new(), snapshot: snap, at: now_ms(), bundled: true, reloaded, stage: Stage::Hub, gateway_entered: false, rolling_back: None, rollback_id: None, kept: Vec::new() };
        if let Err(err) = write_json(&self.pending_path(), &serde_json::to_value(&pending).unwrap()) {
            eprintln!("pill-watchdog: pending.json: {err}");
            return None;
        }
        prune_in_background(&self.options.data, &pending.snapshot);
        eprintln!(
            "pill-watchdog: {} replaced {}; the databases are copied to {} (method={} snapshot_ms={snapshot_ms} copied_bytes={} reused_bytes={})",
            pending.to,
            pending.from,
            pending.snapshot.display(),
            made.method,
            made.copied_bytes,
            made.reused_bytes
        );
        Some(pending)
    }

    /// Puts back what `pending` replaced, and answers what went wrong, as
    /// `last.json` says it (`problems`).
    fn roll_back(&self, pending: &Pending, why: &str) -> Vec<String> {
        let RolledBack { problems, prune } = self.roll_back_on(pending, why, reflink_allowed(), Arc::new(free_bytes));
        // It runs on by itself.
        drop(prune);
        problems
    }

    /// [`Watchdog::roll_back`], room made for the databases it copies back
    /// unless clones are made of them (`allow_reflink`), on a disk with `free`
    /// bytes free.
    fn roll_back_on(&self, pending: &Pending, why: &str, allow_reflink: bool, free: Free) -> RolledBack {
        eprintln!("pill-watchdog: {} did not come up ({why}); putting {} back", pending.to, pending.from);
        *self.swap_clock.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        // A rollback resumed keeps the name it was given, and adds the
        // folder this run of it moves the databases aside to.
        let folder = failed_folder(&self.options.data, &pending.to, now_ms());
        let marked = rollback_marker(pending, why, &folder, || new_rollback_id(&pending.to));
        // What this rollback puts back, and what it and any run of it cut
        // short before moved aside: never deleted for room.
        let mut kept = marked.kept.clone();
        kept.push(pending.snapshot.clone());
        // Before the marker is written: a full disk, maybe why the new build
        // did not come up, would not take that either. What a run cut short
        // had half copied goes first, before any backup.
        sweep_restoring(&self.options.data);
        room_for_copy(&self.options.data, &kept, Copying::Restore, bytes_to_copy(&pending.snapshot, None), allow_reflink, &*free);
        // Written down before anything moves: a stop from here on (the old
        // binaries back, the databases moved aside and not all copied
        // back) is rolled back again at the next start
        // ([`Watchdog::finish_interrupted_rollback`]), never taken for the
        // new build still on probation.
        let mut problems = Vec::new();
        // A marker that did not land leaves a stop from here on looking like
        // the new build on probation, and this run's folder unlisted: said
        // in `last.json`, so the rollback is never taken for a clean one
        // ([`rollback_said`]).
        if let Err(err) = write_json(&self.pending_path(), &serde_json::to_value(&marked).unwrap()) {
            eprintln!("pill-watchdog: pending.json: the rollback's marker was not written: {err}");
            problems.push(format!("the rollback's marker (pending.json): {err}"));
        }
        if let Err(err) = unswap(&self.options.install, &pending.swapped, &pending.added) {
            problems.push(binaries_problem(&err));
        }
        refresh_launch_services(&pending.swapped);
        match restore_with(&self.options.data, &pending.snapshot, &folder, allow_reflink) {
            // Said to the hub before it starts again, so its first welcome
            // names the restore.
            Ok(()) => {
                let said = restored_path(&self.options.data);
                let before = fs::read(&said).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                if let Err(err) = write_json(&said, &restored_marker(&marked, now_ms(), before.as_ref())) {
                    eprintln!("pill-watchdog: restored.json: {err}");
                }
            }
            Err(err) => problems.push(format!("{DATABASES_PROBLEM}{err}")),
        }
        // `last.json` first: a stop between the two (or a `pending.json`
        // that will not go) leaves a marker the next start sees is finished
        // ([`rollback_said`]), never one it restores again over what the
        // old hub has written since.
        self.last(rollback_last(&marked, why, &problems, now_ms()), problems.is_empty().then_some(pending.snapshot.as_path()));
        let _ = fs::remove_file(self.pending_path());
        // This one left a whole copy of the databases aside: the old ones go
        // now, not at the next swap, which may never have room to be made.
        // After one that went wrong, nothing is deleted: any may be needed.
        let prune = problems.is_empty().then(|| prune_keeping(&self.options.data, kept, free));
        RolledBack { problems, prune }
    }

    /// [`rollback_said`] of the `last.json` on disk.
    fn rollback_said(&self, pending: &Pending) -> bool {
        fs::read(upgrade_dir(&self.options.data).join("last.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).is_some_and(|last| rollback_said(pending, &last))
    }

    /// The end of the watchdog: started by an app, the hub's gateway goes
    /// with it.
    fn finish(&self, code: i32) -> i32 {
        if self.options.parent.is_some() {
            self.stop_gateway();
        }
        let _ = fs::remove_file(self.options.data.join("watchdog.json"));
        code
    }

    /// Whether a run ended for a reload: the hub drained and exited 75
    /// (once it had been healthy, or was passed SIGHUP: pill-hub never
    /// exits 75 before), died of the SIGHUP it was passed, or was killed or
    /// went silent while it drained for one.
    fn reloaded(&self, ended: &Ended) -> bool {
        let reloading = self.reloading.load(Ordering::SeqCst);
        match ended {
            Ended::Exited { code: Some(EXIT_RESTART), .. } => reloading || self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ever_healthy,
            Ended::Exited { signal: Some(SIG_HUP), .. } => reloading,
            Ended::Exited { signal: Some(SIG_KILL), .. } => self.reload_killed.load(Ordering::SeqCst),
            Ended::Stalled { .. } => reloading,
            _ => false,
        }
    }

    /// After a reload, the `pill-hub` on disk now is what starts next: its
    /// version, and, when it is not the last one seen healthy, a snapshot
    /// and probation for it, as at a start. A hub already on probation
    /// stays on it, under the version on disk now. `file` is the file
    /// `running` was read from, and becomes the one on disk now: when its
    /// self-check does not answer, the version stays only if it is the same
    /// file, and is unknown (empty) for another. `reloaded` is set: what
    /// starts next is a reload's build, so one whose version is only
    /// learned at a later start goes on probation as a reload's build too.
    fn after_reload(&self, running: &mut String, file: &mut Option<Value>, pending: &mut Option<Pending>, reloaded: &mut bool) {
        *reloaded = true;
        let on_disk = program_id(&self.hub_program());
        let now = match self.version_here(on_disk.as_ref()) {
            Some(now) => now,
            None if on_disk.is_some() && on_disk == *file => running.clone(),
            None => String::new(),
        };
        *file = on_disk;
        eprintln!("pill-watchdog: starting {} for the reload", if now.is_empty() { "the hub" } else { &now });
        *running = now;
        let Some(p) = pending.as_mut() else {
            *pending = self.probation_for_new_bundle(running, true);
            return;
        };
        if !running.is_empty() && *running != p.to {
            eprintln!("pill-watchdog: {} on probation is {} now", p.to, running);
            p.to = running.clone();
            // A build a reload put there: if it does not come up, the
            // watchdog holds for the next reload rather than exit 4 into a
            // service manager that would start it again.
            p.reloaded |= p.bundled;
            if let Err(err) = write_json(&self.pending_path(), &serde_json::to_value(&*p).unwrap()) {
                eprintln!("pill-watchdog: pending.json: {err}");
            }
        }
    }

    /// No hub runs: the clients' address answers the holding page (phase
    /// `rolled_back`) until a reload (true) or a stop (false). The gateway
    /// stays up as it was, unless the rolled back update had started a new
    /// one (`gateway_entered`: in the gateway's stage, or already in the
    /// hub's own): then that one was stopped, and none runs until a hub
    /// starts one. `why` is said once that is so.
    fn hold_until_reload(&self, why: &str) -> bool {
        self.serving.store(true, Ordering::SeqCst);
        {
            // The failed run's part is in `last_phase`; the hold has none,
            // and is timed from now.
            let mut said = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            said.phase = "rolled_back".into();
            said.part = None;
            said.detail = None;
            said.phase_since = Instant::now();
        }
        eprintln!("pill-watchdog: {why}; holding until SIGHUP or SIGTERM");
        loop {
            if stopping() {
                return false;
            }
            if RELOAD.swap(false, Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// How the run that just ended ended, for `/healthz`: where it was
    /// (what it said last), and why.
    fn crashed(&self, count: u32, ended: &Ended, known_good: bool) {
        let last_phase = match ended {
            Ended::Stalled { phase, part: Some(part) } => format!("{phase}:{part}"),
            Ended::Stalled { phase, part: None } => phase.clone(),
            _ => self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phase_part(),
        };
        *self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Crashes { count, last_exit: Some(ended.short()), last_phase: Some(last_phase), last_error: Some(ended.why()), next_retry_at: None, known_good };
    }

    /// A reload started the count of stops in a row again: `/healthz` says
    /// so, and no next start is waited for.
    fn count_again(&self) {
        let mut crashes = self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crashes.count = 0;
        crashes.next_retry_at = None;
    }

    /// Whether the hub about to run, of version `running`, is a build seen
    /// healthy: in this watchdog's run (`ever_healthy`, the same file), or
    /// here before (`healthy.json`; [`Watchdog::version_here`] says its
    /// version for the file seen healthy when its self-check does not).
    fn known_good(&self, running: &str, ever_healthy: bool) -> bool {
        ever_healthy || (!running.is_empty() && self.healthy_version().as_deref() == Some(running))
    }

    /// Runs the hub, restarting it, swapping it when it asks, and putting
    /// the old one back when a new one does not come up. Returns the
    /// watchdog's exit status.
    pub fn run(&self) -> i32 {
        #[cfg(unix)]
        let held = Arc::new(Mutex::new(Some(self.listener.try_clone().expect("the clients' socket"))));
        #[cfg(windows)]
        let held = self.listener.clone();
        holding(held, self.serving.clone(), self.said.clone(), self.crashes.clone());
        // The hub the program before this one left running, if one did: it
        // is through, with nothing on probation or half done.
        #[cfg(unix)]
        let took_over = self.own.took_over();
        #[cfg(windows)]
        let took_over: Option<(String, Option<Value>)> = None;
        let mut carried_on = took_over.is_some();
        if !carried_on {
            self.finish_interrupted_swap();
            if let Some(code) = self.finish_interrupted_rollback() {
                return self.finish(code);
            }
        }
        // The file `running` was read from: another one in its place is
        // read again before it starts.
        let (mut running, mut running_file) = took_over.clone().unwrap_or_else(|| {
            let file = program_id(&self.hub_program());
            (self.version_here(file.as_ref()).unwrap_or_default(), file)
        });
        // Whether `running` was read after a reload (or a pill-hub put in
        // place with no SIGHUP), rather than at the start or after a swap
        // or rollback of the watchdog's own: a probation begun once its
        // version is learned is then a reload's, and holds on a failure.
        let mut reload_origin = false;
        // A swap was on probation when the watchdog stopped: it goes on.
        let mut pending: Option<Pending> = fs::read(self.pending_path()).ok().filter(|_| !carried_on).and_then(|b| serde_json::from_slice(&b).ok());
        // In the gateway's stage when it stopped: what starts now begins
        // with the hub's (on disk too, before it starts), the stage known
        // to have been entered.
        if let Some(p) = pending.as_mut() {
            if p.stage == Stage::Gateway {
                p.gateway_entered = true;
            }
            p.stage = Stage::Hub;
        }
        let held = if pending.is_none() && !carried_on { self.still_held(&running) } else { None };
        if carried_on {
            eprintln!("pill-watchdog: this is the new pill-watchdog; the hub{}{running} runs on", if running.is_empty() { "" } else { " " });
            // By this program's rules, which may be why it was released. The
            // hub may have made a warm snapshot by now: none is deleted. The
            // prune runs on by itself. Told to stop, none is begun.
            if !stopping() {
                drop(prune_these(&self.options.data, Vec::new(), Vec::new(), Arc::new(free_bytes)));
            }
        } else if let Some(version) = held {
            // Stopped while it held after a reload's build did not come up,
            // and that build is still on disk: it holds again, rather than
            // run it on probation again and exit 4, over and over.
            if !self.hold_until_reload(&format!("{version} did not come up after a reload and is still in place")) {
                return self.finish(0);
            }
            self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
        } else {
            // The prune runs on by itself.
            (pending, _) = self.begin_run(&running, pending, Arc::new(free_bytes));
        }
        let mut crashes = 0u32;
        // The file of the build seen healthy in this run, as read before it
        // started: another put in its place is not known good by it.
        let mut healthy_file: Option<Option<Value>> = took_over.map(|(_, file)| file);
        loop {
            let runs_already = std::mem::take(&mut carried_on);
            if stopping() && !runs_already {
                return self.finish(0);
            }
            // A file that cannot be read for a moment (a deploy's rename) is
            // not taken for another build. One put in place behind a hub that
            // runs already is seen once that has ended.
            if !runs_already && program_id(&self.hub_program()).is_some_and(|now| running_file.as_ref() != Some(&now)) {
                // Another pill-hub was put in place with no SIGHUP (a deploy
                // into a crash loop): it is what starts, so it is read as
                // after a reload. Its own self-check says its version, not
                // the last build's; another version goes on probation, and
                // its count of stops starts again.
                eprintln!("pill-watchdog: another pill-hub was put in place with no reload");
                self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
                crashes = 0;
                self.count_again();
            } else if running.is_empty() && crashes > 0 {
                // Its self-check did not answer before (a busy box): asked
                // again at each start until it does, and then treated as at
                // a start.
                if let Some(now) = self.version_here(running_file.as_ref()) {
                    eprintln!("pill-watchdog: the hub's self-check says {now} now");
                    running = now;
                    if pending.is_none() && healthy_file.as_ref() != Some(&running_file) {
                        pending = self.probation_for_new_bundle(&running, reload_origin);
                    }
                }
            }
            let on_probation = pending.clone();
            let version = running.clone();
            // The file that starts, as it starts: what `healthy.json` names
            // if it comes up and `held.json` if, on probation, it does not;
            // not one put in place meanwhile.
            let file = running_file.clone();
            let ever_healthy = healthy_file.as_ref() == Some(&running_file);
            // Said from the start of each run, not only once one has ended:
            // a known good build slow to boot says so. One on probation is
            // not.
            let starts_known_good = pending.is_none() && self.known_good(&running, ever_healthy);
            self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).known_good = starts_known_good;
            if let Some(p) = &pending {
                self.hub_stage_again(p);
            }
            // The hub is through, its gateway still to be replaced: the
            // gateway's stage, written for the hub to see.
            let entered = std::cell::Cell::new(false);
            let to_gateway = || match &on_probation {
                Some(p) => {
                    let moved = self.keep_pending(&Pending { stage: Stage::Gateway, gateway_entered: true, ..p.clone() });
                    entered.set(entered.get() || moved);
                    moved
                }
                None => false,
            };
            #[cfg(unix)]
            self.own.hub_is(&running);
            let ended = self.run_once_for(pending.is_some(), &file, to_gateway, |same| {
                // Written down only if the file on disk just after the start
                // was still the one read: one put in place in the moment
                // before the start may be what came up, under another
                // version.
                if same {
                    self.keep_healthy(&version, file.as_ref());
                }
                let _ = fs::remove_file(self.held_path());
                if let Some(p) = &on_probation {
                    eprintln!("pill-watchdog: {} is up", p.to);
                    let _ = fs::remove_file(self.pending_path());
                    let mut done = json!({ "result": "done", "from": p.from, "to": p.to, "at": now_ms() });
                    if let Some(timings) = self.swap_timings(&p.to) {
                        done["timings"] = timings;
                    }
                    self.last(done, None);
                }
                *self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Crashes { known_good: true, ..Crashes::default() };
            });
            let passed = matches!(ended, Ended::Exited { healthy: true, .. }) || (pending.is_some() && !self.pending_path().exists());
            if let Some(p) = pending.as_mut() {
                // A gateway the hub started from the new program before it
                // was through (`starting` or `degraded` in the hub's own
                // stage) counts as one the gateway's stage started. Kept
                // through a reload, a stop or a rollback from here on: the
                // stage goes back to the hub's, never this.
                let replaced = self.gateway_replaced.load(Ordering::SeqCst);
                let on_disk = p.gateway_entered || entered.get();
                p.gateway_entered = on_disk || replaced;
                if replaced && !on_disk && !passed {
                    // Written before anything else starts: the next hub
                    // reads it there, and watches that gateway rather than
                    // take it as it is.
                    self.keep_pending(p);
                }
            }
            if passed {
                healthy_file = Some(file.clone());
                crashes = 0;
            }
            let reloaded = self.reloaded(&ended);
            // Passed a reload, however the run then ended.
            let forwarded = self.reloading.load(Ordering::SeqCst);
            if let Some(p) = pending.take() {
                if !passed && !stopping() && reloaded {
                    // Reloaded before its probation was through: not a
                    // failure. It runs on probation again.
                    eprintln!("pill-watchdog: {} reloaded on probation; its probation starts again", p.to);
                    pending = Some(p);
                    self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
                    continue;
                }
                if !passed && !stopping() {
                    let holds = p.bundled && p.reloaded;
                    if holds {
                        // Written before the rollback, so a stop in its
                        // middle (`pending.json` gone first) still leaves
                        // what the next start holds on.
                        self.keep_held(&p.to, file.as_ref());
                    }
                    // The rollback's marker keeps `gateway_entered`, so a
                    // rollback a stop cuts short and the next start finishes
                    // stops that gateway too.
                    let problems = self.roll_back(&p, &ended.why());
                    if p.gateway_entered {
                        // The gateway the failed hub started from the new
                        // program (one wedged, never ready, among them;
                        // one started between two looks, or before a
                        // reload or a restart, too): stopped, so the hub
                        // that starts next starts its own, from the program
                        // put back. On a failure in the hub's own stage,
                        // only where `/healthz` said `starting` or `degraded`
                        // there, in this run or one before a reload or a
                        // restart, or the gateway's stage was entered before
                        // one; else it is left as it was.
                        eprintln!("pill-watchdog: stopping the gateway started on probation");
                        self.stop_gateway();
                    }
                    self.crashed(0, &ended, false);
                    if holds {
                        // A reload's build: exiting 4 would have a service
                        // manager start the same build again, on probation
                        // again, in a loop. Hold until the next reload (a
                        // fix, or the old build put back) or a stop.
                        if !self.hold_until_reload(&did_not_come_up(&p.to, &problems)) {
                            return self.finish(0);
                        }
                        self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
                        crashes = 0;
                        continue;
                    }
                    if p.bundled {
                        // Nothing here to put back: whoever put the new
                        // hub in place puts the old one back.
                        return self.finish(EXIT_ROLLED_BACK);
                    }
                    running = p.from.clone();
                    reload_origin = false;
                    // Its binaries are back: the file that ran before.
                    running_file = program_id(&self.hub_program());
                    continue;
                }
            }
            if stopping() {
                return self.finish(0);
            }
            match ended {
                Ended::Exited { code: Some(EXIT_SWAP), .. } => {
                    if let Some(p) = self.begin_swap(&running) {
                        reload_origin = false;
                        running_file = program_id(&self.hub_program());
                        running = version_of(&self.hub_program()).unwrap_or_else(|| p.to.clone());
                        pending = Some(p);
                    }
                }
                _ if reloaded => self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin),
                Ended::Exited { code: Some(0), .. } => return self.finish(0),
                other => {
                    crashes = if passed { 1 } else { crashes + 1 };
                    // Asked again for every stop: a probation that passed
                    // or a reload may have changed what runs.
                    let known_good = self.known_good(&running, healthy_file.as_ref() == Some(&running_file));
                    self.crashed(crashes, &other, known_good);
                    if forwarded {
                        // It failed while it drained for a reload: what
                        // starts next is the hub on disk now all the same.
                        self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
                    }
                    if RELOAD.swap(false, Ordering::SeqCst) {
                        // Asked to reload while this run failed: the hub on
                        // disk now starts at once, with no backoff and no
                        // giving up.
                        eprintln!("pill-watchdog: the hub stopped ({}) with a reload asked; starting it now", other.why());
                        // Read again even after the one above: a build put
                        // in place since is what starts.
                        self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
                        crashes = 0;
                        self.count_again();
                        continue;
                    }
                    if program_id(&self.hub_program()).is_some_and(|now| running_file.as_ref() != Some(&now)) {
                        // Another pill-hub put in place with no SIGHUP while
                        // this run failed (a deploy during the last failing
                        // boot): it starts now, read again at the top, as a
                        // reload's would, rather than be given up on with
                        // the build it replaced.
                        continue;
                    }
                    let max = self.options.max_crashes;
                    if !known_good && max > 0 && crashes >= max {
                        eprintln!("pill-watchdog: the hub stopped {crashes} times in a row before it was ever healthy ({}); giving up", other.why());
                        return self.finish(EXIT_GAVE_UP);
                    }
                    let wait = backoff(crashes, self.options.max_backoff);
                    if known_good && max > 0 && crashes >= max {
                        // A build seen healthy: what stops it (a disk, a
                        // network, a lock) may pass, and a service manager
                        // would only start it again. The address stays held.
                        let which = if running.is_empty() { String::new() } else { format!(" ({running})") };
                        eprintln!("pill-watchdog: the hub stopped {crashes} times in a row; it was healthy before{which}, so it keeps being started");
                    }
                    eprintln!("pill-watchdog: the hub stopped ({}); starting it again in {:?}", other.why(), wait);
                    self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_retry_at = Some(now_ms() + wait.as_millis() as i64);
                    let woken = nap(wait);
                    // The wait is over, before a reload's self-check (up to
                    // 30 s) runs.
                    self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_retry_at = None;
                    if woken {
                        // Asked to reload while it waited: a new hub may
                        // be in place, and is started now, its count
                        // started again.
                        crashes = 0;
                        self.count_again();
                        self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
                    }
                    continue;
                }
            }
            crashes = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_holding_page_is_small_and_says_one_thing() {
        assert!(HOLDING_PAGE.len() < 2048, "{} bytes", HOLDING_PAGE.len());
        assert!(HOLDING_PAGE.contains("<h1>Hub is restarting…</h1>"));
        assert!(HOLDING_PAGE.contains("prefers-color-scheme:dark"));
        assert!(!HOLDING_PAGE.contains('·'));
        assert!(!HOLDING_PAGE.contains("rolled back"));
        // After a reload's build did not come up: it says so, not that the
        // hub is restarting, since none will until a redeploy.
        assert!(ROLLED_BACK_PAGE.len() < 2048, "{} bytes", ROLLED_BACK_PAGE.len());
        assert!(ROLLED_BACK_PAGE.contains("<title>Update rolled back</title>"));
        assert!(ROLLED_BACK_PAGE.contains("<h1>Update rolled back</h1>"));
        assert!(ROLLED_BACK_PAGE.contains("Waiting for a redeploy."));
        assert!(!ROLLED_BACK_PAGE.contains("restarting"));
        assert!(ROLLED_BACK_PAGE.contains("prefers-color-scheme:dark"));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A pipe as the hub's: our read end, and its write end.
    #[cfg(unix)]
    fn status_pipe() -> (StatusPipe, fs::File) {
        let mut fds = [0 as RawFd; 2];
        // SAFETY: two descriptors to fill, each then owned by one File. Closed
        // on exec: no program another test starts keeps the pipe open.
        unsafe {
            assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
            for fd in fds {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            (StatusPipe::new(fs::File::from_raw_fd(fds[0]), std::io::pipe().unwrap()), fs::File::from_raw_fd(fds[1]))
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_a_hub_says_right_before_it_ends_is_heard() {
        // Its pipe ends with it, or something it started still holds it.
        for held in [false, true] {
            let (read, mut write) = status_pipe();
            let said = Arc::<Mutex<Said>>::default();
            let reader = StatusReader::start(read, said.clone());
            write.write_all(b"{\"phase\":\"healthy\"}\nnot json\n{\"phase\":\"draining\"}\n{\"phase\":\"updating\",\"part\":\"last\"}").unwrap();
            let holder = held.then(|| write.try_clone().unwrap());
            drop(write);
            let began = Instant::now();
            reader.finish();
            assert!(began.elapsed() < Duration::from_secs(2), "held {held}: {:?}", began.elapsed());
            let said = said.lock().unwrap();
            assert_eq!((said.phase_part().as_str(), said.lines, said.ever_healthy, said.updating_since.is_some()), ("updating:last", 3, true, true), "held {held}");
            drop(holder);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_written_on_without_end_is_let_go_once_the_hub_has_ended() {
        let (read, mut write) = status_pipe();
        let writer = std::thread::spawn(move || while write.write_all(b"{\"phase\":\"booting\"}\n").is_ok() {});
        let reader = StatusReader::start(read, Arc::default());
        let began = Instant::now();
        reader.finish();
        assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        // The read end is closed with the reader: the writer is told so.
        writer.join().unwrap();
    }

    /// The reader goes with the watchdog's hold on it, finished or only let go
    /// of, while the hub's end stays open, even when another program was
    /// handed a copy of the end that wakes it.
    #[cfg(unix)]
    #[test]
    fn the_pipes_reader_ends_once_it_is_woken() {
        for (finished, copied) in [(true, false), (true, true), (false, false), (false, true)] {
            let (pipe, mut write) = status_pipe();
            let copy = copied.then(|| pipe.wake.0.try_clone().unwrap());
            let said = Arc::<Mutex<Said>>::default();
            let reader = StatusReader::start(pipe, said.clone());
            write.write_all(b"{\"phase\":\"booting\"}\n").unwrap();
            let until = Instant::now() + Duration::from_secs(10);
            while said.lock().unwrap().lines == 0 {
                assert!(Instant::now() < until, "nothing heard");
                std::thread::sleep(Duration::from_millis(1));
            }
            let began = Instant::now();
            if finished {
                reader.finish();
            } else {
                let StatusReader { thread, wake, .. } = reader;
                drop(wake);
                thread.join().unwrap();
            }
            assert!(began.elapsed() < Duration::from_secs(2), "finished {finished}, copied {copied}: {:?}", began.elapsed());
            assert_eq!(write.write_all(b"x").unwrap_err().kind(), std::io::ErrorKind::BrokenPipe, "its end is closed");
            drop(copy);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_pipes_reader_never_wakes_while_the_hub_says_nothing() {
        let (StatusPipe { read, woken, wake }, mut write) = status_pipe();
        let (tells, told) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            read_lines(read, Some(woken), &OnceLock::new(), |_| {
                // SAFETY: gettid has no preconditions.
                tells.send(unsafe { libc::gettid() }).unwrap();
            });
        });
        write.write_all(b"{}\n").unwrap();
        let status = format!("/proc/self/task/{}/status", told.recv_timeout(Duration::from_secs(10)).unwrap());
        // How often it has gone to sleep so far.
        let sleeps = || -> u64 {
            let status = fs::read_to_string(&status).unwrap();
            status.lines().find_map(|line| line.strip_prefix("voluntary_ctxt_switches:")).unwrap().trim().parse().unwrap()
        };
        // Time to go to sleep after that line.
        std::thread::sleep(Duration::from_millis(100));
        let before = sleeps();
        std::thread::sleep(Duration::from_millis(500));
        let woke = sleeps() - before;
        // At 25 ms a look, it was 20.
        assert!(woke <= 2, "woken {woke} times");
        drop(wake);
        reader.join().unwrap();
    }

    /// A self-check that leaves something running with its output open is
    /// done once it has ended: what it said is heard, the rest not waited for.
    #[cfg(unix)]
    #[test]
    fn a_self_check_is_not_held_up_by_what_it_left_running() {
        let dir = scratch("self-check-left");
        let hub = dir.join("pill-hub");
        // (what it says, the version heard)
        for (said, version) in [
            (r#"echo '{"version":"0.0.1"}'; echo '{"ok":true,"version":" 1.2.3 "}'; echo done"#, Some("1.2.3")),
            (r#"printf '{"version":"1.2.4"}'"#, Some("1.2.4")),
            ("echo no version", None),
        ] {
            // Written by a program of its own, so none another test starts
            // meanwhile holds it open to write (`ETXTBSY`).
            let text = format!("#!/bin/sh\nsleep 60 &\necho $! >'{}/sleeper'\n{said}\n", dir.display());
            let mut writer = Command::new("/bin/sh").args(["-c", "cat >\"$1\" && chmod 755 \"$1\"", "sh"]).arg(&hub).stdin(Stdio::piped()).spawn().unwrap();
            writer.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            assert!(writer.wait().unwrap().success());
            let began = Instant::now();
            let heard = version_of(&hub);
            let took = began.elapsed();
            let sleeper: i32 = fs::read_to_string(dir.join("sleeper")).unwrap().trim().parse().unwrap();
            // SAFETY: the sleeper this test's program left, which outlives the
            // test: it was there all the while, and goes now.
            assert_eq!(unsafe { libc::kill(sleeper, libc::SIGKILL) }, 0, "the output was held all the while");
            assert_eq!(heard.as_deref(), version, "{said}");
            assert!(took < Duration::from_secs(10), "{said}: {took:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// The same on Windows, where what it left running holds the output open
    /// for longer than the test: a last line with no end to it is heard, and
    /// nothing is waited for.
    #[cfg(windows)]
    #[test]
    fn what_a_self_check_said_is_heard_at_once_while_its_output_is_held() {
        use std::os::windows::io::AsHandle;
        let dir = scratch("self-check-left");
        let hub = dir.join("pill-hub.cmd");
        fs::write(&hub, "@echo off\r\nstart /b cmd /c \"ping -n 30 127.0.0.1 >nul\"\r\ntype \"%~dp0said\"\r\n").unwrap();
        // (what it says, the line heard)
        for (said, heard) in [
            ("{\"version\":\"0.0.1\"}\n{\"version\":\"1.2.3\"}\ndone\n", Some("{\"version\":\"1.2.3\"}")),
            ("{\"version\":\"1.2.4\"}", Some("{\"version\":\"1.2.4\"}")),
            ("no version", None),
        ] {
            fs::write(dir.join("said"), said).unwrap();
            let mut child = Command::new(&hub).arg("self-check").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
            let out = child.stdout.take().unwrap();
            let same = out.as_handle().try_clone_to_owned().unwrap();
            assert!(child.wait().unwrap().success(), "{said}");
            let began = Instant::now();
            let last = self_check_said(out);
            let took = began.elapsed();
            assert!(windows::waiting_in(&same).is_ok(), "the output was held all the while");
            assert_eq!(last.as_deref(), heard.map(str::as_bytes), "{said}");
            assert!(took < Duration::from_secs(1), "{said}: {took:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_swap_keeps_the_old_files_and_unswaps_back() {
        let dir = scratch("swap");
        let staged = dir.join(".staging-2");
        fs::create_dir_all(&staged).unwrap();
        fs::write(dir.join("pill-hub"), "old hub").unwrap();
        fs::write(staged.join("pill-hub"), "new hub").unwrap();
        fs::write(staged.join("pill-shim"), "new shim").unwrap();
        let mut told = None;
        // The runner's own PILL_HUB_APP / PILL_HUB_PLUGINS are left out.
        let planned = plan_with_overrides(&dir, &staged, None, None, None).unwrap();
        let (swapped, added) = swap_planned(&dir, &staged, planned, |s, a| {
            told = Some((s.to_vec(), a.to_vec()));
            Ok(())
        })
        .unwrap();
        assert_eq!((swapped.clone(), added.clone()), (vec!["pill-hub".to_owned()], vec!["pill-shim".to_owned()]));
        assert_eq!(told, Some((swapped.clone(), added.clone())), "what moves is said before it moves");
        assert_eq!(fs::read_to_string(dir.join("pill-hub")).unwrap(), "new hub");
        assert_eq!(fs::read_to_string(dir.join("pill-hub.prev")).unwrap(), "old hub");
        unswap(&dir, &swapped, &added).unwrap();
        assert_eq!(fs::read_to_string(dir.join("pill-hub")).unwrap(), "old hub");
        assert!(!dir.join("pill-shim").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// The node's app at `<dir>/<name>`, of `version`, a link in it.
    #[cfg(unix)]
    fn node_app(dir: &Path, version: &str) -> PathBuf {
        let app = dir.join(NODE_APP);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join(NODE_APP_PROGRAM), format!("node {version}")).unwrap();
        std::os::unix::fs::symlink("MacOS/pill-node", app.join("Contents/node")).unwrap();
        app
    }

    /// What the app at `app` is, read through its link; none where it is not.
    #[cfg(unix)]
    fn node_in(app: &Path) -> Option<String> {
        fs::read_to_string(app.join("Contents/node")).ok()
    }

    /// The node's app is swapped whole beside the programs, only where it is
    /// asked for, and a rollback puts the old one back: no app is deleted
    /// that a node may still run in, until the next swap of it.
    #[cfg(unix)]
    #[test]
    fn the_nodes_app_is_swapped_when_it_is_named_and_put_back() {
        let dir = scratch("node-app").canonicalize().unwrap();
        let (install, staged) = staged_release(&dir);
        let (share, data) = (dir.join("share/pill"), dir.join("data"));
        fs::create_dir_all(&data).unwrap();
        let app = node_app(&share, "1");
        node_app(&staged, "2");
        let beside = |what: &str| share.join(format!("{NODE_APP}.{what}"));
        let named = app.to_str().unwrap();

        // A release holds one; it goes nowhere by that alone.
        let planned = plan_with_overrides(&install, &staged, None, None, None).unwrap();
        assert!(!planned.iter().any(|(from, _)| from == NODE_APP), "{planned:?}");

        let swap = |staged: &Path| {
            let planned = vec![plan_node_app(&install, staged, &data, named, &[]).unwrap()];
            swap_planned(&install, staged, planned, |_, _| Ok(())).unwrap()
        };
        // A node that runs in the app, by a file of it held open.
        let running = fs::File::open(app.join(NODE_APP_PROGRAM)).unwrap();
        let (swapped, added) = swap(&staged);
        assert_eq!((swapped.clone(), added.clone()), (vec![named.to_owned()], vec![]));
        assert_eq!((node_in(&app).as_deref(), node_in(&beside("prev")).as_deref()), (Some("node 2"), Some("node 1")));
        let same = |file: &fs::File, at: &Path| same_file(&info_of_file(file).unwrap(), &info_of_path(at, false).unwrap());
        assert!(same(&running, &beside("prev").join(NODE_APP_PROGRAM)), "moved, never copied or deleted");

        // Put back: the failed one is aside, whole, for a node still in it.
        let failed = fs::File::open(app.join(NODE_APP_PROGRAM)).unwrap();
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!((node_in(&app).as_deref(), node_in(&beside("failed")).as_deref()), (Some("node 1"), Some("node 2")));
        assert!(same(&running, &app.join(NODE_APP_PROGRAM)) && same(&failed, &beside("failed").join(NODE_APP_PROGRAM)) && !beside("prev").exists());
        // Done twice, as a rollback resumed does: nothing more moves.
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!((node_in(&app).as_deref(), node_in(&beside("failed")).as_deref()), (Some("node 1"), Some("node 2")));
        // Cut short between its two moves: the old one still comes back.
        fs::rename(&app, beside("prev")).unwrap();
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!((node_in(&app).as_deref(), node_in(&beside("failed")).as_deref()), (Some("node 1"), Some("node 2")));

        // The next swap of it clears both away.
        node_app(&staged, "3");
        swap(&staged);
        assert_eq!((node_in(&app).as_deref(), node_in(&beside("prev")).as_deref()), (Some("node 3"), Some("node 1")));
        assert!(!beside("failed").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_nodes_app_that_cannot_be_swapped_is_refused_before_anything_moves() {
        let dir = scratch("node-app-refused").canonicalize().unwrap();
        let (install, staged) = staged_release(&dir);
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        let app = node_app(&dir.join("share/pill"), "1");
        let refuses = |data: &Path, app: &Path, planned: &[(String, String)], why: &str| {
            let err = plan_node_app(&install, &staged, data, app.to_str().unwrap(), planned).unwrap_err();
            assert!(err.kind() == std::io::ErrorKind::InvalidInput && err.to_string().contains(why), "{why}: {err}");
        };
        refuses(&data, &app, &[], "has no new one");
        fs::create_dir(staged.join(NODE_APP)).unwrap();
        refuses(&data, &app, &[], "has no new one");
        node_app(&staged, "2");
        plan_node_app(&install, &staged, &data, app.to_str().unwrap(), &[]).unwrap();
        // By its name alone, by another's, or a way round to it.
        refuses(&data, Path::new(NODE_APP), &[], "whole path");
        refuses(&data, &dir.join("share/pill"), &[], "whole path");
        refuses(&data, &install.join("../share/pill").join(NODE_APP), &[], "whole path");
        // None there, a file, or a link to one.
        fs::create_dir_all(dir.join("other")).unwrap();
        let other = dir.join("other").join(NODE_APP);
        refuses(&data, &other, &[], "a folder of its own");
        fs::write(&other, "a file").unwrap();
        refuses(&data, &other, &[], "a folder of its own");
        fs::remove_file(&other).unwrap();
        std::os::unix::fs::symlink(&app, &other).unwrap();
        refuses(&data, &other, &[], "a folder of its own");
        // Nor by a way of writing it that the system follows the link for.
        for after in ["/", "//", "/.", "/./"] {
            let named = format!("{}{after}", other.display());
            assert!(
                fs::symlink_metadata(&named).unwrap().is_dir(),
                "the premise: {named}"
            );
            refuses(&data, Path::new(&named), &[], "a folder of its own");
        }
        // The data in it, or a folder of the release's that holds it.
        refuses(&app.join("Contents"), &app, &[], "the hub's data folder");
        refuses(&data, &app, &[("app".to_owned(), "../share/pill".to_owned())], "one holds the other");
        assert_eq!(node_in(&app).as_deref(), Some("node 1"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// However its path is written, the app is the one moved, and the old one
    /// is kept beside it, never in it.
    #[cfg(unix)]
    #[test]
    fn a_nodes_app_named_with_a_slash_or_a_dot_after_it_is_swapped_as_itself() {
        let dir = scratch("node-app-plain").canonicalize().unwrap();
        let (install, staged) = staged_release(&dir);
        let (share, data) = (dir.join("share/pill"), dir.join("data"));
        fs::create_dir_all(&data).unwrap();
        let app = node_app(&share, "1");
        node_app(&staged, "2");
        let plain = app.to_str().unwrap();
        let plan = |named: &str| plan_node_app(&install, &staged, &data, named, &[]).unwrap();
        for named in [
            format!("{plain}/"),
            format!("{plain}//"),
            format!("{plain}/."),
            format!("{plain}/./"),
            format!("{}/./{NODE_APP}", share.display()),
        ] {
            assert_eq!(
                plan(&named),
                (NODE_APP.to_owned(), plain.to_owned()),
                "{named}"
            );
        }
        let planned = vec![plan(&format!("{plain}/."))];
        let (swapped, added) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        assert_eq!(node_in(&app).as_deref(), Some("node 2"));
        assert_eq!(
            node_in(&share.join("PillNode.app.prev")).as_deref(),
            Some("node 1")
        );
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(node_in(&app).as_deref(), Some("node 1"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// A swap that fails half way and cannot be undone says both.
    #[test]
    fn a_failed_swap_says_what_did_not_go_back() {
        let dir = scratch("swap-not-back");
        let staged = dir.join(".staging-2");
        fs::create_dir_all(staged.join("app")).unwrap();
        fs::create_dir_all(dir.join("app")).unwrap();
        // `app/` is to be kept aside in itself, which no rename does, and
        // what is there by then goes with it, so it cannot be put back:
        // both fail for any user, root too.
        let err = swap_planned(&dir, &staged, vec![("app".to_owned(), "app/".to_owned())], |_, _| fs::create_dir(dir.join("app/.prev"))).unwrap_err();
        assert!(err.why.to_string().starts_with("moving "), "why it was not made comes first: {err}");
        let not_back = err.not_back.as_ref().expect("it did not go back");
        assert_eq!(err.to_string(), format!("{} (and what had moved did not all go back: {not_back})", err.why));
        assert!(not_back.to_string().starts_with("moving ") && not_back.to_string().contains(&format!(" back to {}: ", dir.join("app/").display())), "it names what did not: {not_back}");
        let (why, problem) = (format!("the swap: {}", err.why), format!("the binaries: {not_back}"));
        let made = NotMade::from(err);
        assert_eq!((made.result, made.reason, made.problems), ("rolled_back", why, vec![problem]));
        // One stopped before anything moved has nothing to put back.
        let err = swap_planned(&dir, &staged, Vec::new(), |_, _| Err(invalid("swap.json".to_owned()))).unwrap_err();
        assert!(err.not_back.is_none() && err.to_string() == "swap.json", "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_programs_go_beside_the_programs_and_the_app_goes_where_the_hub_reads_it() {
        let dir = scratch("plan");
        let install = dir.join("bin");
        let staged = install.join(".staging-2");
        fs::create_dir_all(staged.join("app")).unwrap();
        fs::create_dir_all(dir.join("share/pill/app")).unwrap();
        fs::write(dir.join("share/pill/app/index.html"), "old app").unwrap();
        fs::write(staged.join("app/index.html"), "new app").unwrap();
        fs::create_dir_all(staged.join("plugins")).unwrap();
        for name in ["pill", "pill-hub", "pill-node", "pill-gateway", "pill-watchdog", "pill-dictation-worker", "pill-shim", "pill-sendblue", "pill-linq", "pill-zoho-cliq", "pill-dropbox-sign", "pill-quickbooks", "pill-printenv", "pill-photon", "pill-whatsapp", "pill-telegram", "pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph", "pill-hub.exe"] {
            fs::write(staged.join(name), name).unwrap();
        }
        for name in ["LICENSE", "README.md", "notes"] {
            fs::write(staged.join(name), name).unwrap();
        }
        fs::write(install.join("pill-hub"), "old hub").unwrap();
        let plan = plan_with_overrides(&install, &staged, None, None, None).unwrap();
        let planned: Vec<String> = plan.iter().map(|(_, to)| to.clone()).collect();
        assert!(!planned.iter().any(|to| to.contains("LICENSE") || to.contains("README") || to == "notes"), "{planned:?}");
        // The dictation worker and every sandbox provider's program go beside the hub, which runs them from there.
        for program in ["pill-dictation-worker", "pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph"] {
            assert!(planned.iter().any(|to| to == program), "{program}: {planned:?}");
        }
        assert!(planned.contains(&"../share/pill/app".to_owned()) && planned.contains(&"../share/pill/plugins".to_owned()), "{planned:?}");
        let (swapped, added) = swap_planned(&install, &staged, plan, |_, _| Ok(())).unwrap();
        assert!(!install.join("app").exists() && !install.join("LICENSE").exists() && !install.join("README.md").exists());
        assert_eq!(fs::read_to_string(dir.join("share/pill/app/index.html")).unwrap(), "new app");
        assert_eq!(fs::read_to_string(dir.join("share/pill/app.prev/index.html")).unwrap(), "old app");
        assert!(dir.join("share/pill/plugins").is_dir());
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(fs::read_to_string(dir.join("share/pill/app/index.html")).unwrap(), "old app");
        assert!(!dir.join("share/pill/plugins").exists());
        assert_eq!(fs::read_to_string(install.join("pill-hub")).unwrap(), "old hub");

        // A release's own folder, `app/` beside the programs: it stays there.
        let flat = scratch("plan-flat");
        let staged = flat.join(".staging-3");
        fs::create_dir_all(flat.join("app")).unwrap();
        fs::write(flat.join("app/index.html"), "old").unwrap();
        fs::create_dir_all(staged.join("app")).unwrap();
        fs::write(staged.join("pill-hub"), "new").unwrap();
        let planned: Vec<String> = plan_with_overrides(&flat, &staged, None, None, None).unwrap().into_iter().map(|(_, to)| to).collect();
        assert_eq!(planned, vec!["app".to_owned(), "pill-hub".to_owned()]);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&flat);
    }

    /// A release staged in `<dir>/bin/.staging-2` with a hub, an app and
    /// plugins; the install `<dir>/bin` has an old hub.
    fn staged_release(dir: &Path) -> (PathBuf, PathBuf) {
        let install = dir.join("bin");
        let staged = install.join(".staging-2");
        fs::create_dir_all(staged.join("app")).unwrap();
        fs::create_dir_all(staged.join("plugins/telegram")).unwrap();
        fs::write(staged.join("app/index.html"), "new app").unwrap();
        fs::write(staged.join("plugins/telegram/plugin.json"), "new plugin").unwrap();
        fs::write(staged.join("pill-hub"), "new hub").unwrap();
        fs::write(install.join("pill-hub"), "old hub").unwrap();
        (install, staged)
    }

    #[test]
    fn the_app_and_plugins_go_where_pill_hub_app_and_pill_hub_plugins_say_and_come_back() {
        let dir = scratch("overrides");
        let (install, staged) = staged_release(&dir);
        // The default place is there too: the folders named win over it.
        fs::create_dir_all(dir.join("share/pill/app")).unwrap();
        fs::write(dir.join("share/pill/app/index.html"), "share app").unwrap();
        fs::create_dir_all(dir.join("srv/web/app")).unwrap();
        fs::write(dir.join("srv/web/app/index.html"), "old app").unwrap();
        // Joined part by part, so the names are the system's own (`\` on
        // Windows), as the plan gives them back.
        let app = dir.join("srv").join("web").join("app");
        let plugins = dir.join("srv").join("plugins");
        // Trailing separators and `.` parts are dropped.
        let (app_given, plugins_given) = (format!("  {}/ ", app.display()), format!("{}/./plugins//", dir.join("srv").display()));
        let planned = plan_with_overrides(&install, &staged, None, Some(&app_given), Some(&plugins_given)).unwrap();
        let to = |name: &str| planned.iter().find(|(from, _)| from == name).map(|(_, to)| to.clone()).unwrap();
        assert_eq!(to("app"), app.to_str().unwrap(), "{planned:?}");
        assert_eq!(to("plugins"), plugins.to_str().unwrap(), "{planned:?}");
        assert_eq!(to("pill-hub"), "pill-hub");

        let (swapped, added) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        assert_eq!(swapped, vec![app.to_str().unwrap().to_owned(), "pill-hub".to_owned()]);
        assert_eq!(added, vec![plugins.to_str().unwrap().to_owned()]);
        assert_eq!(fs::read_to_string(app.join("index.html")).unwrap(), "new app");
        assert_eq!(fs::read_to_string(dir.join("srv/web/app.prev/index.html")).unwrap(), "old app", "the old app beside it, in the same folder");
        assert_eq!(fs::read_to_string(plugins.join("telegram/plugin.json")).unwrap(), "new plugin");
        assert_eq!(fs::read_to_string(dir.join("share/pill/app/index.html")).unwrap(), "share app", "the default place is left alone");
        assert!(!dir.join("share/pill/plugins").exists() && !install.join("app").exists());

        // What `pending.json` keeps reads back and puts it all back, from
        // absolute and relative names alike.
        let pending = Pending { from: "0.1.0".into(), to: "0.2.0".into(), swapped, added, snapshot: dir.join("backups/pre-0.2.0"), at: 1, bundled: false, reloaded: false, stage: Stage::Hub, gateway_entered: false, rolling_back: None, rollback_id: None, kept: Vec::new() };
        let read: Pending = serde_json::from_value(serde_json::to_value(&pending).unwrap()).unwrap();
        assert_eq!(read, pending);
        unswap(&install, &read.swapped, &read.added).unwrap();
        assert_eq!(fs::read_to_string(app.join("index.html")).unwrap(), "old app");
        assert!(!dir.join("srv/web/app.prev").exists());
        assert!(!plugins.exists(), "a folder the release added goes");
        assert_eq!(fs::read_to_string(install.join("pill-hub")).unwrap(), "old hub");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_swap_into_a_named_folder_replaces_the_first_ones_prev() {
        let dir = scratch("overrides-twice");
        let (install, staged) = staged_release(&dir);
        let app = dir.join("web");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("index.html"), "v1").unwrap();
        fs::create_dir_all(dir.join("web.prev")).unwrap();
        fs::write(dir.join("web.prev/index.html"), "v0").unwrap();
        let planned = plan_with_overrides(&install, &staged, None, Some(app.to_str().unwrap()), None).unwrap();
        let (swapped, _) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        assert!(swapped.contains(&app.to_str().unwrap().to_owned()));
        assert_eq!(fs::read_to_string(dir.join("web.prev/index.html")).unwrap(), "v1");
        assert_eq!(fs::read_to_string(app.join("index.html")).unwrap(), "new app");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unset_or_empty_overrides_leave_the_app_and_plugins_where_they_went() {
        let dir = scratch("overrides-unset");
        let (install, staged) = staged_release(&dir);
        for (app, plugins) in [(None, None), (Some(""), Some("  \t"))] {
            let planned: Vec<String> = plan_with_overrides(&install, &staged, None, app, plugins).unwrap().into_iter().map(|(_, to)| to).collect();
            assert_eq!(planned, vec!["../share/pill/app".to_owned(), "pill-hub".to_owned(), "../share/pill/plugins".to_owned()]);
        }
        fs::create_dir_all(install.join("app")).unwrap();
        fs::write(install.join("app/index.html"), "old").unwrap();
        let planned: Vec<String> = plan_with_overrides(&install, &staged, None, None, Some(" ")).unwrap().into_iter().map(|(_, to)| to).collect();
        assert_eq!(planned, vec!["app".to_owned(), "pill-hub".to_owned(), "../share/pill/plugins".to_owned()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_relative_override_is_read_from_the_current_folder_the_hub_shares() {
        let dir = scratch("overrides-relative");
        let (install, staged) = staged_release(&dir);
        let planned = plan_with_overrides(&install, &staged, None, Some("./served/app/"), None).unwrap();
        let app = planned.iter().find(|(from, _)| from == "app").map(|(_, to)| PathBuf::from(to)).unwrap();
        assert_eq!(app, std::env::current_dir().unwrap().join("served/app"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_override_that_cannot_be_swapped_is_refused_before_anything_moves() {
        let dir = scratch("overrides-refused");
        let (install, staged) = staged_release(&dir);
        let (bin, inside) = (install.to_str().unwrap().to_owned(), dir.to_str().unwrap().to_owned());
        let same = dir.join("same").to_str().unwrap().to_owned();
        let up = format!("{}/x/../app", dir.display());
        let staging = staged.to_str().unwrap().to_owned();
        let cases: [(Option<&str>, Option<&str>, &str); 9] = [
            (Some("/"), None, "the root"),
            (Some("//"), None, "the root"),
            (None, Some("\\"), "the root"),
            (Some("/."), None, "no folder of its own"),
            (Some(&up), None, "`..`"),
            (Some(&bin), None, "the install folder"),
            (None, Some(&inside), "the install folder"),
            (Some(&staging), None, "the staging folder"),
            (Some(&same), Some(&same), "the same folder"),
        ];
        for (app, plugins, said) in cases {
            let err = plan_with_overrides(&install, &staged, None, app, plugins).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{app:?} {plugins:?}: {err}");
            assert!(err.to_string().contains(said), "{app:?} {plugins:?}: {err}");
        }
        assert_eq!(fs::read_to_string(install.join("pill-hub")).unwrap(), "old hub", "nothing moved");
        assert!(staged.join("app/index.html").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_on_another_disk_is_copied_beside_its_place_and_renamed_in() {
        let dir = scratch("exdev");
        let from = dir.join("staged/app");
        fs::create_dir_all(from.join("assets")).unwrap();
        fs::write(from.join("index.html"), "new").unwrap();
        fs::write(from.join("assets/a.js"), "js").unwrap();
        std::os::unix::fs::symlink("index.html", from.join("link.html")).unwrap();
        let at = dir.join("other/app");
        fs::create_dir_all(dir.join("other")).unwrap();
        // The first rename crosses disks; the one beside its place does not.
        let calls = std::cell::Cell::new(0);
        let rename = |a: &Path, b: &Path| {
            calls.set(calls.get() + 1);
            if a == from.as_path() {
                Err(std::io::Error::from_raw_os_error(libc::EXDEV))
            } else {
                fs::rename(a, b)
            }
        };
        move_in(&from, &at, rename).unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!(fs::read_to_string(at.join("index.html")).unwrap(), "new");
        assert_eq!(fs::read_to_string(at.join("assets/a.js")).unwrap(), "js");
        assert_eq!(fs::read_link(at.join("link.html")).unwrap(), PathBuf::from("index.html"));
        assert!(!dir.join("other/app.incoming").exists());
        // Any other error is said as it is, with nothing copied.
        let err = move_in(&from, &dir.join("other/app2"), |_, _| Err(std::io::Error::from_raw_os_error(libc::EACCES))).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EACCES));
        assert!(!dir.join("other/app2").exists() && !dir.join("other/app2.incoming").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unset_folders_go_where_the_hub_looks_for_them_first() {
        let dir = scratch("defaults");
        let (install, staged) = staged_release(&dir);
        fs::create_dir_all(staged.join("harnesses")).unwrap();
        let to = |name: &str| -> String {
            let planned = plan_with_overrides(&install, &staged, None, None, None).unwrap();
            planned.into_iter().find(|(from, _)| from == name).map(|(_, to)| to).unwrap()
        };
        // Nothing there yet: where install.sh puts them.
        assert_eq!((to("app"), to("plugins"), to("harnesses")), ("../share/pill/app".into(), "../share/pill/plugins".into(), "../share/pill/harnesses".into()));
        // Plugins: `../plugins` (a self-contained bundle, pill-deploy's
        // default) is read before `../share/pill/plugins`, and
        // `<install>/plugins` before both.
        fs::create_dir_all(dir.join("share/pill/plugins")).unwrap();
        assert_eq!(to("plugins"), "../share/pill/plugins");
        fs::create_dir_all(dir.join("Resources/plugins")).unwrap();
        assert_eq!(to("plugins"), "../Resources/plugins");
        fs::create_dir_all(dir.join("plugins")).unwrap();
        assert_eq!(to("plugins"), "../plugins");
        fs::create_dir_all(install.join("plugins")).unwrap();
        assert_eq!(to("plugins"), "plugins");
        // The app: only a folder with an `index.html` is one the hub serves,
        // so an empty `<install>/app` does not take it from `share/`.
        fs::create_dir_all(dir.join("Resources/app")).unwrap();
        fs::write(dir.join("Resources/app/index.html"), "bundle").unwrap();
        assert_eq!(to("app"), "../Resources/app");
        fs::create_dir_all(dir.join("share/pill/app")).unwrap();
        assert_eq!(to("app"), "../Resources/app", "share/pill/app without index.html");
        fs::write(dir.join("share/pill/app/index.html"), "share").unwrap();
        assert_eq!(to("app"), "../share/pill/app");
        fs::create_dir_all(install.join("app")).unwrap();
        assert_eq!(to("app"), "../share/pill/app", "an empty <install>/app is no app");
        fs::write(install.join("app/index.html"), "beside").unwrap();
        assert_eq!(to("app"), "app");
        // Harnesses: beside the programs when the install has them there.
        fs::create_dir_all(install.join("harnesses")).unwrap();
        assert_eq!(to("harnesses"), "harnesses");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// Cua Driver's folder is installed, upgraded and rolled back whole,
    /// where pill-node looks for it: `../share/pill/cua/`, or `cua/` beside
    /// the programs when an install keeps it there. A driver before 0.87.0
    /// has `cua-cursor-theme` beside it, a later one does not: it goes with
    /// the old folder, and is back with it.
    #[test]
    fn cua_driver_is_installed_upgraded_and_rolled_back_with_the_release() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("cua");
        let (install, staged) = staged_release(&dir);
        let stage_cua = |staged: &Path, version: &str| {
            fs::create_dir_all(staged.join("cua")).unwrap();
            let names: &[&str] = if version == "0.87.0" { &["cua-driver"] } else { &["cua-driver", "cua-cursor-theme"] };
            for name in names {
                fs::write(staged.join("cua").join(name), format!("{name} {version}")).unwrap();
                fs::set_permissions(staged.join("cua").join(name), fs::Permissions::from_mode(0o755)).unwrap();
            }
            fs::write(staged.join("cua/LICENSE-cua-driver"), "MIT License").unwrap();
        };
        // First install of it: a node from before it carried Cua Driver.
        stage_cua(&staged, "0.73.7");
        let planned = plan_with_overrides(&install, &staged, None, None, None).unwrap();
        assert!(planned.contains(&("cua".to_owned(), "../share/pill/cua".to_owned())), "{planned:?}");
        assert!(!planned.iter().any(|(from, _)| from.starts_with("cua/") || from == "cua-driver"), "never a program beside the others: {planned:?}");
        let (swapped, added) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        let driver = dir.join("share/pill/cua/cua-driver");
        assert_eq!(fs::read_to_string(&driver).unwrap(), "cua-driver 0.73.7");
        assert_eq!(fs::metadata(&driver).unwrap().permissions().mode() & 0o111, 0o111, "still a program");
        assert!(!install.join("cua-driver").exists() && !install.join("cua").exists());
        // Rolled back: gone again, as before it came.
        unswap(&install, &swapped, &added).unwrap();
        assert!(!dir.join("share/pill/cua").exists());

        // Installed, then upgraded, then the upgrade rolled back.
        let again = install.join(".staging-4");
        fs::create_dir_all(&again).unwrap();
        stage_cua(&again, "0.73.7");
        swap_planned(&install, &again, plan_with_overrides(&install, &again, None, None, None).unwrap(), |_, _| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(&driver).unwrap(), "cua-driver 0.73.7");
        let next = install.join(".staging-3");
        fs::create_dir_all(&next).unwrap();
        fs::write(next.join("pill-hub"), "newer hub").unwrap();
        stage_cua(&next, "0.87.0");
        let planned = plan_with_overrides(&install, &next, None, None, None).unwrap();
        assert!(planned.contains(&("cua".to_owned(), "../share/pill/cua".to_owned())), "where it is now: {planned:?}");
        let (swapped, added) = swap_planned(&install, &next, planned, |_, _| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(&driver).unwrap(), "cua-driver 0.87.0");
        assert!(!dir.join("share/pill/cua/cua-cursor-theme").exists(), "nothing of the old driver's is left beside the new one");
        assert_eq!(fs::read_to_string(dir.join("share/pill/cua.prev/cua-cursor-theme")).unwrap(), "cua-cursor-theme 0.73.7", "kept with it");
        assert_eq!(fs::read_to_string(dir.join("share/pill/cua.prev/cua-driver")).unwrap(), "cua-driver 0.73.7", "the old one kept for a rollback");
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(fs::read_to_string(&driver).unwrap(), "cua-driver 0.73.7", "rolled back whole");
        assert_eq!(fs::read_to_string(dir.join("share/pill/cua/cua-cursor-theme")).unwrap(), "cua-cursor-theme 0.73.7");

        // An install that keeps it beside the programs keeps it there.
        let flat = scratch("cua-flat");
        let (install, staged) = staged_release(&flat);
        fs::create_dir_all(install.join("cua")).unwrap();
        fs::write(install.join("cua/cua-driver"), "old").unwrap();
        stage_cua(&staged, "0.87.0");
        let planned = plan_with_overrides(&install, &staged, None, None, None).unwrap();
        assert!(planned.contains(&("cua".to_owned(), "cua".to_owned())), "{planned:?}");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&flat);
    }

    #[test]
    fn cua_drivers_place_is_where_pill_node_looks_first() {
        // pill-node is no dependency of the watchdog: its search is read
        // from its source, so a change to one side fails here until both
        // agree.
        let discover = include_str!("../../node/src/cua/discover.rs");
        let body = discover.split("pub fn candidates(").nth(1).expect("cua::discover::candidates").split("\n}\n").next().unwrap();
        let share = body.find(r#"up.join("share").join("pill").join("cua")"#).expect("candidates no longer looks in ../share/pill/cua: update SEARCH's cua");
        let beside = body.find(r#"dir.join("cua")"#).expect("candidates no longer looks in cua/: update SEARCH's cua");
        assert!(share < beside, "candidates' order changed: update SEARCH's cua");
        assert_eq!(SEARCH.iter().find(|(n, _, _)| *n == "cua").map(|(_, places, index)| (places.to_vec(), *index)), Some((vec!["../share/pill/cua", "cua"], false)));
        assert!(SHARED.contains(&"cua") && !BINARIES.contains(&"cua-driver"), "a folder of its own, never a program beside the others");
    }

    #[test]
    fn the_search_order_is_the_hubs() {
        // pill-hub is no dependency of the watchdog: its search is read from
        // its source, so a change to one side fails here until both agree.
        let front = include_str!("../../hub/src/front.rs");
        let config = include_str!("../../hub/src/config.rs");
        let app_near = r#"[bin.join("app"), bin.join("../share/pill/app"), bin.join("../Resources/app")].into_iter().find(|dir| dir.join("index.html").is_file())"#;
        assert!(front.contains(app_near), "front::app_near changed: update SEARCH's app");
        let searched = |name: &str| SEARCH.iter().find(|(n, _, _)| *n == name).map(|(_, places, index)| (places.to_vec(), *index)).unwrap();
        assert_eq!(searched("app"), (vec!["app", "../share/pill/app", "../Resources/app"], true));
        let body = config.split("pub(crate) fn plugins_near(").nth(1).expect("config::plugins_near").split("\n}\n").next().unwrap();
        let order = [r#"Some(dir.join("plugins"))"#, r#"up.map(|up| up.join("plugins"))"#, r#"up.map(|up| up.join("Resources").join("plugins"))"#, r#"up.map(|up| up.join("share").join("pill").join("plugins"))"#];
        let at: Vec<usize> = order.iter().map(|c| body.find(c).unwrap_or_else(|| panic!("config::plugins_near changed ({c}): update SEARCH's plugins"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "config::plugins_near's order changed: update SEARCH's plugins");
        assert!(body.contains("find(|folder| folder.is_dir())"), "config::plugins_near no longer takes any folder");
        assert_eq!(searched("plugins"), (vec!["plugins", "../plugins", "../Resources/plugins", "../share/pill/plugins"], false));
    }

    #[test]
    fn nested_overrides_and_one_holding_the_data_folder_are_refused() {
        let dir = scratch("overrides-nested");
        let (install, staged) = staged_release(&dir);
        let (outer, inner) = (dir.join("srv/p"), dir.join("srv/p/app"));
        for (app, plugins) in [(&inner, &outer), (&outer, &inner)] {
            let err = plan_with_overrides(&install, &staged, None, Some(app.to_str().unwrap()), Some(plugins.to_str().unwrap())).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
            assert!(err.to_string().contains("one holds the other"), "{err}");
        }
        let data = dir.join("var/data");
        fs::create_dir_all(&data).unwrap();
        for app in [data.clone(), dir.join("var")] {
            let err = plan_with_overrides(&install, &staged, Some(&data), Some(app.to_str().unwrap()), None).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
            assert!(err.to_string().contains("the hub's data folder") && err.to_string().contains("PILL_HUB_APP"), "{err}");
        }
        // A folder inside the data folder holds none of it: allowed.
        assert!(plan_with_overrides(&install, &staged, Some(&data), Some(data.join("web").to_str().unwrap()), None).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    // Unix only: no folder of a Windows system is surely a volume of its
    // own, and a volume mounted in a folder is a reparse point there, which
    // the swap takes for a link (moved and removed as one, never followed).
    #[cfg(unix)]
    #[test]
    fn a_mount_point_is_refused_by_name() {
        // A folder of the system that is surely its own mount.
        let mount = if cfg!(target_os = "linux") { "/proc" } else { "/dev" };
        let dir = scratch("overrides-mount");
        let (install, staged) = staged_release(&dir);
        let err = plan_with_overrides(&install, &staged, None, None, Some(mount)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
        assert!(err.to_string().contains("mount point") && err.to_string().contains("PILL_HUB_PLUGINS") && err.to_string().contains(mount), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// Runs `check` as `nobody` in a child of this process, and answers
    /// what it said; for checks of what a user who is not root may do.
    fn as_nobody(check: impl FnOnce() -> bool) -> bool {
        // SAFETY: the child calls nothing but the check and `_exit`.
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0, "fork");
        if pid == 0 {
            // SAFETY: in the child, which exits without returning.
            unsafe {
                if libc::setgid(65534) != 0 || libc::setuid(65534) != 0 {
                    libc::_exit(2);
                }
                libc::_exit(if check() { 0 } else { 1 });
            }
        }
        let mut status = 0;
        // SAFETY: our own child.
        unsafe { libc::waitpid(pid, &mut status, 0) };
        assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) != 2, "the child could not become nobody ({status})");
        libc::WEXITSTATUS(status) == 0
    }

    #[cfg(unix)]
    #[test]
    fn an_override_in_a_folder_the_watchdog_cannot_write_is_refused_by_name() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("overrides-readonly");
        let (install, staged) = staged_release(&dir);
        let (locked, open) = (dir.join("locked"), dir.join("open"));
        fs::create_dir_all(locked.join("app")).unwrap();
        fs::create_dir_all(&open).unwrap();
        for d in [&dir, &install, &staged] {
            fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).unwrap();
        let (in_locked, in_open, made_in_locked) = (locked.join("app"), open.join("app"), locked.join("not/yet/app"));
        let refused = |at: &Path| -> bool {
            plan_with_overrides(&install, &staged, None, Some(at.to_str().unwrap()), None)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::InvalidInput && e.to_string().contains("not writable") && e.to_string().contains("PILL_HUB_APP") && e.to_string().contains(locked.to_str().unwrap()))
        };
        // The plugins go beside it: their default place (`../share/pill`,
        // under the scratch folder) is checked for writing too.
        let allowed = |at: &Path| plan_with_overrides(&install, &staged, None, Some(at.to_str().unwrap()), Some(open.join("plugins").to_str().unwrap())).is_ok();
        // SAFETY: reads the process's effective user id.
        if unsafe { libc::geteuid() } == 0 {
            // Root may write anywhere: what a service user may do is
            // checked as nobody.
            assert!(as_nobody(|| refused(&in_locked)), "a read-only parent, as nobody");
            assert!(as_nobody(|| refused(&made_in_locked)), "a parent not made yet, under a read-only folder, as nobody");
            assert!(as_nobody(|| allowed(&in_open)), "a writable parent, as nobody");
        } else {
            assert!(refused(&in_locked), "a read-only parent");
            assert!(refused(&made_in_locked), "a parent not made yet, under a read-only folder");
            assert!(allowed(&in_open), "a writable parent");
            // A swap that fails anyway says which folder it was moving.
            let planned = vec![("app".to_owned(), in_locked.to_str().unwrap().to_owned())];
            let err = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap_err();
            assert!(err.to_string().contains(in_locked.to_str().unwrap()), "{err}");
            assert_eq!(err.why.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
            assert!(locked.join("app").is_dir() && staged.join("app/index.html").is_file(), "nothing moved");
        }
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_override_that_is_a_link_is_put_aside_and_back_as_a_link() {
        let dir = scratch("overrides-link");
        let (install, staged) = staged_release(&dir);
        let real = dir.join("releases/7/app");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("index.html"), "old app").unwrap();
        let link = dir.join("web");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let planned = plan_with_overrides(&install, &staged, None, Some(link.to_str().unwrap()), None).unwrap();
        let (swapped, added) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        assert!(swapped.contains(&link.to_str().unwrap().to_owned()), "{swapped:?}");
        assert!(!link.is_symlink() && link.is_dir(), "a folder of its own now");
        assert_eq!(fs::read_to_string(link.join("index.html")).unwrap(), "new app");
        assert_eq!(fs::read_link(dir.join("web.prev")).unwrap(), real, "the link is kept aside, not what it names");
        assert_eq!(fs::read_to_string(real.join("index.html")).unwrap(), "old app", "what it named is untouched");
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), real);
        assert!(!dir.join("web.prev").exists() && !dir.join("web.prev").is_symlink());
        // A link kept aside whose target went is put back all the same.
        fs::create_dir_all(staged.join("app")).unwrap();
        fs::write(staged.join("app/index.html"), "new app").unwrap();
        let planned = plan_with_overrides(&install, &staged, None, Some(link.to_str().unwrap()), None).unwrap();
        let (swapped, added) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap_or_else(|e| panic!("{e}"));
        fs::remove_dir_all(dir.join("releases")).unwrap();
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), real, "a dangling link comes back too");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_link_override_is_set_aside_and_survives_a_failed_swap() {
        let dir = scratch("overrides-dangling");
        let (install, staged) = staged_release(&dir);
        let gone = dir.join("releases/6/app");
        let link = dir.join("web");
        std::os::unix::fs::symlink(&gone, &link).unwrap();
        assert!(!link.exists() && link.is_symlink(), "dangling");
        let mut planned = plan_with_overrides(&install, &staged, None, Some(link.to_str().unwrap()), None).unwrap();
        // One more that cannot move, after the app: the swap fails half way.
        planned.push(("not-staged".to_owned(), "zz-not-staged".to_owned()));
        let mut told = None;
        let err = swap_planned(&install, &staged, planned, |s, a| {
            told = Some((s.to_vec(), a.to_vec()));
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err.why.kind(), std::io::ErrorKind::NotFound, "{err}");
        assert!(err.not_back.is_none(), "all of it went back: {err}");
        assert!(err.to_string().contains("not-staged"), "the failure is the one planned to fail, not the link: {err}");
        let (swapped, added) = told.unwrap();
        let named = link.to_str().unwrap().to_owned();
        assert!(swapped.contains(&named) && !added.contains(&named), "a dangling link is there, not new: {swapped:?} {added:?}");
        assert_eq!(fs::read_link(&link).unwrap(), gone, "the operator's link is back as it was");
        assert!(!dir.join("web.prev").is_symlink() && !dir.join("web.prev").exists());
        assert_eq!(fs::read_to_string(install.join("pill-hub")).unwrap(), "old hub", "the rest is back too");
        // And a swap that goes through keeps it aside, to put back.
        let (install, staged) = staged_release(&dir);
        let planned = plan_with_overrides(&install, &staged, None, Some(link.to_str().unwrap()), None).unwrap();
        let (swapped, added) = swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(link.join("index.html")).unwrap(), "new app");
        assert_eq!(fs::read_link(dir.join("web.prev")).unwrap(), gone);
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), gone);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_default_place_outside_the_install_in_a_folder_the_watchdog_cannot_write_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("default-readonly");
        let (install, staged) = staged_release(&dir);
        // Where the hub finds the plugins now: `<install>/../share/pill/plugins`.
        let share = dir.join("share/pill");
        fs::create_dir_all(share.join("plugins")).unwrap();
        assert_eq!(default_place(&install, "plugins"), "../share/pill/plugins");
        // The app has a place of its own, writable, so only the plugins speak.
        let web = dir.join("web/app");
        fs::create_dir_all(dir.join("web")).unwrap();
        for d in [&dir, &install, &staged, &dir.join("share"), &dir.join("web")] {
            fs::set_permissions(d, fs::Permissions::from_mode(0o777)).unwrap();
        }
        let app = web.to_str().unwrap().to_owned();
        // The folder named is the one the walk lands on: the parent, or the
        // nearest folder above it that is there.
        let refused_at = |at: &Path| -> bool {
            let names = format!("its folder {} is not writable", at.display());
            plan_with_overrides(&install, &staged, None, Some(&app), None).is_err_and(|e| {
                let said = e.to_string();
                e.kind() == std::io::ErrorKind::InvalidInput && said.contains(&names) && said.contains("plugins")
            })
        };
        let allowed = || plan_with_overrides(&install, &staged, None, Some(&app), None).is_ok();
        // SAFETY: reads the process's effective user id.
        let root = unsafe { libc::geteuid() } == 0;
        // Root may write anywhere: what a service user may do is checked
        // as nobody.
        let as_one = |check: &dyn Fn() -> bool| if root { as_nobody(check) } else { check() };
        fs::set_permissions(&share, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(as_one(&allowed), "a writable default place");
        fs::set_permissions(&share, fs::Permissions::from_mode(0o555)).unwrap();
        assert!(as_one(&|| refused_at(&share)), "a read-only folder above the default place");
        // Not made yet, nor its parent (`share/pill`): the nearest folder
        // that is (`share`), where they will be made.
        let made_in = dir.join("share");
        fs::set_permissions(&share, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&share).unwrap();
        fs::set_permissions(&made_in, fs::Permissions::from_mode(0o555)).unwrap();
        assert_eq!(default_place(&install, "plugins"), "../share/pill/plugins", "the fallback");
        assert!(as_one(&|| refused_at(&made_in)), "a fallback whose parent is not made yet, under a read-only folder");
        // Inside the install, it is the install's own: not checked here.
        fs::create_dir_all(install.join("plugins")).unwrap();
        assert!(as_one(&allowed), "a default place inside the install");
        fs::set_permissions(&made_in, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_mount_point_is_refused_naming_it_and_the_fix() {
        // `/proc` is a file system of its own under `/`.
        let err = may_swap_at("x", Path::new("/proc"), Path::new("/"), "FIX").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
        let said = err.to_string();
        assert!(said.contains("FIX") && said.contains("/proc"), "{said}");
    }

    #[test]
    fn a_default_place_on_a_mount_point_says_which_variable_moves_it() {
        assert_eq!(default_place_fix("app"), "set PILL_HUB_APP to a folder inside it");
        assert_eq!(default_place_fix("plugins"), "set PILL_HUB_PLUGINS to a folder inside it");
        for name in ["cua", "harnesses"] {
            let fix = default_place_fix(name);
            assert!(!fix.contains("set ") && !fix.contains("PILL_HUB"), "{name}: no variable moves it: {fix}");
        }
    }

    #[test]
    fn outside_install_folds_parent_parts() {
        let install = Path::new("/opt/pill/bin");
        assert_eq!(outside_install(install, "../share/pill/app"), Some(PathBuf::from("/opt/pill/share/pill/app")));
        assert_eq!(outside_install(install, "../plugins"), Some(PathBuf::from("/opt/pill/plugins")));
        assert_eq!(outside_install(install, "app"), None);
        assert_eq!(outside_install(install, "./plugins"), None);
        assert_eq!(outside_install(install, "../bin/app"), None, "back inside");
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_across_disks_cut_short_leaves_no_incoming() {
        let dir = scratch("exdev-cut");
        let from = dir.join("staged/app");
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join("index.html"), "new").unwrap();
        let at = dir.join("other/app");
        fs::create_dir_all(dir.join("other")).unwrap();
        // One a stop left before: replaced, not merged.
        fs::create_dir_all(dir.join("other/app.incoming")).unwrap();
        fs::write(dir.join("other/app.incoming/stale.js"), "stale").unwrap();
        // The copy is made; the rename into place fails.
        let rename = |a: &Path, _: &Path| -> std::io::Result<()> { Err(std::io::Error::from_raw_os_error(if a == from.as_path() { libc::EXDEV } else { libc::EIO })) };
        let err = move_in(&from, &at, rename).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EIO));
        assert!(!at.exists() && !dir.join("other/app.incoming").exists(), "the half-made copy is gone");

        // A swap clears a `.incoming` a stop left, as it does a `.prev`.
        let (install, staged) = staged_release(&dir.join("swap"));
        let web = dir.join("web");
        fs::create_dir_all(dir.join("web.incoming")).unwrap();
        let planned = plan_with_overrides(&install, &staged, None, Some(web.to_str().unwrap()), None).unwrap();
        swap_planned(&install, &staged, planned, |_, _| Ok(())).unwrap();
        assert!(!dir.join("web.incoming").exists());
        assert_eq!(fs::read_to_string(web.join("index.html")).unwrap(), "new app");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_puts_the_databases_back_and_keeps_the_failed_runs() {
        let dir = scratch("snap");
        fs::write(dir.join("record.db"), "v1").unwrap();
        fs::write(dir.join("keys.db"), "keys").unwrap();
        fs::write(dir.join("notes.txt"), "not a database").unwrap();
        let snap = snapshot(&dir, "v0.2.0").unwrap();
        assert!(snap.ends_with("backups/pre-0.2.0"));
        fs::write(dir.join("record.db"), "migrated").unwrap();
        fs::write(dir.join("record.db-wal"), "wal").unwrap();
        let kept = restore(&dir, &snap, "0.2.0").unwrap();
        assert_eq!(fs::read_to_string(dir.join("record.db")).unwrap(), "v1");
        assert_eq!(fs::read_to_string(dir.join("keys.db")).unwrap(), "keys");
        assert!(!dir.join("record.db-wal").exists());
        assert!(!snap.join("notes.txt").exists());
        // What the failed run wrote is kept, not overwritten.
        assert!(kept.starts_with(dir.join("backups")) && kept.file_name().unwrap().to_str().unwrap().starts_with("failed-0.2.0-"), "{}", kept.display());
        assert_eq!(fs::read_to_string(kept.join("record.db")).unwrap(), "migrated");
        assert_eq!(fs::read_to_string(kept.join("record.db-wal")).unwrap(), "wal");
        assert_eq!(fs::read_to_string(kept.join("keys.db")).unwrap(), "keys");
        assert_eq!(fs::read_to_string(dir.join("notes.txt")).unwrap(), "not a database");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hot_journal_goes_with_its_database_both_ways() {
        // A journal the old hub left goes into the snapshot with its
        // database, and comes back with it.
        let dir = scratch("journal");
        fs::write(dir.join("record.db"), "v1, torn").unwrap();
        fs::write(dir.join("record.db-journal"), "v1's hot journal").unwrap();
        fs::write(dir.join("keys.db"), "keys").unwrap();
        let snap = snapshot(&dir, "0.2.0").unwrap();
        assert_eq!(fs::read_to_string(snap.join("record.db-journal")).unwrap(), "v1's hot journal");
        fs::write(dir.join("record.db"), "migrated").unwrap();
        fs::write(dir.join("record.db-journal"), "the failed run's hot journal").unwrap();
        let kept = restore(&dir, &snap, "0.2.0").unwrap();
        assert_eq!(fs::read_to_string(dir.join("record.db")).unwrap(), "v1, torn");
        assert_eq!(fs::read_to_string(dir.join("record.db-journal")).unwrap(), "v1's hot journal");
        assert_eq!(fs::read_to_string(kept.join("record.db-journal")).unwrap(), "the failed run's hot journal");
        let _ = fs::remove_dir_all(&dir);

        // A journal only the failed run left is moved aside: never left
        // beside a database restored without one, to be played onto it.
        let dir = scratch("journal-stale");
        fs::write(dir.join("record.db"), "v1").unwrap();
        let snap = snapshot(&dir, "0.2.0").unwrap();
        assert!(!snap.join("record.db-journal").exists());
        fs::write(dir.join("record.db"), "half migrated").unwrap();
        fs::write(dir.join("record.db-journal"), "the failed run's hot journal").unwrap();
        fs::write(dir.join("usage.db-journal"), "another").unwrap();
        let kept = restore(&dir, &snap, "0.2.0").unwrap();
        assert_eq!(fs::read_to_string(dir.join("record.db")).unwrap(), "v1");
        assert!(!dir.join("record.db-journal").exists() && !dir.join("usage.db-journal").exists());
        assert_eq!(fs::read_to_string(kept.join("record.db-journal")).unwrap(), "the failed run's hot journal");
        assert_eq!(fs::read_to_string(kept.join("usage.db-journal")).unwrap(), "another");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn while_holding_pill_json_and_healthz_are_read_from_any_origin_and_nothing_else_is() {
        let health = || json!({ "ok": false, "phase": "updating", "holding": true });
        let lines = |answer: &str| answer.split("\r\n\r\n").next().unwrap().to_ascii_lowercase();
        for target in ["/pill.json", "/healthz", "/healthz?probe=1"] {
            let answer = holding_answer(&format!("GET {target} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\n\r\n"), health);
            let head = lines(&answer);
            assert!(head.starts_with("http/1.1 503 "), "{head}");
            assert!(head.split("\r\n").any(|l| l == "access-control-allow-origin: *"), "{target}: {head}");
            assert!(!head.contains("access-control-allow-credentials"), "{head}");
            let body: Value = serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert!(body.is_object(), "{target}");
        }
        let pill = holding_answer("GET /pill.json HTTP/1.1\r\n\r\n", health);
        assert!(pill.ends_with(r#"{"restarting":true,"url":"/"}"#) || pill.ends_with(r#"{"url":"/","restarting":true}"#), "{pill}");
        for target in ["/pill.json", "/healthz"] {
            let answer = holding_answer(&format!("OPTIONS {target} HTTP/1.1\r\norigin: https://app.pill.link\r\naccess-control-request-method: GET\r\n\r\n"), || panic!("a preflight says no health"));
            let head = lines(&answer);
            assert!(head.starts_with("http/1.1 204 "), "{head}");
            for line in ["access-control-allow-origin: *", "access-control-allow-methods: get, head", "allow: get, head, options"] {
                assert!(head.split("\r\n").any(|l| l == line), "{target} {line}: {head}");
            }
            assert!(!head.contains("content-length") && !head.contains("credentials"), "{head}");
        }
        // The holding page, and paths only like the public ones, say nothing of CORS.
        for request in ["GET / HTTP/1.1\r\n\r\n", "GET /pill.json/x HTTP/1.1\r\n\r\n", "GET /healthzz HTTP/1.1\r\n\r\n", "OPTIONS / HTTP/1.1\r\n\r\n"] {
            let answer = holding_answer(request, health);
            assert!(!lines(&answer).contains("access-control-"), "{request:?}: {answer}");
        }
    }

    #[test]
    fn healthz_while_holding_says_the_crashes_and_the_phase() {
        let said = Said { phase: "booting".into(), ..Said::default() };
        let quiet = holding_health(&said, &Crashes::default());
        assert_eq!(quiet["phase"], "booting");
        assert_eq!(quiet["crash_count"], 0);
        assert_eq!(quiet["last_exit"], Value::Null);
        assert_eq!((quiet["ok"].clone(), quiet["holding"].clone()), (json!(false), json!(true)));
        let crashing = Crashes { count: 2, last_exit: Some("exit 1".into()), ..Crashes::default() };
        let looped = holding_health(&said, &crashing);
        assert_eq!(looped["phase"], "crashed");
        assert_eq!(looped["crash_count"], 2);
        assert_eq!(looped["last_exit"], "exit 1");
        // A run that is migrating still shows its step.
        let migrating = Said { phase: "migrating_schema".into(), step: Some(1), total: Some(3), lines: 7, ..Said::default() };
        let shown = holding_health(&migrating, &crashing);
        assert_eq!((shown["phase"].clone(), shown["step"].clone(), shown["total"].clone(), shown["lines"].clone()), (json!("migrating_schema"), json!(1), json!(3), json!(7)));
        assert_eq!(holding_health(&Said { phase: "healthy".into(), ..Said::default() }, &Crashes::default())["phase"], "updating");
    }

    #[test]
    fn healthz_while_holding_says_the_part_how_long_and_how_the_last_run_ended() {
        let mut said = Said::default();
        let at = Instant::now();
        said.hear(&json!({ "phase": "booting", "part": "clients", "detail": "the feed" }), at);
        let crashing = Crashes {
            count: 7,
            last_exit: Some("stalled".into()),
            last_phase: Some("booting:clients".into()),
            last_error: Some("it said nothing for too long while booting:clients".into()),
            next_retry_at: Some(now_ms() + 30_000),
            known_good: true,
        };
        let shown = holding_health(&said, &crashing);
        // What was there before is all still there, as it was.
        for key in ["ok", "phase", "step", "total", "lines", "holding", "crash_count", "last_exit"] {
            assert!(shown.get(key).is_some(), "{key} in {shown}");
        }
        assert_eq!((shown["phase"].clone(), shown["crash_count"].clone(), shown["last_exit"].clone()), (json!("crashed"), json!(7), json!("stalled")));
        assert_eq!((shown["part"].clone(), shown["detail"].clone()), (json!("clients"), json!("the feed")));
        assert!(shown["phase_elapsed_ms"].is_u64(), "{shown}");
        assert_eq!(shown["last_phase"], "booting:clients");
        assert_eq!(shown["last_error"], "it said nothing for too long while booting:clients");
        let next = shown["next_retry_ms"].as_i64().unwrap();
        assert!((25_000..=30_000).contains(&next), "{shown}");
        assert_eq!(shown["known_good"], true);
        // Not waiting: no next start, and a start long past says 0, not less.
        let quiet = holding_health(&Said::default(), &Crashes::default());
        assert_eq!((quiet["next_retry_ms"].clone(), quiet["known_good"].clone(), quiet["part"].clone()), (Value::Null, json!(false), Value::Null));
        let past = holding_health(&said, &Crashes { next_retry_at: Some(now_ms() - 5_000), ..Crashes::default() });
        assert_eq!(past["next_retry_ms"], 0);
    }

    #[test]
    fn the_part_of_a_phase_and_how_long_it_has_been_in_it_go_by_phase_lines_not_beats() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut said = Said::default();
        said.hear(&json!({ "phase": "booting", "part": "clients", "seq": 1 }), at(10));
        assert_eq!((said.phase_part(), said.phase_since, said.lines), ("booting:clients".into(), at(10), 1));
        // A beat of the same phase, naming no part: the part stays, and so
        // does when it began; the line is a sign of life all the same.
        said.hear(&json!({ "phase": "booting", "kind": "beat" }), at(500));
        assert_eq!((said.phase_part(), said.phase_since, said.last), ("booting:clients".into(), at(10), at(500)));
        // A beat that names the part, and says more.
        said.hear(&json!({ "phase": "booting", "part": "clients", "kind": "beat", "detail": "1200 rows" }), at(900));
        assert_eq!((said.phase_since, said.detail.as_deref()), (at(10), Some("1200 rows")));
        // A line with no phase: alive, nothing moves.
        said.hear(&json!({ "kind": "beat" }), at(950));
        assert_eq!((said.phase_part(), said.last, said.lines), ("booting:clients".into(), at(950), 4));
        // Another part of the same phase: a new start, the detail gone.
        said.hear(&json!({ "phase": "booting", "part": "places" }), at(1_000));
        assert_eq!((said.phase_part(), said.phase_since, said.detail.clone()), ("booting:places".into(), at(1_000), None));
        // Another phase with no part clears it, even on a beat.
        said.hear(&json!({ "phase": "binding", "kind": "beat" }), at(1_200));
        assert_eq!((said.phase_part(), said.phase_since), ("binding".into(), at(1_200)));
        said.hear(&json!({ "phase": "binding", "part": "nodes" }), at(1_300));
        said.hear(&json!({ "phase": "binding", "kind": "tick" }), at(1_700));
        assert_eq!((said.phase_part(), said.phase_since), ("binding:nodes".into(), at(1_300)));
        // A migration's ticks keep its step and when it began.
        said.hear(&json!({ "phase": "migrating_schema", "step": 1, "total": 2 }), at(2_000));
        said.hear(&json!({ "phase": "migrating_schema", "step": 1, "total": 2, "kind": "tick" }), at(2_500));
        assert_eq!((said.phase_since, said.step, said.total), (at(2_000), Some(1), Some(2)));
        said.hear(&json!({ "phase": "healthy" }), at(3_000));
        assert_eq!((said.healthy_since, said.ever_healthy, said.part.clone()), (Some(at(3_000)), true, None));
        said.hear(&json!({ "phase": "healthy", "kind": "beat" }), at(4_000));
        assert_eq!((said.healthy_since, said.phase_since), (Some(at(3_000)), at(3_000)));
        // An empty part names none; a long detail is cut.
        said.hear(&json!({ "phase": "booting", "part": "" }), at(5_000));
        assert_eq!((said.part.clone(), said.phase_part()), (None, "booting".into()));
        said.hear(&json!({ "phase": "booting", "kind": "beat", "detail": "é".repeat(1_000) }), at(5_100));
        assert_eq!(said.detail.as_ref().map(|d| d.chars().count()), Some(DETAIL_MAX_CHARS));
    }

    #[test]
    fn a_stall_says_the_part_it_was_in() {
        let stalled = Ended::Stalled { phase: "booting".into(), part: Some("clients".into()) };
        assert_eq!(stalled.why(), "it said nothing for too long while booting:clients");
        assert_eq!(stalled.short(), "stalled");
        assert_eq!(Ended::Stalled { phase: "binding".into(), part: None }.why(), "it said nothing for too long while binding");
    }

    #[test]
    fn the_wait_between_starts_doubles_from_250ms_up_to_its_cap_and_never_overflows() {
        let cap = Duration::from_millis(DEFAULT_MAX_BACKOFF_MS);
        let waits: Vec<u64> = (0..10).map(|n| backoff(n, cap).as_millis() as u64).collect();
        assert_eq!(waits, [250, 500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000]);
        for n in [40, 63, 64, 1_000, u32::MAX] {
            assert_eq!(backoff(n, cap), cap, "{n}");
            assert_eq!(backoff(n, Duration::from_millis(MAX_MAX_BACKOFF_MS)), Duration::from_millis(MAX_MAX_BACKOFF_MS), "{n}");
        }
    }

    #[test]
    fn max_crashes_may_be_0_and_the_backoff_cap_is_kept_within_bounds() {
        let with = |vars: &[(&str, &str)]| {
            let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
            Options::from_vars(PathBuf::from("/tmp/d"), "127.0.0.1:0".into(), move |name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
        };
        let plain = with(&[]);
        assert_eq!((plain.max_crashes, plain.max_backoff), (DEFAULT_MAX_CRASHES, Duration::from_millis(DEFAULT_MAX_BACKOFF_MS)));
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_CRASHES", "0")]).max_crashes, 0);
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_CRASHES", " 9 ")]).max_crashes, 9);
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_CRASHES", "nope")]).max_crashes, DEFAULT_MAX_CRASHES);
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_CRASHES", "99999999999")]).max_crashes, u32::MAX);
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_BACKOFF_MS", "5")]).max_backoff, Duration::from_millis(MIN_MAX_BACKOFF_MS));
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_BACKOFF_MS", "9000000")]).max_backoff, Duration::from_millis(MAX_MAX_BACKOFF_MS));
        assert_eq!(with(&[("PILL_WATCHDOG_MAX_BACKOFF_MS", "2500")]).max_backoff, Duration::from_millis(2_500));
        // The gateway's stage: above pill-hub's own drain (120 s) with the
        // stop after it, and above its hello wait (30 s).
        assert_eq!((plain.gateway_drain, plain.gateway_start), (Duration::from_secs(190), Duration::from_secs(60)));
        assert!(plain.gateway_drain >= Duration::from_secs(120 + 60), "{:?}", plain.gateway_drain);
        let short = with(&[("PILL_WATCHDOG_GATEWAY_DRAIN_MS", "3000"), ("PILL_WATCHDOG_GATEWAY_START_MS", "1500")]);
        assert_eq!((short.gateway_drain, short.gateway_start), (Duration::from_millis(3_000), Duration::from_millis(1_500)));
    }

    /// `pending.json` from before the stages, or with one this watchdog
    /// does not know, reads as the hub's stage, and loses nothing it would
    /// put back; the gateway's reads back as written.
    #[test]
    fn a_pending_json_from_before_the_stages_is_in_the_hubs() {
        let old = json!({ "from": "0.1.0", "to": "0.2.0", "swapped": ["pill-hub", "pill-gateway"], "snapshot": "/d/backups/pre-0.2.0", "at": 1 });
        let read: Pending = serde_json::from_value(old).unwrap();
        assert_eq!((read.stage, read.swapped.len(), read.bundled, read.reloaded, read.gateway_entered), (Stage::Hub, 2, false, false, false));
        // Any shape of `stage` reads: never a lost `pending.json`.
        for (said, stage) in [
            (json!("gateway"), Stage::Gateway),
            (json!("hub"), Stage::Hub),
            (json!("later"), Stage::Hub),
            (json!(null), Stage::Hub),
            (json!(3), Stage::Hub),
            (json!({ "name": "gateway" }), Stage::Hub),
            (json!(["gateway"]), Stage::Hub),
            (json!(true), Stage::Hub),
        ] {
            let mut value = serde_json::to_value(&read).unwrap();
            value["stage"] = said.clone();
            let back: Pending = serde_json::from_value(value).unwrap_or_else(|err| panic!("{said}: {err}"));
            assert_eq!(back.stage, stage, "{said}");
            assert_eq!(back.snapshot, read.snapshot);
        }
        let gateway = Pending { stage: Stage::Gateway, gateway_entered: true, ..read };
        let written = serde_json::to_value(&gateway).unwrap();
        assert_eq!((&written["stage"], &written["gateway_entered"]), (&json!("gateway"), &json!(true)));
        assert_eq!(serde_json::from_value::<Pending>(written).unwrap(), gateway);
    }

    /// What `/healthz` says of the gateway: nothing, `none`, `ready` or a
    /// word not known lets the update through at once, as before.
    #[test]
    fn a_hub_that_says_nothing_of_its_gateway_is_through_at_once() {
        for health in [json!({ "ok": true }), json!({ "ok": true, "gateway_upgrade": "none" }), json!({ "ok": true, "gateway_upgrade": "ready" }), json!({ "ok": true, "gateway_upgrade": "later" }), json!({ "ok": true, "gateway_upgrade": 3 })] {
            assert_eq!(GatewayUpgrade::of(&health), GatewayUpgrade::Settled, "{health}");
        }
        assert_eq!(GatewayUpgrade::of(&json!({ "gateway_upgrade": "waiting" })), GatewayUpgrade::Waiting);
        assert_eq!(GatewayUpgrade::of(&json!({ "gateway_upgrade": "draining" })), GatewayUpgrade::Draining);
        assert_eq!(GatewayUpgrade::of(&json!({ "gateway_upgrade": "starting" })), GatewayUpgrade::Starting);
        assert_eq!(GatewayUpgrade::of(&json!({ "gateway_upgrade": "degraded" })), GatewayUpgrade::Degraded);
    }

    /// The gateway's stage: a slow drain is waited for up to its own budget
    /// and never failed for the hub's probation being over; the start has
    /// its own budget from when the new gateway is started; trouble, or a
    /// `/healthz` that does not answer three times in a row fails it.
    #[test]
    fn the_gateways_stage_waits_out_a_slow_drain_and_fails_a_new_gateway_in_trouble() {
        let budgets = GatewayBudgets { drain: Duration::from_secs(190), start: Duration::from_secs(60), settle: Duration::from_secs(3) };
        let said = |word: &str| Some(json!({ "status": 200, "ok": true, "gateway_upgrade": word }));
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);

        // Draining well past the hub's 20 s, then a new one started and ready.
        let mut probe = GatewayProbe::new(GatewayUpgrade::Waiting);
        probe.since = t0;
        for s in [1, 20, 60, 130, 185] {
            assert_eq!(probe.hear(said("draining"), at(s), budgets), None, "{s} s");
        }
        assert_eq!(probe.hear(said("starting"), at(188), budgets), None, "the drain is over: the start's own budget now");
        assert_eq!(probe.hear(said("starting"), at(230), budgets), None, "past the drain budget, in the start's");
        assert_eq!(probe.hear(said("ready"), at(232), budgets), None, "ready, not yet for the settle");
        assert_eq!(probe.hear(said("ready"), at(234), budgets), None);
        assert_eq!(probe.hear(said("ready"), at(235), budgets), Some(Ok(())), "ready for the whole settle");

        // A drain that never ends.
        let mut probe = GatewayProbe::new(GatewayUpgrade::Draining);
        probe.since = t0;
        let failed = probe.hear(said("draining"), at(191), budgets).unwrap().unwrap_err();
        assert!(failed.contains("draining for longer than 190 s"), "{failed}");

        // A new one that never says hello.
        let mut probe = GatewayProbe::new(GatewayUpgrade::Starting);
        probe.since = t0;
        probe.starting = Some(t0);
        let failed = probe.hear(said("starting"), at(61), budgets).unwrap().unwrap_err();
        assert!(failed.contains("did not say hello"), "{failed}");

        // The hub says it is in trouble.
        let mut probe = GatewayProbe::new(GatewayUpgrade::Draining);
        let failed = probe.hear(said("degraded"), Instant::now(), budgets).unwrap().unwrap_err();
        assert!(failed.contains("degraded"), "{failed}");

        // `/healthz` does not answer three times in a row (two are forgiven
        // once it answers again).
        let mut probe = GatewayProbe::new(GatewayUpgrade::Draining);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert_eq!(probe.hear(said("draining"), Instant::now(), budgets), None);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert!(probe.hear(None, Instant::now(), budgets).unwrap().unwrap_err().contains("3 times in a row"));
    }

    const PROBE_BUDGETS: GatewayBudgets = GatewayBudgets { drain: Duration::from_secs(190), start: Duration::from_secs(60), settle: Duration::from_secs(3) };

    /// `/healthz` of a hub whose gateway is `word`: healthy, or its runner
    /// stalled.
    fn runner_said(runner: &str, word: &str) -> Option<Value> {
        let ok = runner != "stalled";
        Some(json!({ "status": if ok { 200 } else { 503 }, "ok": ok, "phase": "healthy", "version": "0.2.0", "gateway_upgrade": word, "runner": runner, "runner_lag_ms": if ok { 12 } else { 60_186 }, "runner_rev_lag": 4 }))
    }

    /// A hub that fails `/healthz` for less than the grace is no failed
    /// update, however often, as long as it is healthy in between; one that
    /// fails it for the whole grace is, and says what `/healthz` said.
    #[test]
    fn a_healthz_that_fails_for_a_moment_is_waited_out_and_one_that_keeps_failing_is_not() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let hear = |probe: &mut GatewayProbe, runner: &str, word: &str, ms: u64| probe.hear(runner_said(runner, word), at(ms), PROBE_BUDGETS);

        // One poll of it, then again for just under the grace.
        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Draining, t0);
        assert_eq!(hear(&mut probe, "stalled", "draining", 250), None, "one poll");
        assert_eq!(hear(&mut probe, "healthy", "draining", 1_250), None);
        assert_eq!(probe.unhealthy_since, None);
        for ms in (2_000..12_000).step_by(250) {
            assert_eq!(hear(&mut probe, "stalled", "draining", ms), None, "{ms} ms");
        }
        assert_eq!(hear(&mut probe, "healthy", "starting", 12_000), None, "healthy again: the streak is over");
        assert_eq!(hear(&mut probe, "stalled", "starting", 12_250), None, "a new streak");
        assert_eq!(hear(&mut probe, "healthy", "ready", 13_000), None);
        assert_eq!(hear(&mut probe, "healthy", "ready", 16_000), Some(Ok(())));

        // The whole grace; a poll with no answer in it ends no streak.
        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Draining, t0);
        assert_eq!(hear(&mut probe, "stalled", "draining", 1_000), None);
        assert_eq!(probe.hear(None, at(5_000), PROBE_BUDGETS), None);
        assert_eq!(hear(&mut probe, "stalled", "draining", 10_999), None);
        let failed = hear(&mut probe, "stalled", "draining", 11_000).unwrap().unwrap_err();
        assert!(failed.contains("60186") && failed.ends_with(" for 10 s while the gateway was draining"), "{failed}");

        // 200 with `ok` false is no better.
        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
        let not_ok = || Some(json!({ "status": 200, "ok": false }));
        assert_eq!(probe.hear(not_ok(), at(0), PROBE_BUDGETS), None);
        assert_eq!(probe.last, GatewayUpgrade::Starting, "it named no stage: not taken for ready");
        assert!(probe.hear(not_ok(), at(10_000), PROBE_BUDGETS).unwrap().is_err());
    }

    /// At the end of the hub's own stage too: a `/healthz` that fails for a
    /// moment is asked again, and the first healthy answer ends it; one that
    /// fails for the whole grace fails the stage, and never later than that.
    #[test]
    fn a_healthz_that_fails_for_a_moment_at_the_end_of_the_hubs_stage_is_asked_again() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let probation = Duration::from_millis(DEFAULT_PROBATION_MS);
        let stalled = |word| runner_said("stalled", word).unwrap();
        let healthy = |word| runner_said("healthy", word).unwrap();

        // Healthy at once, wherever its gateway is.
        for (word, gateway) in [("none", GatewayUpgrade::Settled), ("ready", GatewayUpgrade::Settled), ("waiting", GatewayUpgrade::Waiting), ("starting", GatewayUpgrade::Starting)] {
            assert_eq!(HubProbe::new_at(probation, t0).hear(Some(&healthy(word)), t0), Some(Ok(gateway)), "{word}");
        }

        // Failing for just under the grace, then healthy.
        let mut probe = HubProbe::new_at(probation, t0);
        for ms in (0..10_000).step_by(250) {
            assert_eq!(probe.hear(Some(&stalled("waiting")), at(ms)), None, "{ms} ms");
        }
        assert_eq!(probe.hear(Some(&healthy("waiting")), at(9_999)), Some(Ok(GatewayUpgrade::Waiting)));

        // The whole grace: failed, with what it said and nothing added.
        let mut probe = HubProbe::new_at(probation, t0);
        assert_eq!(probe.hear(Some(&stalled("waiting")), at(500)), None);
        assert_eq!(probe.hear(Some(&stalled("waiting")), at(10_499)), None);
        assert_eq!(probe.hear(Some(&stalled("waiting")), at(10_500)), Some(Err(stalled("waiting").to_string())));

        // 200 with `ok` false, or a failure that names no gateway, is no
        // healthy hub.
        for said in [json!({ "status": 200, "ok": false }), json!({ "status": 503, "ok": true })] {
            assert_eq!(HubProbe::new_at(probation, t0).hear(Some(&said), t0), None, "{said}");
        }

        // Not answering: three times in a row, and no answer in between
        // makes the grace longer.
        let mut probe = HubProbe::new_at(probation, t0);
        assert_eq!(probe.hear(None, at(0)), None);
        assert_eq!(probe.hear(None, at(250)), None);
        assert_eq!(probe.hear(Some(&stalled("waiting")), at(500)), None, "it answered: counted anew");
        assert_eq!(probe.hear(None, at(750)), None);
        assert_eq!(probe.hear(None, at(1_000)), None);
        assert_eq!(probe.hear(None, at(1_250)), Some(Err("nothing".into())));
        let mut probe = HubProbe::new_at(probation, t0);
        assert_eq!(probe.hear(None, at(0)), None);
        assert_eq!(probe.hear(None, at(10_000)), Some(Err("nothing".into())));

        // A gateway in trouble is not waited for, healthy or not.
        for said in [stalled("degraded"), healthy("degraded")] {
            assert_eq!(HubProbe::new_at(probation, t0).hear(Some(&said), t0), Some(Ok(GatewayUpgrade::Degraded)));
        }

        // Never longer than the probation itself: none, for one of 0.
        let mut probe = HubProbe::new_at(Duration::from_millis(600), t0);
        assert_eq!(probe.hear(Some(&stalled("waiting")), at(0)), None);
        assert_eq!(probe.hear(Some(&stalled("waiting")), at(599)), None);
        assert!(probe.hear(Some(&stalled("waiting")), at(600)).unwrap().is_err());
        assert!(HubProbe::new_at(Duration::ZERO, t0).hear(Some(&stalled("waiting")), t0).unwrap().is_err());
    }

    /// What does not wait for the grace: a gateway said to be in trouble,
    /// and the budgets, which run on through failures.
    #[test]
    fn a_failing_healthz_still_fails_at_once_on_a_degraded_gateway_or_a_spent_budget() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);

        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
        assert_eq!(probe.hear(runner_said("stalled", "degraded"), at(1), PROBE_BUDGETS), Some(Err(degraded_said())));
        assert_eq!(probe.last, GatewayUpgrade::Degraded);

        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Draining, t0);
        assert_eq!(probe.hear(runner_said("healthy", "draining"), at(189), PROBE_BUDGETS), None);
        let failed = probe.hear(runner_said("stalled", "draining"), at(191), PROBE_BUDGETS).unwrap().unwrap_err();
        assert!(failed.contains("draining for longer than 190 s"), "{failed}");

        // A new gateway first said started by an answer that failed: its
        // budget runs from there.
        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Draining, t0);
        assert_eq!(probe.hear(runner_said("stalled", "starting"), at(5), PROBE_BUDGETS), None);
        assert_eq!(probe.starting, Some(at(5)));
        assert_eq!(probe.hear(runner_said("healthy", "starting"), at(65), PROBE_BUDGETS), None);
        assert!(probe.hear(runner_said("healthy", "starting"), at(66), PROBE_BUDGETS).unwrap().unwrap_err().contains("did not say hello"));
    }

    /// A failure breaks the settle, which begins again; past the start's
    /// budget too, where no failure to say hello is made of it. A hub that
    /// goes on failing now and then is not waited for without end.
    #[test]
    fn a_failing_healthz_begins_the_settle_again_but_not_for_ever() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);

        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
        assert_eq!(probe.hear(runner_said("healthy", "ready"), at(58), PROBE_BUDGETS), None);
        assert_eq!(probe.hear(runner_said("stalled", "ready"), at(60), PROBE_BUDGETS), None);
        assert_eq!(probe.hear(None, at(61), PROBE_BUDGETS), None);
        assert_eq!(probe.hear(runner_said("healthy", "ready"), at(62), PROBE_BUDGETS), None, "4 s since the first ready, not without a break");
        assert_eq!(probe.hear(runner_said("healthy", "ready"), at(65), PROBE_BUDGETS), Some(Ok(())));

        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
        let ended = (1..200).find_map(|s| probe.hear(runner_said(if s % 2 == 0 { "stalled" } else { "healthy" }, "ready"), at(s), PROBE_BUDGETS).map(|verdict| (s, verdict)));
        let (s, verdict) = ended.expect("it ends");
        assert_eq!(s, 66, "past the start's budget and a settle, from the first ready at 1 s");
        assert!(verdict.unwrap_err().contains("on and off"));
    }

    /// A gateway that was ready, fell over and is ready again has the whole
    /// grace for a failure after that: the time since it was first ready,
    /// before it fell over, does not cut it short.
    #[test]
    fn a_gateway_ready_again_after_a_restart_has_the_whole_grace() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        for fell_to in ["starting", "waiting", "draining"] {
            let ready_again = || {
                let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
                assert_eq!(probe.hear(runner_said("healthy", "ready"), at(2_000), PROBE_BUDGETS), None);
                assert_eq!(probe.hear(runner_said("healthy", fell_to), at(3_000), PROBE_BUDGETS), None);
                assert_eq!(probe.first_ready, None, "{fell_to}");
                assert_eq!(probe.hear(runner_said("healthy", "ready"), at(59_500), PROBE_BUDGETS), None);
                for ms in (62_000..72_000).step_by(250) {
                    assert_eq!(probe.hear(runner_said("stalled", "ready"), at(ms), PROBE_BUDGETS), None, "{fell_to}: {ms} ms");
                }
                probe
            };
            // Healthy again just inside the grace: through, a settle later.
            let mut probe = ready_again();
            assert_eq!(probe.hear(runner_said("healthy", "ready"), at(71_999), PROBE_BUDGETS), None);
            assert_eq!(probe.hear(runner_said("healthy", "ready"), at(74_999), PROBE_BUDGETS), Some(Ok(())), "{fell_to}");
            // Not healthy by its end: failed for that, not for "on and off".
            let failed = ready_again().hear(runner_said("stalled", "ready"), at(72_000), PROBE_BUDGETS).unwrap().unwrap_err();
            assert!(failed.ends_with(" for 10 s while the gateway was ready"), "{fell_to}: {failed}");
        }

        // Falling over again and again is still bounded, by the start's
        // budget from the first start.
        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
        let ended = (1..200).find_map(|s| probe.hear(runner_said("healthy", if s % 2 == 0 { "starting" } else { "ready" }), at(s * 1_000), PROBE_BUDGETS).map(|verdict| (s, verdict)));
        let (s, verdict) = ended.expect("it ends");
        assert_eq!(s, 62);
        assert!(verdict.unwrap_err().contains("did not say hello"));

        // Budgets as long as can be add up to no overflow.
        let longest = GatewayBudgets { drain: Duration::MAX, start: Duration::MAX, settle: Duration::MAX };
        let mut probe = GatewayProbe::new_at(GatewayUpgrade::Starting, t0);
        assert_eq!(probe.hear(runner_said("stalled", "ready"), at(1_000), longest), None);
    }

    /// Every reason the watchdog rolls back for reads back as one that can
    /// be shown, so the reader never drifts from the writers.
    #[test]
    fn every_rollback_reason_the_watchdog_writes_can_be_shown() {
        let detail = |reason: &str| rollback_detail(&json!({ "result": "rolled_back", "reason": reason }));
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut unhealthy = vec!["nothing".to_owned(), degraded_said()];
        let mut fail = |from: GatewayUpgrade, heard: &[(Option<Value>, u64)]| {
            let mut probe = GatewayProbe::new_at(from, t0);
            let said = heard.iter().find_map(|(said, s)| probe.hear(said.clone(), at(*s), PROBE_BUDGETS)).expect("a verdict").unwrap_err();
            unhealthy.push(said);
        };
        fail(GatewayUpgrade::Draining, &[(None, 1), (None, 2), (None, 3)]);
        fail(GatewayUpgrade::Draining, &[(runner_said("healthy", "draining"), 191)]);
        fail(GatewayUpgrade::Starting, &[(runner_said("healthy", "starting"), 61)]);
        fail(GatewayUpgrade::Starting, &[(runner_said("healthy", "ready"), 1), (runner_said("stalled", "ready"), 65)]);
        let exited = |code, signal, healthy, during_gateway| Ended::Exited { code, signal, healthy, during_gateway };
        let mut ends: Vec<Ended> = unhealthy.into_iter().map(|said| Ended::Unhealthy { said }).collect();
        ends.extend([
            exited(Some(3), None, false, false),
            exited(Some(3), None, false, true),
            exited(None, Some(9), false, false),
            exited(None, Some(9), false, true),
            exited(None, None, false, false),
            Ended::Stalled { phase: "booting".into(), part: Some("clients".into()) },
            Ended::Stalled { phase: "binding".into(), part: None },
        ]);
        for ended in ends {
            assert_eq!(detail(&ended.why()), Some(ended.why()));
        }

        // A swap cut short is said as it is; one not made, without why.
        assert_eq!(detail(SWAP_INTERRUPTED).as_deref(), Some("the watchdog stopped in the middle of the swap"));
        for why in ["the swap: /home/ada/.pill/bin/pill-hub: Permission denied (os error 13)", "pending.json: No space left on device (os error 28)", ""] {
            assert_eq!(detail(&format!("{SWAP_NOT_MADE}{why}")).as_deref(), Some("the swap could not be made"), "{why}");
        }

        // A body is cut to its state words and numbers, whichever stage it
        // failed and whichever watchdog wrote it.
        let body = runner_said("stalled", "draining").unwrap();
        let shown = "/healthz said status 503, phase healthy, gateway_upgrade draining, runner stalled, runner_lag_ms 60186, runner_rev_lag 4";
        for end in ["", " while the gateway was draining", " for 10 s while the gateway was draining"] {
            assert_eq!(detail(&format!("/healthz said {body}{end}")), Some(format!("{shown}{end}")));
        }
    }

    /// Words that are not the watchdog's own are never shown: an OS error, a
    /// path, or what a `/healthz` body holds beside its state.
    #[test]
    fn a_rollback_reason_never_shows_a_path_an_error_or_a_secret() {
        let detail = |reason: &str| rollback_detail(&json!({ "result": "rolled_back", "reason": reason }));
        for reason in [
            "",
            "not healthy",
            "the swap: /home/ada/.pill/bin/pill-hub: Permission denied (os error 13)",
            "pending.json: No space left on device (os error 28)",
            "it exited (3) before it was healthy: token=abc",
            "it exited (three) before it was healthy",
            "it exited (000000000000000000003) before it was healthy",
            "the watchdog stopped in the middle of the swap: /home/ada",
            "it said nothing for too long while booting:/home/ada",
            "/healthz said {\"status\":503",
            "/healthz said {} while the gateway was draining",
            "/healthz said {\"status\":503} and /home/ada",
        ] {
            assert_eq!(detail(reason), None, "{reason}");
        }
        let long = "a".repeat(41);
        let body = json!({ "status": 503, "phase": "/home/ada", "runner": "Bearer abc", "part": long, "runner_lag_ms": -1, "error": "secret", "gateway_upgrade": { "token": "abc" } });
        assert_eq!(detail(&format!("/healthz said {body}")).as_deref(), Some("/healthz said status 503"));
        for result in ["done", "refused"] {
            assert_eq!(rollback_detail(&json!({ "result": result, "reason": "it exited (3) before it was healthy" })), None);
        }
    }

    /// A new gateway that says hello and falls over at once (`ready`, then
    /// `starting` again, then `degraded`) fails the gateway's stage within
    /// its settle; one ready again starts the settle again. A settle of 0
    /// passes on the first `ready`.
    #[test]
    fn a_new_gateway_that_falls_over_right_after_its_hello_fails_within_the_settle() {
        let budgets = GatewayBudgets { drain: Duration::from_secs(190), start: Duration::from_secs(60), settle: Duration::from_secs(3) };
        let said = |word: &str| Some(json!({ "status": 200, "ok": true, "gateway_upgrade": word }));
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);

        let mut probe = GatewayProbe::new(GatewayUpgrade::Starting);
        probe.since = t0;
        probe.starting = Some(t0);
        assert_eq!(probe.hear(said("ready"), at(1_000), budgets), None);
        assert_eq!(probe.hear(said("ready"), at(2_000), budgets), None);
        assert_eq!(probe.hear(said("starting"), at(2_500), budgets), None, "started again: the settle is gone");
        assert_eq!(probe.ready_since, None);
        let failed = probe.hear(said("degraded"), at(3_500), budgets).unwrap().unwrap_err();
        assert!(failed.contains("degraded"), "{failed}");

        // Ready again after a restart: the settle runs from the new ready.
        let mut probe = GatewayProbe::new(GatewayUpgrade::Starting);
        probe.since = t0;
        probe.starting = Some(t0);
        assert_eq!(probe.hear(said("ready"), at(1_000), budgets), None);
        assert_eq!(probe.hear(said("starting"), at(2_000), budgets), None);
        assert_eq!(probe.hear(said("ready"), at(3_000), budgets), None);
        assert_eq!(probe.hear(said("ready"), at(5_000), budgets), None, "3 s since the first ready, 2 s since this one");
        assert_eq!(probe.hear(said("ready"), at(6_000), budgets), Some(Ok(())));

        // Settling past the start budget is not a failure to say hello.
        let mut probe = GatewayProbe::new(GatewayUpgrade::Starting);
        probe.since = t0;
        probe.starting = Some(t0);
        assert_eq!(probe.hear(said("ready"), at(59_000), budgets), None);
        assert_eq!(probe.hear(said("ready"), at(61_000), budgets), None);
        assert_eq!(probe.hear(said("ready"), at(62_000), budgets), Some(Ok(())));

        let at_once = GatewayBudgets { settle: Duration::ZERO, ..budgets };
        let mut probe = GatewayProbe::new(GatewayUpgrade::Starting);
        assert_eq!(probe.hear(said("ready"), Instant::now(), at_once), Some(Ok(())));
    }

    #[cfg(unix)]
    /// The gateway `gateway stop` leaves behind (a wedged one that takes no
    /// SIGTERM) is killed, and its files let go of; one that stopped, and
    /// another process in its id, are left alone.
    #[test]
    fn a_gateway_that_takes_no_sigterm_is_killed_after_gateway_stop() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::ExitStatusExt;
        let dir = scratch("stop-gateway");
        let setup = dir.join(GATEWAY_SETUP_FILE);
        fs::write(&setup, "{}").unwrap();
        // A `pill-hub` whose `gateway stop` sends SIGTERM and does not wait,
        // as an older release's might not kill.
        let hub = dir.join("pill-hub");
        fs::write(&hub, "#!/bin/sh\n[ \"$1 $2\" = 'gateway stop' ] || exit 2\nkill -TERM \"$(cat \"$PILL_HUB_DATA/gateway.pid\")\" 2>/dev/null\necho stopped >> \"$PILL_HUB_DATA/stop-asked\"\n").unwrap();
        fs::set_permissions(&hub, fs::Permissions::from_mode(0o755)).unwrap();
        // The wedged gateway: takes no SIGTERM, names the setup.
        let mut wedged = Command::new("sh").args(["-c", "trap '' TERM; : > \"$0.trapped\"; while :; do sleep 0.1; done"]).arg(&setup).spawn().unwrap();
        let pid = wedged.id() as i32;
        let until = Instant::now() + Duration::from_secs(5);
        while !is_gateway(pid, &setup) || !dir.join("gateway.json.trapped").exists() {
            assert!(Instant::now() < until, "the stand-in never named its setup");
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::write(dir.join(GATEWAY_PID_FILE), pid.to_string()).unwrap();
        fs::write(dir.join(GATEWAY_PROGRAM_FILE), json!({ "pid": pid, "program": {} }).to_string()).unwrap();

        stop_gateway_at(&hub, &dir);
        assert_eq!(fs::read_to_string(dir.join("stop-asked")).unwrap(), "stopped\n", "the release's own stop went first");
        let status = wedged.wait().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL), "{status:?}");
        assert!(!dir.join(GATEWAY_PID_FILE).exists() && !dir.join(GATEWAY_PROGRAM_FILE).exists());

        // A process that is not the gateway, under the id written down, is
        // never killed; nor are files that name another.
        // It is sent SIGTERM all the same, so its `trap` is waited for.
        let trapped = dir.join("other.trapped");
        let mut other = Command::new("sh").args(["-c", "trap '' TERM; : > \"$0\"; while :; do sleep 0.1; done"]).arg(&trapped).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !trapped.exists() {
            assert!(Instant::now() < until, "the other process never set its trap");
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::write(dir.join(GATEWAY_PID_FILE), other.id().to_string()).unwrap();
        stop_gateway_at(&hub, &dir);
        std::thread::sleep(Duration::from_millis(200));
        assert!(other.try_wait().unwrap().is_none(), "a process that is not the gateway was killed");
        let _ = other.kill();
        let _ = other.wait();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn how_a_run_ended_is_said_in_a_few_fixed_words() {
        assert_eq!(Ended::Exited { code: Some(1), signal: None, healthy: false, during_gateway: false }.short(), "exit 1");
        assert_eq!(Ended::Exited { code: None, signal: Some(9), healthy: false, during_gateway: false }.short(), "signal 9");
        assert_eq!(Ended::Exited { code: Some(3), signal: None, healthy: false, during_gateway: false }.why(), "it exited (3) before it was healthy");
        assert_eq!(Ended::Exited { code: Some(3), signal: None, healthy: false, during_gateway: true }.why(), "it exited (3) during the gateway's probation");
        assert_eq!(Ended::Exited { code: None, signal: Some(9), healthy: false, during_gateway: true }.why(), "it was killed (signal 9) during the gateway's probation");
        assert_eq!(Ended::Stalled { phase: "booting".into(), part: None }.short(), "stalled");
        assert_eq!(Ended::Unhealthy { said: "x".into() }.short(), "unhealthy");
    }

    #[test]
    fn only_the_newest_snapshots_are_kept_and_never_the_one_on_probation() {
        let dir = scratch("prune");
        fs::write(dir.join("record.db"), "v1").unwrap();
        for (name, at) in [("a", 1), ("b", 2), ("c", 3), ("d", 4), ("e", 5)] {
            let snap = dir.join("backups").join(format!("pre-{name}"));
            fs::create_dir_all(&snap).unwrap();
            fs::write(snap.join("snapshot.json"), json!({ "files": [], "at": at }).to_string()).unwrap();
        }
        fs::create_dir_all(dir.join("backups/failed-x-1")).unwrap();
        // The oldest is the one a probation would put back.
        write_json(&upgrade_dir(&dir).join("pending.json"), &json!({ "snapshot": dir.join("backups/pre-a") })).unwrap();
        let made = snapshot(&dir, "f").unwrap();
        let left = names_in(&dir.join("backups"));
        assert_eq!(left, ["failed-x-1", "pre-a", "pre-e", "pre-f"]);
        assert_eq!(fs::read_to_string(made.join("record.db")).unwrap(), "v1");
        // With nothing on probation: the newest 3.
        fs::remove_file(upgrade_dir(&dir).join("pending.json")).unwrap();
        snapshot(&dir, "g").unwrap();
        let left = names_in(&dir.join("backups"));
        assert_eq!(left, ["failed-x-1", "pre-e", "pre-f", "pre-g"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_newest_failed_runs_are_kept_and_never_one_a_rollback_is_making() {
        let dir = scratch("prune-failed");
        fs::write(dir.join("record.db"), "v1").unwrap();
        let of = |n: i64| format!("failed-0.2.0-{}", 1_790_000_000_000 + n);
        let names = [of(1), of(2), format!("{}-2", of(2)), of(3), of(4), "failed-0.2.0-rc-1".to_owned()];
        for name in &names {
            fs::create_dir_all(dir.join("backups").join(name)).unwrap();
        }
        write_json(&upgrade_dir(&dir).join("pending.json"), &json!({ "kept": [dir.join("backups").join(of(1))] })).unwrap();
        snapshot(&dir, "f").unwrap();
        let left = || {
            let mut left: Vec<String> = names_in(&dir.join("backups"));
            left.retain(|name| name != "pre-f");
            left
        };
        let now = left();
        assert!(now.len() == 4 && [of(1), of(3), of(4)].iter().all(|name| now.contains(name)), "{now:?}");
        fs::remove_file(upgrade_dir(&dir).join("pending.json")).unwrap();
        snapshot(&dir, "f").unwrap();
        assert_eq!(left().len(), KEEP_FAILED);
        assert!(!left().contains(&of(1)));
        assert_eq!((failed_at("failed-x-1"), failed_at("failed-x"), failed_at("pre-x")), (Some(1), Some(0), None));
        let _ = fs::remove_dir_all(&dir);
    }

    /// [`make_room_for_warm_with`], never called off.
    fn room_for_warm(data: &Path, want: u64, free: &dyn Fn(&Path) -> Option<u64>) {
        make_room_for_warm_with(data, want, free, &|| false, PRUNE_WAIT);
    }

    /// [`clean_stale_warm`], never called off.
    fn clean_all_warm(data: &Path) {
        clean_stale_warm(data, &|| false);
    }

    /// The prune lock of `data`, held as another process would: a lock is of
    /// the handle that took it, and this one is no [`Pruning`]'s.
    fn locked_by_another(data: &Path) -> fs::File {
        let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(data.join("backups").join(PRUNE_LOCK)).unwrap();
        file.try_lock().unwrap();
        file
    }

    /// The bytes of a database, and so of each copy of it, on [`disk`].
    const DB: u64 = 1_000;

    /// A disk of `size` bytes that `data` alone is on, as [`free_bytes`]
    /// would say it: what its databases, live and in `backups`, leave free.
    fn disk(data: &Path, size: u64) -> impl Fn(&Path) -> Option<u64> {
        fn held(dir: &Path) -> u64 {
            let of = |path: PathBuf| match path.is_dir() {
                true => held(&path),
                false if path.extension().is_some_and(|end| end == "db") => fs::metadata(&path).map_or(0, |meta| meta.len()),
                false => 0,
            };
            fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| of(entry.path())).sum()
        }
        let data = data.to_path_buf();
        move |_| Some(size.saturating_sub(held(&data)))
    }

    /// The name of a failed run's folder made at `n`, on one clock with
    /// [`backups_of`]'s snapshots.
    fn failed_of(n: i64) -> String {
        format!("failed-0.2.0-{}", 1_790_000_000_000 + n)
    }

    /// `data` with a database and a copy of it in each of its backups:
    /// `pre-<n>` for each of `snapshots` and [`failed_of`] each of `failed`,
    /// each made at its `n`.
    fn backups_of(name: &str, snapshots: &[i64], failed: &[i64]) -> PathBuf {
        let data = scratch(name);
        fs::write(data.join("record.db"), vec![1; DB as usize]).unwrap();
        let copy = |name: String| {
            let dir = data.join("backups").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("record.db"), vec![0; DB as usize]).unwrap();
            dir
        };
        for n in snapshots {
            fs::write(copy(format!("pre-{n}")).join("snapshot.json"), json!({ "files": ["record.db"], "at": 1_790_000_000_000 + n }).to_string()).unwrap();
        }
        for n in failed {
            copy(failed_of(*n));
        }
        data
    }

    #[test]
    fn with_room_on_the_disk_or_none_known_the_count_alone_decides() {
        for (name, size) in [("room-ample", Some(1_000 * DB)), ("room-unknown", None)] {
            let dir = backups_of(name, &[1, 3, 5, 7, 9], &[2, 4, 6, 8, 10]);
            let ample = size.map(|size| disk(&dir, size));
            prune_snapshots(&dir, &[dir.join("backups/pre-9")], &stale_warm(&dir), &|at| ample.as_ref().and_then(|free| free(at)));
            assert_eq!(names_in(&dir.join("backups")), [failed_of(6).as_str(), failed_of(8).as_str(), failed_of(10).as_str(), "pre-5", "pre-7", "pre-9"], "{name}");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn short_of_room_the_oldest_backups_go_first_and_no_more_than_it_takes() {
        // Live and six copies: 7 of the disk's. Room for two more copies
        // is wanted.
        for (size, gone) in [(9, 0), (8, 1), (7, 2), (6, 3), (5, 4), (4, 4), (0, 4)] {
            let dir = backups_of(&format!("room-short-{size}"), &[2, 3, 6], &[1, 4, 5]);
            prune_snapshots(&dir, &[dir.join("backups/pre-6")], &stale_warm(&dir), &disk(&dir, size * DB));
            let mut left: Vec<String> = [failed_of(1), "pre-2".into(), "pre-3".into(), failed_of(4), failed_of(5), "pre-6".into()].into_iter().skip(gone).collect();
            left.sort();
            assert_eq!(names_in(&dir.join("backups")), left, "a disk of {size} copies");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn short_of_room_nothing_a_probation_or_a_rollback_needs_is_deleted() {
        let full = |_: &Path| Some(0);
        let prune = |dir: &Path, kept: &str| prune_snapshots(dir, &[dir.join("backups").join(kept)], &stale_warm(dir), &full);
        // On probation: the oldest snapshot would be put back, and the
        // rollback under way began to fill the oldest folder.
        let dir = backups_of("room-pending", &[1, 3, 5], &[2, 4, 6]);
        let backups = dir.join("backups");
        write_json(&upgrade_dir(&dir).join("pending.json"), &json!({ "snapshot": backups.join("pre-1"), "kept": [backups.join(failed_of(2))] })).unwrap();
        prune(&dir, "pre-5");
        assert_eq!(names_in(&backups), [failed_of(2).as_str(), failed_of(6).as_str(), "pre-1", "pre-5"]);
        let _ = fs::remove_dir_all(&dir);

        // One being made, with no `snapshot.json` yet, beside one kept that
        // is not the newest.
        let dir = backups_of("room-building", &[1, 3, 5], &[]);
        let backups = dir.join("backups");
        fs::create_dir_all(backups.join("pre-room-building")).unwrap();
        let held = Building::enter(&backups.join("pre-room-building"));
        prune(&dir, "pre-1");
        assert_eq!(names_in(&backups), ["pre-1", "pre-5", "pre-room-building"]);
        drop(held);
        let _ = fs::remove_dir_all(&dir);

        // One of the same name being made in another hub's folder keeps none
        // here.
        let dir = backups_of("room-building-elsewhere", &[1, 3], &[]);
        let held = Building::enter(&dir.join("elsewhere/backups/pre-1"));
        prune(&dir, "pre-3");
        assert_eq!(names_in(&dir.join("backups")), ["pre-3"]);
        drop(held);
        let _ = fs::remove_dir_all(&dir);

        // The last rollback, resumed, split the failed run's databases over
        // more folders than are kept: the hub has them all to read yet.
        let dir = backups_of("room-split", &[1], &[2, 3, 4, 5, 6, 7]);
        let backups = dir.join("backups");
        let said = |result: &str, key: &str, value: Value| write_json(&upgrade_dir(&dir).join("last.json"), &json!({ "result": result, key: value })).unwrap();
        said("rolled_back", "kept_folders", json!([backups.join(failed_of(3)), backups.join(failed_of(4)), backups.join(failed_of(5)), backups.join(failed_of(6))]));
        prune(&dir, "pre-1");
        assert_eq!(names_in(&backups), [failed_of(3).as_str(), failed_of(4).as_str(), failed_of(5).as_str(), failed_of(6).as_str(), failed_of(7).as_str(), "pre-1"]);
        // As an older watchdog said it.
        said("rolled_back", "kept", json!(backups.join(failed_of(4))));
        prune(&dir, "pre-1");
        assert_eq!(names_in(&backups), [failed_of(4).as_str(), failed_of(7).as_str(), "pre-1"]);
        // The next update went through: the newest alone.
        said("done", "kept_folders", json!([backups.join(failed_of(4))]));
        prune(&dir, "pre-1");
        assert_eq!(names_in(&backups), [failed_of(7).as_str(), "pre-1"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_made_anew_since_a_prune_found_the_old_one_is_not_deleted() {
        let dir = backups_of("room-anew", &[1, 2], &[]);
        let (snapshots, _) = backups_in(&dir, &[], false).unwrap();
        let old = snapshots.last().unwrap();
        assert!(old.dir.ends_with("pre-1"), "the premise");
        fs::write(old.dir.join("snapshot.json"), json!({ "files": ["record.db"], "at": now_ms() }).to_string()).unwrap();
        discard(&dir, old);
        assert_eq!(names_in(&dir.join("backups")), ["pre-1", "pre-2"]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// As [`stale_warm_sweeps_never_delete_through_a_folder_holding_data`],
    /// for old backups deleted by count and for room.
    #[cfg(unix)]
    #[test]
    fn old_backups_are_never_deleted_through_a_folder_holding_data_or_a_link() {
        for (n, holds) in ["pre-0", "failed-0"].into_iter().enumerate() {
            let root = scratch(&format!("room-holds-data-{n}"));
            let outer = root.join("outer");
            let data = outer.join(holds).join("data");
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("record.db"), "live").unwrap();
            std::os::unix::fs::symlink(&outer, data.join("backups")).unwrap();
            for old in ["pre-a", "pre-b", "pre-c", "pre-d", "failed-1", "failed-2", "failed-3", "failed-4"] {
                fs::create_dir_all(outer.join(old)).unwrap();
                fs::write(outer.join(old).join("snapshot.json"), json!({ "files": [], "at": 1 + old.as_bytes()[old.len() - 1] as i64 }).to_string()).unwrap();
            }
            let elsewhere = root.join("elsewhere");
            fs::create_dir_all(&elsewhere).unwrap();
            fs::write(elsewhere.join("keep"), "kept").unwrap();
            std::os::unix::fs::symlink(&elsewhere, outer.join("pre-link")).unwrap();

            prune_snapshots(&data, &[], &stale_warm(&data), &|_| Some(0));
            assert_eq!(fs::read_to_string(data.join("record.db")).unwrap(), "live", "{holds}");
            let mut left = vec!["failed-4", "pre-d", holds];
            left.sort();
            assert_eq!(names_in(&outer), left, "the folder holding data is left under its own name");
            assert_eq!(fs::read_to_string(elsewhere.join("keep")).unwrap(), "kept", "a link goes, not what it names");
            let _ = fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn room_for_a_warm_snapshot_is_made_of_the_oldest_backups_and_no_more_than_it_takes() {
        // Live and six copies: 7 of the disk's; two more are wanted.
        for (size, gone) in [(9, 0), (8, 1), (7, 2), (6, 3), (5, 4), (0, 4)] {
            let dir = backups_of(&format!("warm-room-{size}"), &[1, 3, 5], &[2, 4, 6]);
            let backups = dir.join("backups");
            fs::create_dir_all(backups.join(".trash-pre-x-1")).unwrap();
            let warm = backups.join(".pre-0.9.0.warm");
            fs::create_dir_all(&warm).unwrap();
            room_for_warm(&dir, 2 * DB, &disk(&dir, size * DB));
            let mut left: Vec<String> = ["pre-1".to_owned(), failed_of(2), "pre-3".into(), failed_of(4), "pre-5".into(), failed_of(6)].into_iter().skip(gone).collect();
            left.push(".pre-0.9.0.warm".into());
            if gone == 0 {
                left.push(".trash-pre-x-1".into());
            }
            left.sort();
            assert_eq!(names_in(&backups), left, "a disk of {size} copies");
            assert_eq!(fs::metadata(dir.join("record.db")).unwrap().len(), DB);
            let _ = fs::remove_dir_all(&dir);
        }
        // Not known: none.
        let dir = backups_of("warm-room-unknown", &[1, 3], &[2, 4]);
        room_for_warm(&dir, u64::MAX, &|_| None);
        assert_eq!(names_in(&dir.join("backups")).len(), 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn room_for_a_warm_snapshot_is_never_made_of_what_an_update_may_need() {
        let dir = backups_of("warm-room-closed", &[1, 3, 5], &[2, 4, 6]);
        let backups = dir.join("backups");
        fs::create_dir_all(backups.join(".trash-pre-x-1")).unwrap();
        let had = names_in(&backups);
        fs::create_dir_all(upgrade_dir(&dir)).unwrap();
        let (pending, last) = (upgrade_dir(&dir).join("pending.json"), upgrade_dir(&dir).join("last.json"));
        for (path, said) in [(&pending, "{}"), (&pending, "null"), (&pending, "{ cut sh"), (&last, "{ cut sh"), (&last, "")] {
            fs::write(path, said).unwrap();
            room_for_warm(&dir, u64::MAX, &|_| Some(0));
            assert_eq!(names_in(&backups), had, "{} says {said:?}", path.display());
            fs::remove_file(path).unwrap();
        }
        // There, and not to be read.
        for path in [&pending, &last] {
            fs::create_dir(path).unwrap();
            room_for_warm(&dir, u64::MAX, &|_| Some(0));
            assert_eq!(names_in(&backups), had, "{}", path.display());
            fs::remove_dir(path).unwrap();
        }
        // What the last rollback named stays, with the newest of each.
        write_json(&last, &json!({ "result": "rolled_back", "kept_folders": [backups.join(failed_of(2))], "snapshots": [backups.join("pre-1")] })).unwrap();
        room_for_warm(&dir, u64::MAX, &|_| Some(0));
        assert_eq!(names_in(&backups), [failed_of(2).as_str(), failed_of(6).as_str(), "pre-1", "pre-5"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn room_for_a_warm_snapshot_is_never_made_through_a_link_or_a_folder_holding_data() {
        let root = scratch("warm-room-holds");
        let outer = root.join("outer");
        let data = outer.join("pre-0/data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("record.db"), "live").unwrap();
        std::os::unix::fs::symlink(&outer, data.join("backups")).unwrap();
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("keep"), "kept").unwrap();
        std::os::unix::fs::symlink(&elsewhere, outer.join("pre-link")).unwrap();
        for (at, name) in [(1, "pre-a"), (2, "pre-b")] {
            fs::create_dir_all(outer.join(name)).unwrap();
            fs::write(outer.join(name).join("snapshot.json"), json!({ "files": [], "at": at }).to_string()).unwrap();
        }
        room_for_warm(&data, u64::MAX, &|_| Some(0));
        assert_eq!(fs::read_to_string(data.join("record.db")).unwrap(), "live");
        assert_eq!(fs::read_to_string(elsewhere.join("keep")).unwrap(), "kept");
        assert_eq!(names_in(&outer), ["pre-0", "pre-b"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_prune_lock_is_its_owners_alone_and_no_prune_takes_it() {
        let dir = backups_of("lock-kept", &[1, 2, 3, 4, 5], &[6, 7]);
        let backups = dir.join("backups");
        fs::create_dir_all(backups.join(".pre-0.1.0.warm")).unwrap();
        clean_all_warm(&dir);
        let lock = backups.join(PRUNE_LOCK);
        let made = info_of_path(&lock, false).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&lock).unwrap().permissions().mode() & 0o777, 0o600);
            fs::set_permissions(&lock, fs::Permissions::from_mode(0o666)).unwrap();
        }
        prune_snapshots(&dir, &[], &stale_warm(&dir), &|_| Some(0));
        room_for_copy(&dir, &[], Copying::Restore, DB, false, &|_| Some(0));
        room_for_warm(&dir, u64::MAX, &|_| Some(0));
        assert!(same_file(&info_of_path(&lock, false).unwrap(), &made), "the one file all along");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&lock).unwrap().permissions().mode() & 0o777, 0o600, "tightened");
        }
        let (snapshots, failed) = backups_in(&dir, &[], false).unwrap();
        assert!(snapshots.iter().chain(&failed).all(|backup| backup.dir != lock), "no backup");
        // No folder to lock: none is made for it.
        let bare = scratch("lock-bare");
        assert!(!Pruning::enter(&bare).alone());
        assert!(names_in(&bare).is_empty());
        for dir in [dir, bare] {
            let _ = fs::remove_dir_all(&dir);
        }
    }

    /// A lock file that is a link, or another file's second name, locks
    /// nothing: the hub, which can do without, then deletes nothing, and the
    /// watchdog goes on with its own prunes alone kept out.
    #[cfg(unix)]
    #[test]
    fn a_prune_lock_that_is_a_link_is_never_followed_and_the_hub_deletes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        for how in ["symlink", "dangling", "second-name", "folder"] {
            let dir = backups_of(&format!("lock-{how}"), &[1, 2, 3], &[]);
            let (lock, other) = (dir.join("backups").join(PRUNE_LOCK), dir.join("other"));
            if how != "dangling" {
                fs::write(&other, "another's").unwrap();
                fs::set_permissions(&other, fs::Permissions::from_mode(0o644)).unwrap();
            }
            match how {
                "second-name" => fs::hard_link(&other, &lock).unwrap(),
                "folder" => fs::create_dir(&lock).unwrap(),
                _ => std::os::unix::fs::symlink(&other, &lock).unwrap(),
            }
            room_for_warm(&dir, u64::MAX, &|_| Some(0));
            assert_eq!(names_in(&dir.join("backups")), ["pre-1", "pre-2", "pre-3"], "{how}");
            prune_snapshots(&dir, &[], &stale_warm(&dir), &|_| Some(0));
            assert_eq!(names_in(&dir.join("backups")), ["pre-3"], "{how}");
            if how == "dangling" {
                assert!(!other.exists(), "not made through the link");
            } else {
                assert_eq!(fs::read_to_string(&other).unwrap(), "another's", "{how}");
                assert_eq!(fs::metadata(&other).unwrap().permissions().mode() & 0o777, 0o644, "{how}");
            }
            let _ = fs::remove_dir_all(&dir);
        }
    }

    const HOLD_LOCK_OF: &str = "PILL_TEST_HOLD_PRUNE_LOCK_OF";

    /// Run by [`prunes_of_two_processes_run_one_at_a_time`] in a process of
    /// its own: holds the lock until it is killed. Nothing otherwise.
    #[test]
    fn holds_the_prune_lock_for_another_process() {
        let Some(data) = std::env::var_os(HOLD_LOCK_OF).map(PathBuf::from) else { return };
        let held = Pruning::enter(&data);
        assert!(held.alone());
        fs::write(data.join("locked"), "").unwrap();
        std::thread::sleep(Duration::from_secs(120));
    }

    #[test]
    fn prunes_of_two_processes_run_one_at_a_time() {
        type Prune = fn(&Path);
        let prunes: [(&str, Prune, &[&str]); 4] = [
            ("warm-room", |data| room_for_warm(data, u64::MAX, &|_| Some(0)), &[".pre-0.1.0.warm", "pre-3"]),
            ("prune", |data| prune_snapshots(data, &[], &stale_warm(data), &|_| Some(0)), &["pre-3"]),
            ("copy", |data| room_for_copy(data, &[], Copying::Snapshot { warm: None }, DB, false, &|_| Some(0)), &["pre-3"]),
            ("warm-sweep", clean_all_warm, &["pre-1", "pre-2", "pre-3"]),
        ];
        for (name, prune, left) in prunes {
            let dir = backups_of(&format!("lock-two-{name}"), &[1, 2, 3], &[]);
            let backups = dir.join("backups");
            fs::create_dir_all(backups.join(".pre-0.1.0.warm")).unwrap();
            let had = names_in(&backups);
            let mut other = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::holds_the_prune_lock_for_another_process"])
                .env(HOLD_LOCK_OF, &dir)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while !dir.join("locked").exists() {
                assert!(Instant::now() < deadline, "{name}: the other process never had the lock");
                std::thread::sleep(Duration::from_millis(10));
            }
            let waits = {
                let dir = dir.clone();
                std::thread::spawn(move || prune(&dir))
            };
            std::thread::sleep(Duration::from_millis(300));
            let (waited, meanwhile) = (!waits.is_finished(), names_in(&backups));
            // Killed, as a hub may be: the system lets go of its lock.
            other.kill().unwrap();
            other.wait().unwrap();
            waits.join().unwrap();
            assert!(waited, "{name}");
            assert_eq!(meanwhile, had, "{name}: nothing deleted under the other's lock");
            assert_eq!(names_in(&backups), left, "{name}");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    /// By which folder it is, never by when: one made since is another though
    /// the clock went back, and though it has the name of one that was there.
    #[test]
    fn a_warm_sweep_that_waited_leaves_the_warm_snapshots_begun_meanwhile() {
        let dir = scratch("warm-sweep-late");
        let (old, again, new) = (warm_dir(&dir, "0.1.0"), warm_dir(&dir, "0.2.0"), warm_dir(&dir, "0.3.0"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&again).unwrap();
        let held = locked_by_another(&dir);
        let these = stale_warm(&dir);
        assert_eq!(these.len(), 2);
        let sweep = {
            let (dir, these) = (dir.clone(), these.clone());
            std::thread::spawn(move || clean_these_warm(&dir, &these))
        };
        std::thread::sleep(Duration::from_millis(30));
        fs::remove_dir(&again).unwrap();
        for made in [&again, &new] {
            fs::create_dir(made).unwrap();
            // As made by a clock an hour behind.
            #[cfg(unix)]
            fs::File::open(made).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        }
        assert!(!sweep.is_finished() && old.exists());
        drop(held);
        sweep.join().unwrap();
        assert_eq!(names_in(&dir.join("backups")), [".pre-0.2.0.warm", ".pre-0.3.0.warm"]);
        clean_these_warm(&dir, &these);
        assert_eq!(names_in(&dir.join("backups")), [".pre-0.2.0.warm", ".pre-0.3.0.warm"], "nor asked again");
        clean_all_warm(&dir);
        assert!(names_in(&dir.join("backups")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    /// The hub, which can do without, waits for another's prune only so long,
    /// and not at all once its update is called off: nothing is deleted then.
    #[test]
    fn the_hub_gives_up_on_a_prune_that_does_not_end_and_deletes_nothing() {
        let dir = backups_of("lock-past", &[1, 2, 3], &[4, 5]);
        let backups = dir.join("backups");
        fs::create_dir_all(backups.join(".trash-pre-x-1")).unwrap();
        fs::create_dir_all(backups.join(".pre-0.1.0.warm")).unwrap();
        let had = names_in(&backups);
        let held = locked_by_another(&dir);
        let wait = Duration::from_millis(200);
        let began = Instant::now();
        make_room_for_warm_with(&dir, u64::MAX, &|_| Some(0), &|| false, wait);
        assert!(began.elapsed() >= wait && began.elapsed() < PRUNE_WAIT, "{:?}", began.elapsed());
        assert_eq!(names_in(&backups), had);
        let began = Instant::now();
        sweep_warm(&dir, |_| true, &|| false, wait);
        assert!(began.elapsed() >= wait && began.elapsed() < PRUNE_WAIT, "{:?}", began.elapsed());
        assert_eq!(names_in(&backups), had);
        // Called off while it waits.
        let began = Instant::now();
        let called_off = || began.elapsed() >= wait;
        make_room_for_warm_with(&dir, u64::MAX, &|_| Some(0), &called_off, PRUNE_WAIT);
        clean_stale_warm(&dir, &called_off);
        assert!(began.elapsed() < PRUNE_WAIT, "{:?}", began.elapsed());
        assert_eq!(names_in(&backups), had);
        // And before it does, with nobody there to wait for.
        drop(held);
        make_room_for_warm_with(&dir, u64::MAX, &|_| Some(0), &|| true, PRUNE_WAIT);
        clean_stale_warm(&dir, &|| true);
        assert_eq!(names_in(&backups), had);
        // While it deletes: no more go.
        make_room_for_warm_with(&dir, u64::MAX, &|_| Some(0), &|| !backups.join("pre-1").exists(), PRUNE_WAIT);
        assert_eq!(names_in(&backups), [".pre-0.1.0.warm", failed_of(4).as_str(), failed_of(5).as_str(), "pre-2", "pre-3"]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Who waits for another process's prune keeps nothing of this one's
    /// waiting: the Vault's password is changed in the backups meanwhile.
    #[test]
    fn a_prune_that_waits_for_another_process_never_holds_up_the_backups_keys() {
        let dir = backups_of("lock-keys", &[], &[1, 2]);
        let backups = dir.join("backups");
        fs::write(backups.join(failed_of(1)).join(private::KEYS_DB), "old keys").unwrap();
        fs::create_dir_all(backups.join(".pre-0.1.0.warm")).unwrap();
        let held = locked_by_another(&dir);
        let prunes: [fn(&Path); 2] = [clean_all_warm, |data| prune_snapshots(data, &[], &stale_warm(data), &|_| None)];
        let waits: Vec<_> = prunes
            .into_iter()
            .map(|prune| {
                let dir = dir.clone();
                std::thread::spawn(move || prune(&dir))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(200));
        let (done, said) = std::sync::mpsc::channel();
        {
            let dir = dir.clone();
            std::thread::spawn(move || done.send(private::refresh_key_backups(&dir, &dir.join("none")).map_err(|err| err.to_string())));
        }
        let refreshed = said.recv_timeout(Duration::from_secs(20));
        assert!(waits.iter().all(|wait| !wait.is_finished()), "both still wait");
        drop(held);
        for wait in waits {
            wait.join().unwrap();
        }
        refreshed.expect("the keys were not waited for").unwrap();
        assert!(!backups.join(failed_of(1)).join(private::KEYS_DB).exists());
        assert!(!backups.join(".pre-0.1.0.warm").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// The prune lock is made its owner's alone by the file opened, not by its
    /// name: another put there meanwhile is left as it is.
    #[cfg(unix)]
    #[test]
    fn a_file_is_tightened_by_its_descriptor_whatever_is_at_its_name() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("tighten-open");
        let (path, moved) = (dir.join("lock"), dir.join("moved"));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let open_to_all = |path: &Path| {
            fs::write(path, "").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o666)).unwrap();
        };
        open_to_all(&path);
        let file = open_own_file(&path, true, |_| true).unwrap().unwrap();
        fs::rename(&path, &moved).unwrap();
        // Nothing there, then another.
        private::tighten_open(&file, &path).unwrap();
        assert_eq!(mode(&moved), 0o600);
        fs::set_permissions(&moved, fs::Permissions::from_mode(0o666)).unwrap();
        open_to_all(&path);
        private::tighten_open(&file, &path).unwrap();
        assert_eq!((mode(&moved), mode(&path)), (0o600, 0o666));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_watchdog_starting_makes_room_unless_an_update_is_under_way() {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for (name, running) in [("clean", "0.1.0"), ("pending", "0.1.0"), ("new-build", "0.2.0")] {
            let dir = backups_of(&format!("start-{name}"), &[1, 2, 3], &[4, 5]);
            write_json(&upgrade_dir(&dir).join("healthy.json"), &json!({ "version": "0.1.0" })).unwrap();
            let pending = (name == "pending").then(|| on_probation(&dir, "3"));
            let (disk, counted) = (disk(&dir, 6 * DB), asked.clone());
            let free: Free = Arc::new(move |at| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                disk(at)
            });
            asked.store(0, std::sync::atomic::Ordering::SeqCst);
            let (pending, prune) = watchdog_on(&dir).begin_run(running, pending, free);
            assert_eq!((pending.is_none(), prune.is_some()), (name == "clean", name == "clean"), "{name}");
            if let Some(prune) = prune {
                prune.join().unwrap();
                // Live and five copies fill it; room for two is wanted.
                assert_eq!(names_in(&dir.join("backups")), [failed_of(4).as_str(), failed_of(5).as_str(), "pre-3"]);
            } else {
                // The build on disk is on probation before anything else: the
                // prune beside it is its own, which knows its snapshot.
                assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0, "{name}: no prune of the start's");
                assert!(pending.unwrap().snapshot.join("record.db").exists(), "{name}");
            }
            let _ = fs::remove_dir_all(&dir);
        }
    }

    /// A warm snapshot left behind goes before the room is looked at, so the
    /// backups that fit once it is gone stay; one the hub makes while the
    /// prune still waits is not it.
    #[test]
    fn a_watchdog_starting_deletes_the_warm_snapshots_left_before_any_backup() {
        let dir = backups_of("start-warm", &[1, 2, 3], &[]);
        let backups = dir.join("backups");
        let left = backups.join(".pre-0.2.0.warm");
        fs::create_dir(&left).unwrap();
        fs::write(left.join("record.db"), vec![0; DB as usize]).unwrap();
        write_json(&upgrade_dir(&dir).join("healthy.json"), &json!({ "version": "0.1.0" })).unwrap();
        // Live, three copies and the warm one leave room for one; two wanted.
        let held = locked_by_another(&dir);
        let (pending, prune) = watchdog_on(&dir).begin_run("0.1.0", None, Arc::new(disk(&dir, 6 * DB)));
        assert!(pending.is_none());
        fs::create_dir(backups.join(".pre-0.3.0.warm")).unwrap();
        drop(held);
        prune.unwrap().join().unwrap();
        assert_eq!(names_in(&backups), [".pre-0.3.0.warm", "pre-1", "pre-2", "pre-3"]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Copies as [`copy_file_with`] does, failing as a full disk would, and
    /// notes what `backups` held as the first copy began.
    fn copy_onto<'a>(data: &'a Path, free: &'a dyn Fn(&Path) -> Option<u64>, before: &'a std::cell::RefCell<Vec<String>>) -> impl Fn(&Path, &Path, bool) -> std::io::Result<bool> + 'a {
        move |src, dst, allow| {
            if before.borrow().is_empty() {
                *before.borrow_mut() = names_in(&data.join("backups"));
            }
            if free(data).unwrap() < fs::metadata(src)?.len() {
                return Err(std::io::Error::other("no space left (injected)"));
            }
            copy_file_with(src, dst, allow)
        }
    }

    #[test]
    fn a_snapshot_that_would_not_fit_has_old_backups_deleted_first() {
        // Live and six copies fill the disk but for half a copy.
        for (name, version, gone) in [
            ("fit-new", "0.3.0", vec![failed_of(1)]),
            // One of the same version from before is put aside, and goes
            // before any other.
            ("fit-again", "6", vec!["pre-6".to_owned()]),
        ] {
            let dir = backups_of(name, &[2, 3, 6], &[1, 4, 5]);
            let backups = dir.join("backups");
            let (free, before) = (disk(&dir, 7 * DB + DB / 2), std::cell::RefCell::new(Vec::new()));
            let had = names_in(&backups);
            let made = snapshot_using(&dir, version, None, false, &copy_onto(&dir, &free, &before), &free).unwrap();
            assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), vec![1; DB as usize], "{name}: whole");
            let mut left: Vec<String> = had.into_iter().filter(|n| !gone.contains(n)).chain([format!("pre-{version}")]).collect();
            left.sort();
            assert_eq!(before.into_inner(), left, "{name}: only what it took, before the copy");
            let _ = fs::remove_dir_all(&dir);
        }
        // Where nothing old can make it fit, the newest of each are left,
        // and the copy says what is wrong.
        let dir = backups_of("fit-never", &[2, 3], &[1, 4]);
        let (free, before) = (disk(&dir, 3 * DB + DB / 2), std::cell::RefCell::new(Vec::new()));
        let err = snapshot_using(&dir, "0.3.0", None, false, &copy_onto(&dir, &free, &before), &free).unwrap_err();
        assert_eq!(err.to_string(), "no space left (injected)");
        assert_eq!(names_in(&dir.join("backups")), [failed_of(4).as_str(), "pre-3"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_that_fits_or_is_made_from_the_warm_copy_deletes_nothing() {
        // Live and four copies, and either the room for one more and a tenth
        // of it to spare, or the warm copy and no room at all.
        for (name, warm, size) in [("fits", false, 6 * DB + DB / 10), ("fits-warm", true, 6 * DB)] {
            let dir = backups_of(name, &[2, 3], &[1, 4]);
            let warm = warm.then(|| warm_for(&dir, "0.3.0", &["record.db"], true));
            let (free, before) = (disk(&dir, size), std::cell::RefCell::new(Vec::new()));
            let made = snapshot_using(&dir, "0.3.0", warm.as_deref(), false, &copy_onto(&dir, &free, &before), &free).unwrap();
            assert_eq!(made.method, if warm.is_some() { "warm_pinned" } else { "copy" });
            assert_eq!(names_in(&dir.join("backups")), [failed_of(1).as_str(), failed_of(4).as_str(), "pre-0.3.0", "pre-2", "pre-3"], "{name}");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn after_a_rollback_old_failed_runs_go_and_never_what_it_left() {
        let dir = backups_of("room-rolled-back", &[1, 3], &[2, 4]);
        let backups = dir.join("backups");
        let snap = backups.join("pre-3");
        let left = restore(&dir, &snap, "0.2.0").unwrap();
        // The clock gone back since: what this rollback left is by its name
        // the oldest, and nothing on disk says it is needed.
        let folder = backups.join("failed-0.2.0-1");
        fs::rename(&left, &folder).unwrap();
        prune_snapshots(&dir, &[folder.clone(), snap.clone()], &stale_warm(&dir), &|_| Some(0));
        assert_eq!(names_in(&backups), ["failed-0.2.0-1", failed_of(4).as_str(), "pre-3"]);
        assert_eq!(fs::read(folder.join("record.db")).unwrap(), vec![1; DB as usize], "the failed run's, whole");
        assert_eq!(fs::read(dir.join("record.db")).unwrap(), vec![0; DB as usize], "the snapshot's, put back");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A watchdog for `data`, its install folder beside the backups.
    fn watchdog_on(data: &Path) -> Watchdog {
        let mut options = Options::from_env(data.to_path_buf(), "127.0.0.1:0".into());
        options.install = data.join("bin");
        fs::create_dir_all(&options.install).unwrap();
        Watchdog::bind(options).unwrap()
    }

    /// The update to `to` on probation, `pre-<to>` its snapshot, said in
    /// `pending.json` as a swap leaves it.
    fn on_probation(data: &Path, to: &str) -> Pending {
        let pending = Pending { to: to.into(), snapshot: data.join("backups").join(format!("pre-{to}")), ..pending_for(data) };
        write_json(&upgrade_dir(data).join("pending.json"), &serde_json::to_value(&pending).unwrap()).unwrap();
        pending
    }

    /// What a disk has free while a rollback makes room, by `disk`; not
    /// known from its marker on, so its prune goes by the count alone.
    fn until_marked(data: &Path, disk: impl Fn(&Path) -> Option<u64> + Send + Sync + 'static) -> Free {
        let pending = upgrade_dir(data).join("pending.json");
        Arc::new(move |at| {
            let marked = fs::read(&pending).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).is_none_or(|said| !said["rolling_back"].is_null());
            if marked {
                None
            } else {
                disk(at)
            }
        })
    }

    /// Has the copy back of `snapshot` fail with the databases moved aside
    /// and none back yet: it lists first a file of a folder `data` has not.
    fn fail_the_copy_back(snapshot: &Path) {
        fs::create_dir_all(snapshot.join("sub")).unwrap();
        fs::write(snapshot.join("sub/first"), "").unwrap();
        fs::write(snapshot.join("snapshot.json"), json!({ "files": ["sub/first", "record.db"], "at": snapshot_at(snapshot) }).to_string()).unwrap();
    }

    #[test]
    fn a_rollback_makes_room_before_its_marker_and_the_databases() {
        for fails in [false, true] {
            // Live and six copies, and room for half of one more.
            let dir = backups_of(&format!("back-room-{fails}"), &[1, 3, 5], &[2, 4, 6]);
            let backups = dir.join("backups");
            // A warm copy no hub is there to be making.
            fs::create_dir_all(backups.join(".pre-9.warm")).unwrap();
            if fails {
                fail_the_copy_back(&backups.join("pre-5"));
            }
            let watchdog = watchdog_on(&dir);
            let pending = on_probation(&dir, "5");
            let prune = watchdog.roll_back_on(&pending, "it did not come up", false, until_marked(&dir, disk(&dir, 7 * DB + DB / 2))).prune;
            assert_eq!(prune.is_none(), fails, "one that went wrong deletes nothing after");
            let last = said_in(&dir, "last.json").unwrap();
            assert_eq!(last["problems"].as_array().unwrap().is_empty(), !fails, "{last}");
            let own = PathBuf::from(last["kept"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned();
            // The oldest went for room, which the count would have left; then,
            // after one that went well, by the count, the oldest failed run's.
            let mut left = vec![failed_of(4), failed_of(6), own, "pre-3".into(), "pre-5".into()];
            if let Some(prune) = prune {
                prune.join().unwrap();
                assert_eq!(fs::read(dir.join("record.db")).unwrap(), vec![0; DB as usize], "the snapshot's, put back");
            } else {
                left.push(failed_of(2));
            }
            left.sort();
            assert_eq!(names_in(&backups), left, "fails={fails}");
            drop(watchdog);
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_rollback_short_of_room_deletes_what_an_earlier_one_left_and_never_its_own() {
        // The one snapshot, and what the rollback before this one left,
        // named by `last.json` or, an update having gone through since, not.
        for result in ["rolled_back", "done"] {
            let dir = backups_of(&format!("back-earlier-{result}"), &[2], &[1]);
            let backups = dir.join("backups");
            write_json(&upgrade_dir(&dir).join("last.json"), &json!({ "result": result, "kept_folders": [backups.join(failed_of(1))] })).unwrap();
            // Neither a swap's snapshot nor a prune may take it.
            snapshot_using(&dir, "3", None, false, &copy_file_with, &|_| Some(0)).unwrap();
            prune_snapshots(&dir, &[backups.join("pre-2"), backups.join("pre-3")], &stale_warm(&dir), &|_| Some(0));
            assert_eq!(names_in(&backups), [failed_of(1).as_str(), "pre-2", "pre-3"], "{result}");
            fs::remove_dir_all(backups.join("pre-3")).unwrap();

            let watchdog = watchdog_on(&dir);
            let pending = on_probation(&dir, "2");
            let prune = watchdog.roll_back_on(&pending, "it did not come up", false, until_marked(&dir, disk(&dir, 3 * DB + DB / 2))).prune;
            prune.expect("a whole rollback prunes").join().unwrap();
            let own = PathBuf::from(said_in(&dir, "last.json").unwrap()["kept"].as_str().unwrap());
            assert!(!backups.join(failed_of(1)).exists() && backups.join("pre-2").exists(), "{result}: {:?}", names_in(&backups));
            assert_eq!(fs::read(own.join("record.db")).unwrap(), vec![1; DB as usize], "{result}: the failed run's, whole");
            drop(watchdog);
            let _ = fs::remove_dir_all(&dir);
        }

        // Resumed, with nothing free whatever goes: the folders its earlier
        // runs moved the databases to stay, as do the newest snapshot, the one
        // put back, and the one a restore that failed left needed.
        let dir = backups_of("back-resumed", &[1, 2, 3, 6], &[4, 5, 7]);
        let backups = dir.join("backups");
        write_json(&upgrade_dir(&dir).join("last.json"), &json!({ "result": "rolled_back", "kept_folders": [backups.join(failed_of(7))], "snapshots": [backups.join("pre-1")] })).unwrap();
        let watchdog = watchdog_on(&dir);
        let pending = Pending { rolling_back: Some("it did not come up".into()), rollback_id: Some("r1".into()), kept: vec![backups.join(failed_of(4)), backups.join(failed_of(5))], ..on_probation(&dir, "3") };
        write_json(&watchdog.pending_path(), &serde_json::to_value(&pending).unwrap()).unwrap();
        watchdog.roll_back_on(&pending, "", false, Arc::new(|_| Some(0))).prune.expect("a whole rollback prunes").join().unwrap();
        let last = said_in(&dir, "last.json").unwrap();
        let own = folders_in(&last["kept_folders"]).pop().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let mut left = vec![failed_of(4), failed_of(5), own, "pre-1".into(), "pre-3".into(), "pre-6".into()];
        left.sort();
        assert_eq!(names_in(&backups), left);
        assert_eq!(last["snapshots"], json!([backups.join("pre-1")]), "still not put back: {last}");
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// `data` after a rollback of `0.2.0` whose copy back of the record
    /// failed: `pre-0.2.0` is the only whole copy of the databases.
    fn after_a_failed_restore(name: &str) -> (PathBuf, Watchdog) {
        let dir = backups_of(name, &[1, 2, 3, 4], &[1, 2, 3, 4, 5]);
        let clean = dir.join("backups/pre-0.2.0");
        fs::rename(dir.join("backups/pre-1"), &clean).unwrap();
        fail_the_copy_back(&clean);
        let watchdog = watchdog_on(&dir);
        let had = names_in(&dir.join("backups"));
        let prune = watchdog.roll_back_on(&on_probation(&dir, "0.2.0"), "it did not come up", false, Arc::new(|_| None)).prune;
        assert!(prune.is_none(), "after a restore that failed, nothing is deleted");
        let last = said_in(&dir, "last.json").unwrap();
        assert!(last["problems"][0].as_str().unwrap().starts_with("the databases: "), "the premise: {last}");
        assert!(!dir.join("record.db").exists() && !watchdog.pending_path().exists(), "the premise");
        assert_eq!(last["snapshots"], json!([clean]), "{last}");
        let now = names_in(&dir.join("backups"));
        assert!(had.iter().all(|name| now.contains(name)) && now.len() == had.len() + 1, "{had:?}, then {now:?}");
        // The old hub starts on what is there, and what failed it is gone.
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("record.db"), vec![2; DB as usize]).unwrap();
        (dir, watchdog)
    }

    #[test]
    fn the_snapshot_a_failed_restore_did_not_put_back_stays_until_an_update_goes_through() {
        let (dir, watchdog) = after_a_failed_restore("needed-other");
        let backups = dir.join("backups");
        let clean = backups.join("pre-0.2.0");
        let whole = || fs::read(clean.join("record.db")).is_ok_and(|bytes| bytes == vec![0; DB as usize]);
        let full = |_: &Path| Some(0);
        // A swap to another version, and its prune, with nothing free.
        let made = snapshot_using(&dir, "0.3.0", None, false, &copy_file_with, &full).unwrap();
        prune_snapshots(&dir, std::slice::from_ref(&made.dir), &stale_warm(&dir), &full);
        assert!(whole(), "{:?}", names_in(&backups));
        // Rolled back whole, the databases are as before that swap: still
        // without what the first restore failed to put back.
        let prune = watchdog.roll_back_on(&on_probation(&dir, "0.3.0"), "it did not come up", false, Arc::new(|_| Some(0))).prune;
        prune.expect("a whole rollback prunes").join().unwrap();
        assert_eq!(said_in(&dir, "last.json").unwrap()["snapshots"], json!([clean]));
        assert!(whole(), "{:?}", names_in(&backups));
        // An update went through: it goes as any old one does.
        watchdog.last(json!({ "result": "done" }), None);
        prune_snapshots(&dir, &[made.dir], &stale_warm(&dir), &full);
        assert!(!clean.exists());
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_same_update_tried_again_never_takes_the_snapshot_a_failed_restore_left() {
        let (dir, watchdog) = after_a_failed_restore("needed-again");
        let backups = dir.join("backups");
        let clean = backups.join("pre-0.2.0");
        let whole = || fs::read(clean.join("record.db")).is_ok_and(|bytes| bytes == vec![0; DB as usize]);
        let full = |_: &Path| Some(0);
        // Its copy fails, twice: each says so in `last.json`, as a swap that
        // was not made does.
        for _ in 0..2 {
            let before = std::cell::RefCell::new(Vec::new());
            snapshot_using(&dir, "0.2.0", None, false, &copy_onto(&dir, &full, &before), &full).unwrap_err();
            assert!(before.into_inner().contains(&"pre-0.2.0".to_owned()), "there under its name all along");
            watchdog.last(json!({ "result": "refused", "to": "0.2.0", "problems": [] }), None);
            prune_snapshots(&dir, &[], &stale_warm(&dir), &full);
            assert!(whole(), "{:?}", names_in(&backups));
        }
        // Made at last, beside it; and the next one in place of that.
        for _ in 0..2 {
            let made = snapshot_using(&dir, "0.2.0", None, false, &copy_file_with, &full).unwrap();
            assert_eq!(made.dir, backups.join("pre-0.2.0_2"));
            assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), vec![2; DB as usize]);
            assert!(whole(), "{:?}", names_in(&backups));
        }
        // Put back from it whole after all, it is needed no more.
        let prune = watchdog.roll_back_on(&on_probation(&dir, "0.2.0"), "it did not come up", false, Arc::new(|_| None)).prune;
        prune.expect("a whole rollback prunes").join().unwrap();
        assert_eq!(said_in(&dir, "last.json").unwrap()["snapshots"], Value::Null);
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A copy back that fails with its file begun, as on a disk that fills
    /// up: a folder is opened as a file is, and cannot be read as one.
    #[cfg(unix)]
    #[test]
    fn a_copy_back_that_fails_leaves_nothing_half_copied() {
        let dir = backups_of("back-half", &[1, 2], &[]);
        let snap = dir.join("backups/pre-2");
        fs::remove_file(snap.join("record.db")).unwrap();
        fs::create_dir_all(snap.join("record.db")).unwrap();
        copy_file_with(&snap.join("record.db"), &dir.join("begun"), false).unwrap_err();
        assert!(dir.join("begun").exists(), "the premise: it fails with its file begun");
        let watchdog = watchdog_on(&dir);
        let prune = watchdog.roll_back_on(&on_probation(&dir, "2"), "it did not come up", false, Arc::new(|_| None)).prune;
        assert!(prune.is_none(), "the premise: it failed");
        assert!(!names_in(&dir).iter().any(|name| name.ends_with(RESTORING)), "{:?}", names_in(&dir));
        let last = said_in(&dir, "last.json").unwrap();
        assert!(last["problems"][0].as_str().unwrap().starts_with("the databases: "), "what failed is what is said: {last}");
        assert_eq!(last["snapshots"], json!([snap]), "{last}");
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// What was not put back is read from `last.json` for as long as its
    /// snapshot is kept, and shown with no path or OS error in it.
    #[test]
    fn what_a_rollback_did_not_put_back_is_said_until_an_update_goes_through() {
        let (dir, watchdog) = after_a_failed_restore("left");
        let clean = dir.join("backups/pre-0.2.0");
        let left = || rollback_left(&last_said(&dir).unwrap());
        let first = left().unwrap();
        assert!(first.problems[0].starts_with(DATABASES_PROBLEM), "{first:?}");
        assert_eq!(first.snapshots, std::slice::from_ref(&clean));
        assert_eq!(first.detail(&dir), "not every database was put back; the databases from before the update are kept in backups/pre-0.2.0");
        // An update that was not made leaves it as it was.
        watchdog.last(json!({ "result": "refused", "to": "0.3.0", "problems": [] }), None);
        let later = left().unwrap();
        assert_eq!(later, RollbackLeft { problems: Vec::new(), snapshots: vec![clean] });
        assert_eq!(later.detail(&dir), "an earlier rollback did not finish cleanly; the databases from before the update are kept in backups/pre-0.2.0");
        watchdog.last(json!({ "result": "done", "to": "0.3.0" }), None);
        assert_eq!(left(), None);
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A swap cut short whose binaries did not all go back names no
    /// snapshot: that it did is said all the same until an update goes
    /// through, not only until the next one is refused.
    #[test]
    fn a_problem_with_no_snapshot_is_said_until_an_update_goes_through() {
        let dir = backups_of("left-unclean", &[1, 2], &[]);
        let watchdog = watchdog_on(&dir);
        let left = || rollback_left(&last_said(&dir).unwrap());
        let earlier = "an earlier rollback did not finish cleanly";
        // What was kept aside goes with the folder it is to take the place
        // of, so it cannot be put back: fails for any user, root too.
        let cut_short = || {
            fs::create_dir_all(watchdog.options.install.join("app/.prev")).unwrap();
            write_json(&watchdog.intent_path(), &json!({ "from": "0.1.0", "to": "0.2.0", "swapped": ["app/"], "added": [] })).unwrap();
            watchdog.finish_interrupted_swap();
        };
        let refused = || {
            write_json(&upgrade_dir(&dir).join("request.json"), &json!({ "from": "0.1.0", "version": "0.3.0" })).unwrap();
            assert!(watchdog.begin_swap("0.1.0").is_none());
            assert_eq!(last_said(&dir).unwrap()["result"], "refused");
        };
        cut_short();
        let first = left().unwrap();
        assert!(first.problems[0].starts_with("the binaries: ") && first.snapshots.is_empty(), "the premise: {first:?}");
        assert_eq!(first.detail(&dir), "the rollback did not finish cleanly");
        for _ in 0..2 {
            refused();
            assert_eq!(left(), Some(RollbackLeft { problems: Vec::new(), snapshots: Vec::new() }));
            assert_eq!(left().unwrap().detail(&dir), earlier);
        }
        // Nor does a later update put back whole mend it.
        watchdog.roll_back_on(&on_probation(&dir, "2"), "it did not come up", false, Arc::new(|_| None)).prune.expect("a whole rollback prunes").join().unwrap();
        assert_eq!(last_said(&dir).unwrap()["problems"], json!([]), "the premise");
        assert_eq!(left().unwrap().detail(&dir), earlier);
        watchdog.last(json!({ "result": "done", "to": "0.3.0" }), None);
        assert_eq!(left(), None);
        refused();
        assert_eq!(left(), None, "nothing of before the update that went through");

        // Beside a snapshot an earlier rollback left: still said once that
        // one is put back whole.
        let kept = dir.join("backups/pre-2");
        watchdog.last(json!({ "result": "rolled_back", "to": "2", "problems": ["the databases: denied"], "snapshots": [kept] }), None);
        cut_short();
        assert_eq!(left().unwrap().snapshots, std::slice::from_ref(&kept));
        watchdog.last(json!({ "result": "rolled_back", "to": "2", "problems": [] }), Some(&kept));
        assert_eq!(left(), Some(RollbackLeft { problems: Vec::new(), snapshots: Vec::new() }));
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A swap that was made but could not be written down is undone, and
    /// what did not go back of it is said, until an update goes through.
    #[test]
    fn a_swap_undone_says_what_did_not_go_back() {
        let dir = backups_of("undone-unclean", &[1], &[]);
        let watchdog = watchdog_on(&dir);
        let install = watchdog.options.install.clone();
        fs::write(install.join("pill-hub"), "old hub").unwrap();
        // `pending.json` cannot be written where a folder is.
        fs::create_dir_all(upgrade_dir(&dir).join("pending.json/in-the-way")).unwrap();
        let ask = || {
            let staged = install.join(".staging-3");
            fs::create_dir_all(&staged).unwrap();
            fs::write(staged.join("pill-hub"), "new hub").unwrap();
            write_json(&upgrade_dir(&dir).join("request.json"), &json!({ "from": "0.1.0", "version": "0.3.0", "staged": staged })).unwrap();
        };
        let last = || last_said(&dir).unwrap();

        ask();
        assert!(watchdog.begin_swap("0.1.0").is_none());
        let said = last();
        assert!(said["result"] == "rolled_back" && said["reason"].as_str().unwrap().starts_with("the swap was not made: pending.json: "), "the premise: {said}");
        assert_eq!(said["problems"], json!([]), "all of it went back");
        assert_eq!(fs::read_to_string(install.join("pill-hub")).unwrap(), "old hub");
        assert_eq!(rollback_left(&said), None);

        ask();
        assert!(watchdog.begin_swap_with("0.1.0", |_, _, _| Err(std::io::Error::other("denied"))).is_none());
        let said = last();
        assert_eq!((&said["result"], &said["problems"], &said["unclean"]), (&json!("rolled_back"), &json!(["the binaries: denied"]), &json!(true)));
        assert_eq!(why_and_left(rollback_detail(&said), &said, &dir).unwrap(), "the swap could not be made; the rollback did not finish cleanly");
        assert!(!watchdog.intent_path().exists());

        write_json(&upgrade_dir(&dir).join("request.json"), &json!({ "from": "0.1.0", "version": "0.4.0" })).unwrap();
        assert!(watchdog.begin_swap("0.1.0").is_none());
        assert_eq!(rollback_left(&last()).expect("still said").detail(&dir), "an earlier rollback did not finish cleanly");
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// One the watchdog's own swap fails half way says the same.
    #[cfg(unix)]
    #[test]
    fn a_swap_that_fails_half_way_says_what_did_not_go_back_in_last_json() {
        let dir = backups_of("half-way-unclean", &[1], &[]);
        let watchdog = watchdog_on(&dir);
        let install = watchdog.options.install.clone();
        fs::write(install.join("pill-hub"), "old hub").unwrap();
        // `cua/` goes in `../share/pill`, a link to nothing: no folder can
        // be made there, by root either, so the swap stops at it.
        fs::create_dir_all(dir.join("share")).unwrap();
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("share/pill")).unwrap();
        let staged = install.join(".staging-3");
        fs::create_dir_all(staged.join("cua")).unwrap();
        fs::write(staged.join("pill-hub"), "new hub").unwrap();
        for (undo_fails, problems) in [(false, json!([])), (true, json!(["the binaries: denied"]))] {
            write_json(&upgrade_dir(&dir).join("request.json"), &json!({ "from": "0.1.0", "version": "0.3.0", "staged": staged })).unwrap();
            let undo = |install: &Path, swapped: &[String], added: &[String]| if undo_fails { Err(std::io::Error::other("denied")) } else { unswap(install, swapped, added) };
            assert!(watchdog.begin_swap_with("0.1.0", undo).is_none());
            let said = last_said(&dir).unwrap();
            assert!(said["result"] == "rolled_back" && said["reason"].as_str().unwrap().starts_with("the swap was not made: the swap: making "), "the premise: {said}");
            assert_eq!(said["problems"], problems, "{said}");
            assert_eq!(rollback_left(&said).is_some(), undo_fails, "{said}");
        }
        assert_eq!(fs::read_to_string(install.join("pill-hub")).unwrap(), "old hub");
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// An undo goes on past what cannot go back, so the old hub is there to
    /// run, and `last.json` names each that did not.
    #[test]
    fn an_undo_that_fails_at_the_app_still_puts_the_programs_back() {
        let dir = backups_of("undo-goes-on", &[1], &[]);
        let watchdog = watchdog_on(&dir);
        let install = watchdog.options.install.clone();
        // What was kept aside goes with the folder it is to take the place
        // of, so it cannot be put back: fails for any user, root too.
        for folder in ["app/.prev", "plugins/.prev"] {
            fs::create_dir_all(install.join(folder)).unwrap();
        }
        for name in ["pill-hub", "pill-node"] {
            fs::write(install.join(name), "new").unwrap();
            fs::write(install.join(format!("{name}.prev")), "old").unwrap();
        }
        fs::write(install.join("pill-shim"), "new").unwrap();
        write_json(&watchdog.intent_path(), &json!({ "from": "0.1.0", "to": "0.2.0", "swapped": ["app/", "pill-hub", "pill-node", "plugins/"], "added": ["pill-shim"] })).unwrap();
        watchdog.finish_interrupted_swap();
        for name in ["pill-hub", "pill-node"] {
            assert_eq!(fs::read_to_string(install.join(name)).unwrap(), "old", "{name}");
            assert!(!install.join(format!("{name}.prev")).exists(), "{name}");
        }
        assert!(!install.join("pill-shim").exists(), "the new one goes");
        let said = last_said(&dir).unwrap();
        let problem = said["problems"][0].as_str().unwrap();
        assert!(problem.starts_with("the binaries: moving "), "{said}");
        for name in ["app/", "plugins/"] {
            assert!(problem.contains(&format!(" back to {}: ", install.join(name).display())), "{name}: {said}");
        }
        assert_eq!(rollback_left(&said).unwrap().detail(&dir), "the rollback did not finish cleanly");
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    /// As a service user meets it: a new `app/` that cannot be deleted, in
    /// place of an old one or of none.
    #[cfg(unix)]
    #[test]
    fn an_undo_names_the_folder_it_cannot_delete_and_puts_the_hub_back() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |at: &Path, mode| fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
        let dir = scratch("undo-locked");
        let (app, locked) = (dir.join("app"), dir.join("app/locked"));
        fs::create_dir_all(&locked).unwrap();
        fs::create_dir_all(dir.join("app.prev")).unwrap();
        fs::write(locked.join("file"), "new").unwrap();
        mode(&dir, 0o777);
        mode(&app, 0o777);
        mode(&locked, 0o555);
        let names = |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() };
        for (swapped, added) in [(names(&["app", "pill-hub"]), names(&[])), (names(&["pill-hub"]), names(&["app"]))] {
            fs::write(dir.join("pill-hub"), "new").unwrap();
            fs::write(dir.join("pill-hub.prev"), "old").unwrap();
            let named = || unswap(&dir, &swapped, &added).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied && e.to_string().starts_with(&format!("removing {}: ", app.display())));
            // SAFETY: reads the process's effective user id.
            let root = unsafe { libc::geteuid() } == 0;
            // Root deletes it all the same: undone as nobody.
            assert!(if root { as_nobody(named) } else { named() }, "added {added:?}: the error names it");
            assert_eq!(fs::read_to_string(dir.join("pill-hub")).unwrap(), "old", "added {added:?}");
            assert!(locked.join("file").exists() && dir.join("app.prev").is_dir(), "the premise: the new app is still there, the old one kept aside");
        }
        mode(&locked, 0o755);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_build_that_did_not_come_up_says_the_databases_are_back_only_when_they_are() {
        assert_eq!(did_not_come_up("0.2.0", &[]), "0.2.0 did not come up; databases put back");
        let marker = "the rollback's marker (pending.json): denied".to_owned();
        assert_eq!(did_not_come_up("0.2.0", std::slice::from_ref(&marker)), "0.2.0 did not come up; databases put back", "another problem is not theirs");
        assert_eq!(did_not_come_up("0.2.0", &[marker, format!("{DATABASES_PROBLEM}denied")]), "0.2.0 did not come up; not every database was put back: denied");
    }

    #[test]
    fn a_swap_cut_short_says_the_old_binaries_are_back_only_when_they_are() {
        assert_eq!(swap_cut_short("0.2.0", &[]), "it stopped in the middle of the swap to 0.2.0; the old binaries are back");
        let problems = [binaries_problem(&std::io::Error::other("denied"))];
        assert_eq!(swap_cut_short("0.2.0", &problems), "it stopped in the middle of the swap to 0.2.0; the old binaries did not all go back: the binaries: denied");
    }

    #[test]
    fn what_a_rollback_left_is_shown_in_fixed_words_alone() {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-left-words-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let left = |problems: Value, snapshots: Value| rollback_left(&json!({ "result": "rolled_back", "problems": problems, "snapshots": snapshots })).map(|left| left.detail(&dir));
        assert_eq!(left(json!([]), Value::Null), None, "a clean one");
        assert_eq!(left(Value::Null, Value::Null), None, "one that does not say");
        // As a watchdog before `snapshots` said it.
        assert_eq!(left(json!(["the databases: /home/ada/record.db: No space left on device (os error 28)"]), Value::Null).unwrap(), "not every database was put back");
        let made = |name: &str| {
            fs::create_dir_all(dir.join(name)).unwrap();
            dir.join(name)
        };
        let kept = made("backups/pre-1.0.0_2");
        assert_eq!(left(json!(["the binaries: /opt/pill: denied"]), json!([kept])).unwrap(), "the rollback did not finish cleanly; the databases from before the update are kept in backups/pre-1.0.0_2");
        for odd in [made("ada"), made("pre-a b"), made("pre-(b)"), "/".into()] {
            assert_eq!(left(json!(["the binaries: x"]), json!([odd])).unwrap(), "the rollback did not finish cleanly", "{odd:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// A snapshot moved or deleted by hand is not said to be kept, and takes
    /// no place of one that is.
    #[test]
    fn a_snapshot_that_is_gone_is_not_shown_as_kept() {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-left-gone-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let snapshots: Vec<PathBuf> = (1..=4).map(|n| dir.join(format!("backups/pre-0.{n}.0"))).collect();
        let left = RollbackLeft { problems: Vec::new(), snapshots: snapshots.clone() };
        assert_eq!(left.detail(&dir), "an earlier rollback did not finish cleanly");
        fs::create_dir_all(&snapshots[3]).unwrap();
        assert_eq!(left.kept_and_gone(&dir), (vec![snapshots[3].clone()], snapshots[..3].iter().map(PathBuf::as_path).collect()));
        assert_eq!(left.detail(&dir), "an earlier rollback did not finish cleanly; the databases from before the update are kept in backups/pre-0.4.0");
        // One that cannot be looked at may still be there.
        let unread = RollbackLeft { snapshots: vec![PathBuf::from("backups/\0/pre-0.1.0")], ..left };
        assert_eq!(unread.detail(&dir), "an earlier rollback did not finish cleanly; the databases from before the update are kept in backups/pre-0.1.0");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The hub's folder moved: `last.json` still names its snapshots where
    /// they were. One is found where it is now, by its name, as a prune does.
    #[test]
    fn a_snapshot_in_a_folder_since_moved_is_found_by_its_name() {
        let (was, _) = after_a_failed_restore("left-moved");
        let now = was.with_extension("moved");
        let _ = fs::remove_dir_all(&now);
        fs::rename(&was, &now).unwrap();
        let left = rollback_left(&last_said(&now).unwrap()).unwrap();
        assert_eq!(left.snapshots, [was.join("backups/pre-0.2.0")], "the premise: named where it was");
        assert_eq!(left.kept_and_gone(&now), (vec![now.join("backups/pre-0.2.0")], vec![]));
        assert_eq!(left.detail(&now), "not every database was put back; the databases from before the update are kept in backups/pre-0.2.0");
        let (snapshots, _) = backups_in(&now, &[], false).unwrap();
        assert!(snapshots.iter().any(|backup| backup.protected && backup.dir == now.join("backups/pre-0.2.0")), "the one a prune keeps");
        // Where it was named comes first, should both be there.
        fs::create_dir_all(was.join("backups/pre-0.2.0")).unwrap();
        assert_eq!(left.kept_and_gone(&now).0, [was.join("backups/pre-0.2.0")]);
        // In neither: gone, and named as `last.json` does.
        fs::remove_dir_all(&was).unwrap();
        fs::remove_dir_all(now.join("backups/pre-0.2.0")).unwrap();
        assert_eq!(left.kept_and_gone(&now), (vec![], vec![was.join("backups/pre-0.2.0").as_path()]));
        assert_eq!(left.detail(&now), "not every database was put back");
        let _ = fs::remove_dir_all(&now);
    }

    /// Why an update was rolled back is told from what the rollback left,
    /// whatever that was; and no reason holds the words that tell them apart.
    #[test]
    fn why_an_update_was_rolled_back_is_read_apart_from_what_was_left() {
        let dir = Path::new("/nowhere");
        let why = "/healthz said status 503, runner stalled while the gateway was draining";
        for (problems, snapshots) in [(json!(["the databases: denied"]), json!([])), (json!(["the binaries: denied"]), json!([])), (json!([]), json!(["\0/pre-0.1.0"]))] {
            let last = json!({ "result": "rolled_back", "problems": problems, "snapshots": snapshots });
            let both = why_and_left(Some(why.into()), &last, dir).unwrap();
            assert!(both.starts_with(&format!("{why}; ")), "{both}");
            assert_eq!(why_of(&both), Some(why), "{both}");
            assert_eq!(why_of(&why_and_left(None, &last, dir).unwrap()), None);
        }
        let clean = json!({ "result": "done" });
        assert_eq!(why_and_left(Some(why.into()), &clean, dir).as_deref(), Some(why));
        assert_eq!(why_and_left(None, &clean, dir), None);
        for reason in ROLLBACK_REASONS.iter().chain(ROLLBACK_BODY_ENDS).chain(&["the swap could not be made"]) {
            assert_eq!(why_of(reason), Some(*reason));
        }
    }

    #[test]
    fn a_last_json_that_cannot_be_read_is_never_taken_for_none() {
        let dir = backups_of("last-unread", &[1], &[]);
        assert_eq!(last_said(&dir), Ok(Value::Null), "none there");
        fs::create_dir_all(upgrade_dir(&dir)).unwrap();
        fs::write(upgrade_dir(&dir).join("last.json"), "{\"result\": ").unwrap();
        assert!(last_said(&dir).unwrap_err().contains("last.json"));
        // The next is written over it all the same.
        let watchdog = watchdog_on(&dir);
        watchdog.last(json!({ "result": "refused", "to": "2" }), None);
        assert_eq!(last_said(&dir), Ok(json!({ "result": "refused", "to": "2" })));
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_swaps_snapshot_is_made_once_what_a_restore_half_copied_is_gone() {
        let dir = backups_of("swap-half", &[1], &[]);
        let half = dir.join(format!("record.db{RESTORING}"));
        fs::write(&half, "half").unwrap();
        let made = snapshot_for_swap(&dir, "2", None).unwrap();
        assert!(!half.exists() && made.dir.join("record.db").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_rollback_cut_short_had_half_copied_goes_before_any_backup() {
        let dir = backups_of("back-cut-short", &[1, 2, 3], &[]);
        let half = dir.join(format!("record.db{RESTORING}"));
        fs::write(&half, vec![0; DB as usize / 2]).unwrap();
        let watchdog = watchdog_on(&dir);
        // No room while it is there, and all there is once it is gone.
        let at = half.clone();
        let free = until_marked(&dir, move |_| Some(if at.exists() { 0 } else { 100 * DB }));
        watchdog.roll_back_on(&on_probation(&dir, "2"), "it did not come up", false, free).prune.expect("a whole rollback prunes").join().unwrap();
        let left: Vec<String> = names_in(&dir.join("backups")).into_iter().filter(|name| name.starts_with("pre-")).collect();
        assert_eq!(left, ["pre-1", "pre-2", "pre-3"]);
        assert!(!half.exists());
        assert_eq!(fs::read(dir.join("record.db")).unwrap(), vec![0; DB as usize], "the snapshot's, put back");
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_old_is_deleted_while_what_is_needed_cannot_be_read() {
        for (n, name) in ["pending.json", "last.json"].into_iter().enumerate() {
            for folder in [false, true] {
                let dir = backups_of(&format!("needed-unread-{n}-{folder}"), &[1, 2, 3, 4, 5], &[1, 2, 3, 4, 5]);
                let backups = dir.join("backups");
                let had = names_in(&backups);
                let path = upgrade_dir(&dir).join(name);
                fs::create_dir_all(if folder { path.as_path() } else { path.parent().unwrap() }).unwrap();
                if !folder {
                    fs::write(&path, "{\"snapshot\": ").unwrap();
                }
                prune_snapshots(&dir, &[], &stale_warm(&dir), &|_| Some(0));
                assert_eq!(names_in(&backups), had, "{name}");
                snapshot_using(&dir, "6", None, false, &copy_file_with, &|_| Some(0)).unwrap();
                assert!(had.iter().all(|name| backups.join(name).exists()), "{name}");
                // Nor is one of the same version, which it may name.
                if name == "last.json" {
                    let made = snapshot_using(&dir, "5", None, false, &copy_file_with, &|_| Some(0)).unwrap();
                    assert_eq!(made.dir, backups.join("pre-5_2"));
                    assert_eq!(fs::read(backups.join("pre-5/record.db")).unwrap(), vec![0; DB as usize]);
                }
                let _ = fs::remove_dir_all(&dir);
            }
        }
    }

    #[test]
    fn a_warm_copy_left_over_goes_before_any_backup_and_never_the_one_in_use() {
        let dir = backups_of("room-warm", &[1], &[2]);
        fs::write(dir.join("keys.db"), vec![3; DB as usize]).unwrap();
        let orphan = warm_for(&dir, "0.1.0", &["record.db"], true);
        let used = warm_for(&dir, "0.3.0", &["record.db"], true);
        // Two live, two backups, two warm, and room for half of keys.db.
        let (free, before) = (disk(&dir, 6 * DB + DB / 2), std::cell::RefCell::new(Vec::new()));
        let made = snapshot_using(&dir, "0.3.0", Some(&used), false, &copy_onto(&dir, &free, &before), &free).unwrap();
        assert_eq!(made.method, "warm_pinned", "the one in use was taken");
        assert!(!orphan.exists());
        assert_eq!(names_in(&dir.join("backups")), [failed_of(2).as_str(), "pre-0.3.0", "pre-1"]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A rollback that begins while a prune looks at what there is: held
    /// at its read of `pending.json`, a pipe here.
    #[cfg(unix)]
    #[test]
    fn a_folder_made_while_a_prune_reads_what_is_needed_is_never_taken_for_an_old_one() {
        let dir = backups_of("room-race", &[], &[1, 2]);
        let backups = dir.join("backups");
        fs::create_dir_all(upgrade_dir(&dir)).unwrap();
        let pending = upgrade_dir(&dir).join("pending.json");
        mkfifo_at(&pending);
        let data = dir.clone();
        let found = std::thread::spawn(move || backups_in(&data, &[], false).unwrap().1);
        // Open once it is read from.
        let mut held = fs::OpenOptions::new().write(true).open(&pending).unwrap();
        // The clock gone back: by its name, older than the others.
        fs::create_dir_all(backups.join("failed-0.2.0-1")).unwrap();
        write_json(&upgrade_dir(&dir).join("last.json"), &json!({ "result": "rolled_back", "kept_folders": [backups.join(failed_of(1))] })).unwrap();
        held.write_all(b"{}").unwrap();
        drop(held);
        let found: Vec<(String, bool)> = found.join().unwrap().into_iter().map(|old| (old.dir.file_name().unwrap().to_string_lossy().into_owned(), old.protected)).collect();
        assert_eq!(found, [(failed_of(2), false), (failed_of(1), true)], "listed first, and last.json read last");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_that_leaves_its_unit_out_is_counted_in_blocks() {
        assert_eq!((bytes_of(3, 512, 4096), bytes_of(3, 0, 4096), bytes_of(3, 0, 0), bytes_of(0, 512, 0)), (Some(1536), Some(12288), None, Some(0)));
    }

    #[test]
    fn the_free_room_of_a_disk_is_read_and_unknown_where_there_is_none() {
        let dir = scratch("free");
        assert!(free_bytes(&dir).is_some_and(|free| free > 0));
        assert_eq!(free_bytes(&dir.join("gone")), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_a_release_is_never_planned() {
        let dir = scratch("plan-link");
        let (install, staged) = (dir.join("install"), dir.join("staged"));
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(dir.join("elsewhere")).unwrap();
        fs::create_dir_all(&staged).unwrap();
        fs::write(staged.join("pill-hub"), "hub").unwrap();
        std::os::unix::fs::symlink(staged.join("pill-hub"), staged.join("pill-node")).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), staged.join("plugins")).unwrap();
        let planned = plan_with_overrides(&install, &staged, None, None, None).unwrap();
        assert_eq!(planned, vec![("pill-hub".to_owned(), "pill-hub".to_owned())]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_cut_off_before_it_was_whole_goes_before_whole_ones() {
        let dir = scratch("prune-partial");
        fs::write(dir.join("record.db"), "v1").unwrap();
        for (name, at) in [("a", 1), ("b", 2)] {
            let snap = dir.join("backups").join(format!("pre-{name}"));
            fs::create_dir_all(&snap).unwrap();
            fs::write(snap.join("snapshot.json"), json!({ "files": [], "at": at }).to_string()).unwrap();
        }
        // No `snapshot.json`, and its folder newer than the others: it is
        // still the first to go.
        let partial = dir.join("backups/pre-partial");
        fs::create_dir_all(&partial).unwrap();
        fs::write(partial.join("record.db"), "half copied").unwrap();
        snapshot(&dir, "c").unwrap();
        let left = names_in(&dir.join("backups"));
        assert_eq!(left, ["pre-a", "pre-b", "pre-c"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_json_goes_only_when_the_build_on_disk_is_surely_another() {
        let dir = scratch("held");
        let install = dir.join("bin");
        fs::create_dir_all(&install).unwrap();
        let mut options = Options::from_env(dir.join("data"), "127.0.0.1:0".into());
        options.install = install.clone();
        let watchdog = Watchdog::bind(options).unwrap();
        let (hub, marker) = (install.join(hub_file_name()), watchdog.held_path());
        let put = |text: &str| {
            fs::write(install.join("pill-hub.tmp"), text).unwrap();
            fs::rename(install.join("pill-hub.tmp"), &hub).unwrap();
        };
        put("broken 0.2.0");
        let hold = || watchdog.keep_held("0.2.0", program_id(&hub).as_ref());
        hold();
        // The same file: held, also when its self-check said nothing.
        assert_eq!(watchdog.still_held("0.2.0").as_deref(), Some("0.2.0"));
        assert_eq!(watchdog.still_held("").as_deref(), Some("0.2.0"));
        // The file cannot be read: not held, and the marker stays.
        fs::remove_file(&hub).unwrap();
        assert_eq!((watchdog.still_held(""), watchdog.still_held("0.2.0")), (None, None));
        assert!(marker.exists());
        // Another file of the same version: not held. With no version from
        // its self-check the marker still stays; with one, it goes.
        put("fixed 0.2.0, longer");
        assert_eq!(watchdog.still_held(""), None);
        assert!(marker.exists());
        assert_eq!(watchdog.still_held("0.2.0"), None);
        assert!(!marker.exists());
        // The same file, another version said: it goes.
        hold();
        assert_eq!(watchdog.still_held("0.3.0"), None);
        assert!(!marker.exists());
        // The same file, its version now the last one seen healthy: not
        // held; it goes once the version is known.
        hold();
        watchdog.keep_healthy("0.2.0", None);
        assert_eq!(watchdog.still_held(""), None);
        assert!(marker.exists());
        assert_eq!(watchdog.still_held("0.2.0"), None);
        assert!(!marker.exists());
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_self_check_that_does_not_answer_says_the_healthy_version_only_for_the_file_seen_healthy() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("version-here");
        let install = dir.join("bin");
        fs::create_dir_all(&install).unwrap();
        let mut options = Options::from_env(dir.join("data"), "127.0.0.1:0".into());
        options.install = install.clone();
        let watchdog = Watchdog::bind(options).unwrap();
        let hub = install.join("pill-hub");
        // Put in place by a rename, as a deploy does: a new file each time.
        let put = |text: &str| {
            fs::write(install.join("pill-hub.tmp"), text).unwrap();
            fs::set_permissions(install.join("pill-hub.tmp"), fs::Permissions::from_mode(0o755)).unwrap();
            fs::rename(install.join("pill-hub.tmp"), &hub).unwrap();
        };
        let answers = "#!/bin/sh\necho '{\"ok\":true,\"version\":\"0.3.0\"}'\n";
        let silent = "#!/bin/sh\nexit 1\n";
        put(silent);
        let seen = program_id(&hub);
        assert!(seen.is_some());
        // Nothing seen healthy yet.
        assert_eq!(watchdog.version_here(seen.as_ref()), None);
        // A healthy.json of an older watchdog, with no file: read as before,
        // and no file is taken for it.
        write_json(&watchdog.healthy_path(), &json!({ "version": "0.1.0", "at": 1 })).unwrap();
        assert_eq!(watchdog.healthy_version().as_deref(), Some("0.1.0"));
        assert_eq!(watchdog.version_here(seen.as_ref()), None);
        // The file seen healthy: its version, though it says nothing.
        watchdog.keep_healthy("0.1.0", seen.as_ref());
        let kept: Value = serde_json::from_slice(&fs::read(watchdog.healthy_path()).unwrap()).unwrap();
        assert_eq!((kept["version"].clone(), kept["file"].clone()), (json!("0.1.0"), seen.clone().unwrap()));
        assert_eq!(watchdog.healthy_version().as_deref(), Some("0.1.0"));
        assert_eq!(watchdog.version_here(seen.as_ref()).as_deref(), Some("0.1.0"));
        assert_eq!(watchdog.version_here(None), None);
        // Another file put in its place that says nothing: unknown.
        put("#!/bin/sh\n# another build\nexit 1\n");
        let other = program_id(&hub);
        assert_ne!(other, seen);
        assert_eq!(watchdog.version_here(other.as_ref()), None);
        // A self-check that answers is always what counts.
        put(answers);
        // (Asked a few times: a file just written may be busy for a moment
        // while another test's child is forked.)
        let said = (0..20).find_map(|_| watchdog.version_here(program_id(&hub).as_ref()).or_else(|| {
            std::thread::sleep(Duration::from_millis(50));
            None
        }));
        assert_eq!(said.as_deref(), Some("0.3.0"));
        drop(watchdog);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_watchdog_for_the_same_folder_refuses() {
        let dir = scratch("lock");
        let first = lock(&dir).unwrap();
        let err = lock(&dir).unwrap_err();
        assert!(err.to_string().contains("another pill-watchdog"), "{err}");
        drop(first);
        assert!(lock(&dir).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    fn pending_for(dir: &Path) -> Pending {
        Pending { from: "0.1.0".into(), to: "0.2.0".into(), swapped: vec![], added: vec![], snapshot: dir.join("backups/pre-0.2.0"), at: 1, bundled: false, reloaded: false, stage: Stage::Hub, gateway_entered: false, rolling_back: None, rollback_id: None, kept: Vec::new() }
    }

    /// What a restore's marker says is what the hub reads back of it,
    /// field for field, and one that names no rollback is none.
    #[test]
    fn a_restore_marker_reads_back_as_it_was_written() {
        let dir = scratch("restored-marker");
        let marked = Pending { rollback_id: Some("r7".into()), at: 1_000, kept: vec![dir.join("a"), dir.join("never made"), dir.join("b")], ..pending_for(&dir) };
        for made in ["a", "b"] {
            fs::create_dir_all(dir.join(made)).unwrap();
        }
        assert_eq!(parse_restored(&restored_marker(&marked, 2_000, None)), Some(Restored { rollback_id: "r7".into(), at: 2_000, copy_at: 1_000, kept_folders: vec![dir.join("a"), dir.join("b")] }));
        assert_eq!(parse_restored(&json!({ "rollback_id": "r7" })), Some(Restored { rollback_id: "r7".into(), at: 0, copy_at: 0, kept_folders: Vec::new() }), "an older watchdog's, or one cut");
        assert_eq!(parse_restored(&restored_marker(&Pending { rollback_id: None, ..marked.clone() }, 2_000, None)), None, "no rollback named");
        assert_eq!(parse_restored(&json!({ "rollback_id": " ", "at": 2_000 })), None, "an empty name");
        assert_eq!(restored_path(&dir), dir.join("upgrade/restored.json"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// A restore after another names both, in order, however many came
    /// before, to a bound; one resumed is never its own earlier one, and
    /// what cannot be read of the last file is passed over.
    #[test]
    fn a_restore_marker_names_the_restores_before_it() {
        let dir = scratch("restored-earlier");
        let marked = |id: &str, at: i64| Pending { rollback_id: Some(id.into()), at, kept: vec![dir.join(id)], ..pending_for(&dir) };
        let ids = |said: &Value| parse_restores(said).into_iter().map(|one| one.rollback_id).collect::<Vec<_>>();
        for made in ["r1", "r2"] {
            fs::create_dir_all(dir.join(made)).unwrap();
        }
        let first = restored_marker(&marked("r1", 1_000), 2_000, None);
        assert_eq!((ids(&first), first.get("earlier")), (vec!["r1".to_owned()], None));
        let second = restored_marker(&marked("r2", 3_000), 4_000, Some(&first));
        assert_eq!(parse_restores(&second), [Restored { rollback_id: "r1".into(), at: 2_000, copy_at: 1_000, kept_folders: vec![dir.join("r1")] }, Restored { rollback_id: "r2".into(), at: 4_000, copy_at: 3_000, kept_folders: vec![dir.join("r2")] }]);
        assert_eq!(parse_restored(&second).map(|last| last.rollback_id).as_deref(), Some("r2"), "read as the last by one that knows no other");
        assert_eq!(ids(&restored_marker(&marked("r2", 3_000), 5_000, Some(&second))), ["r1", "r2"], "resumed");
        let mut said = second;
        for n in 3..=20 {
            said = restored_marker(&marked(&format!("r{n}"), n * 1_000), n * 1_000 + 1, Some(&said));
        }
        assert_eq!(ids(&said), (12..=20).map(|n| format!("r{n}")).collect::<Vec<_>>());
        assert!(said["earlier"].as_array().unwrap().iter().all(|one| one.get("earlier").is_none()), "{said}");
        for before in [json!(null), json!([1]), json!({ "at": 1 }), json!({ "rollback_id": " ", "earlier": "r0" })] {
            assert_eq!(ids(&restored_marker(&marked("r1", 1_000), 2_000, Some(&before))), ["r1"], "{before}");
        }
        assert!(parse_restores(&json!({ "earlier": [{ "rollback_id": "r1" }] })).is_empty(), "its own names none");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A restore puts the databases back and leaves the hub's notes of its
    /// sandboxes and their jobs as the failed run left them: a sandbox made
    /// since the copy is there still, and bills, whatever the record says.
    #[test]
    fn a_restore_leaves_the_notes_of_sandboxes_as_they_are() {
        let dir = scratch("restore-sandbox-notes");
        let notes = ["sandbox-active-jobs.json", "sandbox-creating-jobs.json", "sandbox-job-journal.json", "sandbox-jobs.json"];
        fs::write(dir.join("record.db"), "before").unwrap();
        notes.iter().for_each(|name| fs::write(dir.join(name), "before").unwrap());
        let snap = snapshot(&dir, "0.2.0").unwrap();
        fs::write(dir.join("record.db"), "since").unwrap();
        notes.iter().for_each(|name| fs::write(dir.join(name), "since").unwrap());
        restore(&dir, &snap, "0.2.0").unwrap();
        assert_eq!(fs::read_to_string(dir.join("record.db")).unwrap(), "before");
        for name in notes {
            assert!(!snap.join(name).exists(), "{name}");
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), "since", "{name}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rollback_is_said_only_by_its_own_name_and_never_by_an_empty_one() {
        let dir = scratch("said");
        let said = |id: &str| json!({ "result": "rolled_back", "from": "0.1.0", "to": "0.2.0", "problems": [], "rollback_id": id, "at": 5 });
        let named = |id: Option<&str>| Pending { rolling_back: Some("it did not come up".into()), rollback_id: id.map(str::to_owned), ..pending_for(&dir) };
        assert!(rollback_said(&named(Some("r1")), &said("r1")));
        assert!(!rollback_said(&named(Some("r1")), &said("r0")));
        assert!(!rollback_said(&named(None), &said("r1")));
        // A hand-edited marker and last.json that both name no rollback
        // (`""`): never taken for one said.
        assert!(!rollback_said(&named(Some("")), &said("")));
        // Said with problems (a restore that failed): made again.
        let mut failed = said("r1");
        failed["problems"] = json!(["the databases: no space left"]);
        assert!(!rollback_said(&named(Some("r1")), &failed));
        // And a marker with an empty name is given a real one.
        let marked = rollback_marker(&named(Some("")), "again", &dir.join("f"), || "r9".into());
        assert_eq!((marked.rollback_id.as_deref(), marked.rolling_back.as_deref()), (Some("r9"), Some("it did not come up")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rollback_resumed_mid_move_lists_every_folder_it_moved_the_databases_to() {
        let dir = scratch("kept");
        fs::write(dir.join("keys.db"), "keys").unwrap();
        fs::write(dir.join("record.db"), "v1").unwrap();
        let snap = snapshot(&dir, "0.2.0").unwrap();
        // The failed run: the record migrated, a write-ahead log beside it.
        fs::write(dir.join("record.db"), "migrated").unwrap();
        fs::write(dir.join("record.db-wal"), "wal").unwrap();
        // The first run of the rollback moves keys.db aside and stops (the
        // rest out of its sight here, as a power cut mid-move leaves them).
        let first = failed_folder(&dir, "0.2.0", 7);
        let marked = rollback_marker(&pending_for(&dir), "it did not come up", &first, || "r1".into());
        let aside = dir.join("aside");
        fs::create_dir_all(&aside).unwrap();
        for name in ["record.db", "record.db-wal"] {
            fs::rename(dir.join(name), aside.join(name)).unwrap();
        }
        fs::write(snap.join("snapshot.json"), json!({ "files": [], "at": 1 }).to_string()).unwrap();
        restore_into(&dir, &snap, &first).unwrap();
        fs::write(snap.join("snapshot.json"), json!({ "files": ["keys.db", "record.db"], "at": 1 }).to_string()).unwrap();
        for name in ["record.db", "record.db-wal"] {
            fs::rename(aside.join(name), dir.join(name)).unwrap();
        }
        // Resumed in the same millisecond: a folder of its own, never the
        // first one again.
        let second = failed_folder(&dir, "0.2.0", 7);
        assert_ne!(second, first);
        assert!(second.file_name().unwrap().to_str().unwrap().ends_with("-7-2"), "{}", second.display());
        let resumed = rollback_marker(&marked, "another reason", &second, || panic!("a resumed rollback keeps its name"));
        assert_eq!(resumed.rollback_id.as_deref(), Some("r1"));
        assert_eq!(resumed.rolling_back.as_deref(), Some("it did not come up"));
        assert_eq!(resumed.kept, vec![first.clone(), second.clone()]);
        // A folder listed already is not listed twice.
        assert_eq!(rollback_marker(&resumed, "", &second, || unreachable!()).kept, vec![first.clone(), second.clone()]);
        // A folder a stop left listed and never made is said of no one.
        let never = rollback_marker(&resumed, "", &dir.join("backups/failed-0.2.0-9"), || unreachable!());
        restore_into(&dir, &snap, &second).unwrap();
        let last = rollback_last(&never, "it did not come up", &[], 11);
        assert_eq!(last["kept_folders"], json!([first, second]));
        assert_eq!(last["kept"], json!(first));
        assert_eq!(last["rollback_id"], "r1");
        assert!(rollback_said(&never, &last));
        // Between them, the failed run's databases as it left them.
        assert_eq!(fs::read_to_string(first.join("keys.db")).unwrap(), "keys");
        assert_eq!(fs::read_to_string(second.join("record.db")).unwrap(), "migrated");
        assert_eq!(fs::read_to_string(second.join("record.db-wal")).unwrap(), "wal");
        assert_eq!(fs::read_to_string(dir.join("record.db")).unwrap(), "v1");
        let _ = fs::remove_dir_all(&dir);
    }

    // --- fast snapshots -----------------------------------------------------

    /// `n` bytes that differ from block to block.
    fn bytes(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[i % 4] ^ seed).collect()
    }

    /// What is in `dir`, but for the lock a prune leaves there.
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name != PRUNE_LOCK).collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    fn ino(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path).unwrap().ino()
    }

    /// A warm snapshot for `version` as the hub leaves it: a copy of each
    /// of `files` and its `warm.json`, pinned with the live file's stamp
    /// when `pinned`.
    fn warm_for(data: &Path, version: &str, files: &[&str], pinned: bool) -> PathBuf {
        let dir = warm_dir(data, version);
        fs::create_dir_all(&dir).unwrap();
        let mut manifest = WarmManifest { version: version.into(), at: now_ms(), files: Default::default() };
        for name in files {
            fs::copy(data.join(name), dir.join(name)).unwrap();
            let stamp = FileStamp::of(&data.join(name)).unwrap();
            let entry = WarmEntry { len: stamp.len, header_100b_hex: header_100b_hex(&dir.join(name)).unwrap(), pinned, stamp: pinned.then_some(stamp) };
            manifest.files.insert((*name).to_owned(), entry);
        }
        write_warm_manifest(&dir, &manifest).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_clone_or_a_copy_is_a_file_of_its_own_never_a_link() {
        let dir = scratch("cow");
        let src = dir.join("record.db");
        fs::write(&src, bytes(300_000, 1)).unwrap();
        for allow in [true, false] {
            let dst = dir.join(format!("copy-{allow}.db"));
            let cloned = copy_file_with(&src, &dst, allow).unwrap();
            assert!(allow || !cloned, "no clone when they are not allowed");
            assert_ne!(ino(&src), ino(&dst), "never a hard link");
            assert_eq!(fs::read(&dst).unwrap(), bytes(300_000, 1));
            // A write to the live file in place never reaches the copy.
            {
                use std::os::unix::fs::FileExt;
                let live = fs::OpenOptions::new().write(true).open(&src).unwrap();
                live.write_all_at(b"changed", 10).unwrap();
            }
            assert_eq!(fs::read(&dst).unwrap(), bytes(300_000, 1), "allow_reflink={allow}");
            fs::write(&src, bytes(300_000, 1)).unwrap();
            // Copied again over itself: replaced whole.
            copy_file_with(&src, &dst, allow).unwrap();
            assert_eq!(fs::read(&dst).unwrap(), bytes(300_000, 1));
        }
        // Without support or allowance, a clone is an error and leaves no file.
        let probe = dir.join("probe.db");
        if reflink(&src, &probe).is_err() {
            assert!(!probe.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_restored_database_is_its_own_file_and_the_snapshot_stays_as_it_was() {
        let dir = scratch("cow-restore");
        fs::write(dir.join("record.db"), bytes(200_000, 2)).unwrap();
        let snap = snapshot(&dir, "0.2.0").unwrap();
        fs::write(dir.join("record.db"), "migrated").unwrap();
        restore(&dir, &snap, "0.2.0").unwrap();
        assert_ne!(ino(&dir.join("record.db")), ino(&snap.join("record.db")));
        {
            use std::os::unix::fs::FileExt;
            let live = fs::OpenOptions::new().write(true).open(dir.join("record.db")).unwrap();
            live.write_all_at(b"written after the rollback", 0).unwrap();
        }
        assert_eq!(fs::read(snap.join("record.db")).unwrap(), bytes(200_000, 2), "the snapshot is untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_no_clones_every_file_is_copied_and_said_so() {
        let dir = scratch("plain");
        fs::write(dir.join("record.db"), bytes(70_000, 3)).unwrap();
        fs::write(dir.join("record.db-wal"), "wal").unwrap();
        fs::write(dir.join("keys.key"), "key").unwrap();
        let made = snapshot_with(&dir, "v0.2.0", None, false).unwrap();
        assert_eq!(made.method, "copy");
        assert_eq!(made.copied_bytes, 70_000 + 3 + 3);
        assert_eq!(made.reused_bytes, 0);
        let listed: Value = serde_json::from_slice(&fs::read(made.dir.join("snapshot.json")).unwrap()).unwrap();
        assert_eq!(listed["method"], "copy");
        assert_eq!(listed["copied_bytes"], 70_006);
        assert_eq!(names_in(&made.dir), ["keys.key", "record.db", "record.db-wal", "snapshot.json"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_file_delta_writes_only_the_blocks_that_differ() {
        let dir = scratch("delta");
        let (src, dst) = (dir.join("src"), dir.join("dst"));
        let mut live = bytes(3 * DELTA_CHUNK + 1000, 4);
        fs::write(&dst, &live).unwrap();
        live[DELTA_CHUNK + 7] ^= 0xff;
        fs::write(&src, &live).unwrap();
        assert_eq!(sync_file_delta(&src, &dst).unwrap(), DELTA_CHUNK as u64);
        assert_eq!(fs::read(&dst).unwrap(), live);
        assert_eq!(sync_file_delta(&src, &dst).unwrap(), 0, "the same: nothing written");
        // Grown: the new tail is written. Shrunk: cut to length.
        live.extend_from_slice(&bytes(5000, 5));
        fs::write(&src, &live).unwrap();
        assert_eq!(sync_file_delta(&src, &dst).unwrap(), 1000 + 5000);
        assert_eq!(fs::read(&dst).unwrap(), live);
        live.truncate(DELTA_CHUNK / 2);
        fs::write(&src, &live).unwrap();
        assert_eq!(sync_file_delta(&src, &dst).unwrap(), 0);
        assert_eq!(fs::read(&dst).unwrap(), live);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A `dst` that is not a file of its own is refused with nothing read
    /// or written, and whatever it names is untouched; one not there is
    /// `NotFound`. `sync_file_delta` says the refusal as `InvalidInput`.
    #[test]
    fn a_delta_is_refused_into_a_link_a_second_name_a_folder_or_src_itself() {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let dir = scratch("delta-guard");
        let src = dir.join("src.db");
        let live = bytes(2 * DELTA_CHUNK + 10, 21);
        fs::write(&src, &live).unwrap();
        let victim = dir.join("victim.db");
        let theirs = bytes(2 * DELTA_CHUNK + 10, 22);
        let refused = |dst: &Path| {
            assert_eq!(try_sync_file_delta(&src, dst).unwrap(), None, "{}", dst.display());
            assert_eq!(sync_file_delta(&src, dst).unwrap_err().kind(), std::io::ErrorKind::InvalidInput, "{}", dst.display());
        };

        // A symbolic link to another file: never followed.
        fs::write(&victim, &theirs).unwrap();
        let link = dir.join("link.db");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        refused(&link);
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&victim).unwrap(), theirs, "the file the link names is untouched");

        // A second name of another file.
        let second = dir.join("second.db");
        fs::hard_link(&victim, &second).unwrap();
        assert_eq!(fs::metadata(&second).unwrap().nlink(), 2);
        refused(&second);
        assert_eq!(fs::read(&victim).unwrap(), theirs, "the other file is untouched");

        // A second name of `src` itself.
        let itself = dir.join("itself.db");
        fs::hard_link(&src, &itself).unwrap();
        refused(&itself);
        assert_eq!(fs::read(&src).unwrap(), live, "src is untouched");
        fs::remove_file(&itself).unwrap();

        // A folder.
        let folder = dir.join("folder.db");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("inside"), b"kept").unwrap();
        refused(&folder);
        assert_eq!(fs::read(folder.join("inside")).unwrap(), b"kept");

        // A fifo: opened without waiting on a writer, never read.
        let fifo = dir.join("fifo.db");
        let path = std::ffi::CString::new(fifo.as_os_str().to_str().unwrap()).unwrap();
        // SAFETY: a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        refused(&fifo);

        // A socket: its open fails (`ENXIO`, or `EOPNOTSUPP`), and it is
        // looked at by name: refused, never an error.
        let sock = dir.join("sock.db");
        let listener = socket_at(&sock);
        refused(&sock);
        assert!(open_own_file(&sock, false, |_| true).unwrap().is_none(), "read only too");
        assert!(fs::symlink_metadata(&sock).unwrap().file_type().is_socket(), "left as it was");
        drop(listener);

        // An open refused (`EACCES`) is looked at by name too: refused for
        // a second name, the error itself for a file of its own. Root
        // opens either, so only another user sees the refusal.
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            use std::os::unix::fs::PermissionsExt;
            let locked = dir.join("locked.db");
            fs::write(&locked, &theirs).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
            assert_eq!(try_sync_file_delta(&src, &locked).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied, "a file of its own: the error as it came");
            let locked_second = dir.join("locked-second.db");
            fs::hard_link(&locked, &locked_second).unwrap();
            refused(&locked_second);
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(fs::read(&locked).unwrap(), theirs, "untouched");
        }

        // Not there: `NotFound`, said as such, and nothing made.
        let gone = dir.join("gone.db");
        assert_eq!(try_sync_file_delta(&src, &gone).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(sync_file_delta(&src, &gone).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert!(fs::symlink_metadata(&gone).is_err());

        // A file of its own is patched.
        let own = dir.join("own.db");
        fs::write(&own, &theirs).unwrap();
        assert!(try_sync_file_delta(&src, &own).unwrap().is_some_and(|written| written > 0));
        assert_eq!(fs::read(&own).unwrap(), live);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A warm copy replaced by a link to another file, pinned or not: the
    /// file it names is never written, and the snapshot is a copy of its
    /// own.
    #[test]
    fn a_warm_copy_turned_into_a_link_is_never_patched_through() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("warm-symlink-other");
        let db = bytes(2 * DELTA_CHUNK + 50, 23);
        let other = bytes(2 * DELTA_CHUNK + 50, 24);
        fs::write(dir.join("record.db"), &db).unwrap();
        let victim = scratch("warm-symlink-victim").join("victim.db");
        fs::write(&victim, &other).unwrap();
        for pinned in [true, false] {
            let warm = warm_for(&dir, "0.2.0", &["record.db"], pinned);
            fs::remove_file(warm.join("record.db")).unwrap();
            std::os::unix::fs::symlink(&victim, warm.join("record.db")).unwrap();
            let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
            assert_eq!(made.method, "copy", "pinned={pinned}: {made:?}");
            assert_eq!(fs::read(&victim).unwrap(), other, "pinned={pinned}: the file the link named is untouched");
            let snap = made.dir.join("record.db");
            assert!(!fs::symlink_metadata(&snap).unwrap().file_type().is_symlink(), "pinned={pinned}");
            assert_eq!(fs::read(&snap).unwrap(), db, "pinned={pinned}");
            assert_eq!(fs::metadata(&snap).unwrap().nlink(), 1, "pinned={pinned}");
        }
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(victim.parent().unwrap());
    }

    #[cfg(unix)]
    fn warm_entry(warm: &Path, name: &str) -> WarmEntry {
        let manifest: WarmManifest = serde_json::from_slice(&fs::read(warm.join(WARM_MANIFEST)).unwrap()).unwrap();
        manifest.files[name].clone()
    }

    #[cfg(unix)]
    /// A pinned warm copy replaced by a link to a file of exactly its bytes
    /// (its length and header too), the live database unchanged: all but
    /// the descriptor's own look (`O_NOFOLLOW`) would take it whole. It is
    /// never taken; the snapshot is a copy of its own, and the file the
    /// link names is untouched.
    #[test]
    fn a_pinned_warm_copy_turned_into_a_link_to_the_very_same_bytes_is_never_taken() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("warm-symlink-same");
        let db = bytes(2 * DELTA_CHUNK + 77, 25);
        let live = dir.join("record.db");
        fs::write(&live, &db).unwrap();
        let victim = scratch("warm-symlink-same-victim").join("victim.db");
        fs::write(&victim, &db).unwrap();
        let victim_meta = fs::metadata(&victim).unwrap();
        let (victim_ino, victim_ctime) = (victim_meta.ino(), (victim_meta.ctime(), victim_meta.ctime_nsec()));
        let warm = warm_for(&dir, "0.2.0", &["record.db"], true);
        let at = warm.join("record.db");
        let entry = warm_entry(&warm, "record.db");
        let stamp = FileStamp::of(&live).unwrap();
        assert_eq!(entry.stamp.as_ref(), Some(&stamp));
        assert!(warm_copy_is_whole(&live, &at, &entry), "the copy as the hub left it is taken");
        fs::remove_file(&at).unwrap();
        std::os::unix::fs::symlink(&victim, &at).unwrap();
        // Followed, the link is the copy the manifest says, to the byte.
        assert_eq!(fs::metadata(&at).unwrap().len(), entry.len);
        assert_eq!(header_100b_hex(&at).unwrap(), entry.header_100b_hex);
        assert_eq!(fs::read(&at).unwrap(), db);
        assert_eq!(FileStamp::of(&live).unwrap(), stamp, "the live database is unchanged");
        assert!(!warm_copy_is_whole(&live, &at, &entry), "refused on the descriptor alone");
        let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
        assert_eq!(made.method, "copy", "{made:?}");
        let snap = made.dir.join("record.db");
        let meta = fs::symlink_metadata(&snap).unwrap();
        assert!(meta.file_type().is_file(), "a file, not a link");
        assert_eq!(meta.nlink(), 1, "a file of its own");
        assert_ne!(meta.ino(), victim_ino);
        assert_eq!(fs::read(&snap).unwrap(), db);
        assert_eq!(fs::read(&victim).unwrap(), db, "the file the link named is untouched");
        let victim_now = fs::metadata(&victim).unwrap();
        assert_eq!((victim_now.ino(), victim_now.nlink(), (victim_now.ctime(), victim_now.ctime_nsec())), (victim_ino, 1, victim_ctime));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(victim.parent().unwrap());
    }

    #[cfg(unix)]
    /// A Unix socket listening at `at`: bound at a short name right in the
    /// temp folder (macOS's `sun_path` holds 104 bytes, which a scratch
    /// path under a long `$TMPDIR` overflows), then renamed into place on
    /// the same file system. Every scratch folder is in the temp folder.
    fn socket_at(at: &Path) -> std::os::unix::net::UnixListener {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let short = std::env::temp_dir().join(format!("pw-{}-{n}.sock", std::process::id()));
        let _ = fs::remove_file(&short);
        let listener = std::os::unix::net::UnixListener::bind(&short).unwrap_or_else(|err| panic!("bind {}: {err}", short.display()));
        if let Err(err) = fs::rename(&short, at) {
            let _ = fs::remove_file(&short);
            panic!("rename {} to {}: {err}", short.display(), at.display());
        }
        listener
    }

    #[cfg(unix)]
    fn mkfifo_at(path: &Path) {
        let c = std::ffi::CString::new(path.as_os_str().to_str().unwrap()).unwrap();
        // SAFETY: a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo {}", path.display());
    }

    #[cfg(unix)]
    /// `f`, run on a thread of its own, must answer within ten seconds: a
    /// fifo waited on would hang the test run, not fail it. A panic in `f`
    /// is said as one, never taken for a wait.
    fn within_ten_seconds<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(answer) => answer,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("{what}: waited on (no answer within ten seconds)"),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => panic!("{what}: panicked on its thread (it answered nothing, but never hung)"),
        }
    }

    #[cfg(unix)]
    /// A warm copy replaced by a fifo (no writer) or a socket: opened only
    /// to read (`O_RDONLY | O_NOFOLLOW | O_NONBLOCK`, as a pinned copy is
    /// looked at), never waited on, never taken, and the snapshot is a
    /// copy of its own.
    #[test]
    fn a_warm_copy_turned_into_a_fifo_or_a_socket_is_never_waited_on_nor_taken() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("warm-fifo");
        let db = bytes(DELTA_CHUNK + 99, 26);
        let live = dir.join("record.db");
        fs::write(&live, &db).unwrap();
        // Opened only to read, with no writer: answered at once.
        let lone = dir.join("lone.fifo");
        mkfifo_at(&lone);
        let opened = within_ten_seconds("a lone fifo", move || open_own_file(&lone, false, |_| true).map(|f| f.is_some()));
        assert!(!opened.unwrap(), "a fifo is never a file of its own");
        for kind in ["fifo", "socket"] {
            let warm = warm_for(&dir, "0.2.0", &["record.db"], true);
            let at = warm.join("record.db");
            fs::remove_file(&at).unwrap();
            let listener = match kind {
                "fifo" => {
                    mkfifo_at(&at);
                    None
                }
                _ => Some(socket_at(&at)),
            };
            let entry = warm_entry(&warm, "record.db");
            let (l, a, e) = (live.clone(), at.clone(), entry.clone());
            assert!(!within_ten_seconds(kind, move || warm_copy_is_whole(&l, &a, &e)), "{kind}: never whole");
            let (d, w) = (dir.clone(), warm.clone());
            let made = within_ten_seconds(kind, move || snapshot_with(&d, "0.2.0", Some(&w), false)).unwrap();
            assert_eq!(made.method, "copy", "{kind}: {made:?}");
            let snap = made.dir.join("record.db");
            let meta = fs::symlink_metadata(&snap).unwrap();
            assert!(meta.file_type().is_file(), "{kind}: a regular file");
            assert_eq!(meta.nlink(), 1, "{kind}: a file of its own");
            assert_eq!(fs::read(&snap).unwrap(), db, "{kind}");
            drop(listener);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_copy_the_hub_pinned_is_taken_as_it_is_and_the_logs_are_copied() {
        let dir = scratch("warm-pinned");
        let db = bytes(2 * DELTA_CHUNK + 333, 6);
        fs::write(dir.join("record.db"), &db).unwrap();
        fs::write(dir.join("keys.db"), "keys").unwrap();
        let warm = warm_for(&dir, "0.2.0", &["record.db"], true);
        // Written after the pin: the log, never the database.
        fs::write(dir.join("record.db-wal"), "frames after the pin").unwrap();
        fs::write(dir.join("record.db-shm"), "shm").unwrap();
        let copy_ino = ino(&warm.join("record.db"));
        let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
        assert_eq!(made.method, "warm_pinned");
        assert_eq!(made.reused_bytes, db.len() as u64);
        assert_eq!(made.copied_bytes, ("frames after the pin".len() + 3 + 4) as u64);
        assert_eq!(ino(&made.dir.join("record.db")), copy_ino, "the warm copy itself, not rewritten");
        assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), db);
        assert_eq!(fs::read_to_string(made.dir.join("record.db-wal")).unwrap(), "frames after the pin");
        assert_eq!(names_in(&made.dir), ["keys.db", "record.db", "record.db-shm", "record.db-wal", "snapshot.json"]);
        assert!(!warm.exists(), "renamed into place");
        let listed: Value = serde_json::from_slice(&fs::read(made.dir.join("snapshot.json")).unwrap()).unwrap();
        assert_eq!(listed["method"], "warm_pinned");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_copy_that_moved_since_is_patched_block_by_block() {
        for pinned in [true, false] {
            let dir = scratch(&format!("warm-delta-{pinned}"));
            let mut db = bytes(4 * DELTA_CHUNK, 7);
            fs::write(dir.join("record.db"), &db).unwrap();
            let warm = warm_for(&dir, "0.2.0", &["record.db"], pinned);
            // A pin that did not hold (or none): the live file moved on.
            std::thread::sleep(Duration::from_millis(20));
            db[3 * DELTA_CHUNK + 1] ^= 0x55;
            {
                use std::os::unix::fs::FileExt;
                let live = fs::OpenOptions::new().write(true).open(dir.join("record.db")).unwrap();
                live.write_all_at(&db[3 * DELTA_CHUNK..3 * DELTA_CHUNK + 2], 3 * DELTA_CHUNK as u64).unwrap();
            }
            let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
            assert_eq!(made.method, "warm_delta", "pinned={pinned}");
            assert_eq!(made.copied_bytes, DELTA_CHUNK as u64);
            assert_eq!(made.reused_bytes, 3 * DELTA_CHUNK as u64);
            assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), db, "byte for byte the live one");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_warm_copy_whose_file_was_altered_after_the_hub_left_it_is_patched() {
        let dir = scratch("warm-tampered");
        let db = bytes(DELTA_CHUNK + 10, 8);
        fs::write(dir.join("record.db"), &db).unwrap();
        let warm = warm_for(&dir, "0.2.0", &["record.db"], true);
        fs::write(warm.join("record.db"), bytes(DELTA_CHUNK + 10, 9)).unwrap();
        let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
        assert_eq!(made.method, "warm_delta");
        assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_logs_and_other_files_in_a_warm_folder_never_go_back() {
        let dir = scratch("warm-stale");
        fs::write(dir.join("record.db"), bytes(1000, 10)).unwrap();
        let warm = warm_for(&dir, "0.2.0", &["record.db"], true);
        fs::write(warm.join("record.db-wal"), "a stale log").unwrap();
        fs::write(warm.join("record.db-journal"), "a stale journal").unwrap();
        fs::write(warm.join("notes.txt"), "?").unwrap();
        fs::create_dir_all(warm.join("sub")).unwrap();
        let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
        assert_eq!(names_in(&made.dir), ["record.db", "snapshot.json"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_snapshot_named_from_anywhere_else_or_for_another_version_is_passed_over() {
        let dir = scratch("warm-refused");
        fs::write(dir.join("record.db"), bytes(5000, 11)).unwrap();
        fs::create_dir_all(dir.join("backups")).unwrap();
        // Each made fresh, then named: none is used, none is touched.
        let outside = dir.join(".pre-0.2.0.warm");
        let elsewhere = scratch("warm-refused-elsewhere").join(".pre-0.2.0.warm");
        type Make<'a> = Box<dyn Fn() -> PathBuf + 'a>;
        let cases: Vec<(&str, Make<'_>)> = vec![
            ("outside backups", Box::new(|| {
                let w = warm_for(&dir, "0.2.0", &["record.db"], true);
                fs::rename(&w, &outside).unwrap();
                outside.clone()
            })),
            ("climbing out", Box::new(|| {
                let w = warm_for(&dir, "0.2.0", &["record.db"], true);
                fs::rename(&w, &outside).unwrap();
                dir.join("backups/../.pre-0.2.0.warm")
            })),
            ("another version", Box::new(|| warm_for(&dir, "0.3.0", &["record.db"], true))),
            ("a link to a folder elsewhere", Box::new(|| {
                let w = warm_for(&dir, "0.2.0", &["record.db"], true);
                fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
                fs::rename(&w, &elsewhere).unwrap();
                std::os::unix::fs::symlink(&elsewhere, &w).unwrap();
                w
            })),
            ("not a warm name", Box::new(|| {
                let w = warm_for(&dir, "0.2.0", &["record.db"], true);
                let other = dir.join("backups/failed-x-1");
                let _ = fs::remove_dir_all(&other);
                fs::rename(&w, &other).unwrap();
                other
            })),
            ("no warm.json", Box::new(|| {
                let w = warm_for(&dir, "0.2.0", &["record.db"], true);
                fs::remove_file(w.join(WARM_MANIFEST)).unwrap();
                w
            })),
        ];
        for (what, make) in cases {
            let named = make();
            let before: Vec<String> = if named.exists() { names_in(&named) } else { Vec::new() };
            let made = snapshot_with(&dir, "0.2.0", Some(&named), false).unwrap();
            assert_eq!(made.method, "copy", "{what}");
            assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), bytes(5000, 11), "{what}");
            if !before.is_empty() {
                assert_eq!(names_in(&named), before, "{what}: left as it was");
            }
            for leftover in [outside.clone(), warm_dir(&dir, "0.2.0"), warm_dir(&dir, "0.3.0"), elsewhere.clone()] {
                let _ = remove_any(&leftover);
            }
            let _ = fs::remove_dir_all(dir.join("backups/failed-x-1"));
        }
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(elsewhere.parent().unwrap());
    }

    #[test]
    fn a_snapshot_of_a_version_made_before_puts_the_old_one_aside_and_deletes_it() {
        let dir = scratch("again");
        fs::write(dir.join("record.db"), "v1").unwrap();
        snapshot(&dir, "0.2.0").unwrap();
        fs::write(dir.join("record.db"), "v2").unwrap();
        let made = snapshot(&dir, "0.2.0").unwrap();
        assert_eq!(fs::read_to_string(made.join("record.db")).unwrap(), "v2");
        assert_eq!(names_in(&dir.join("backups")), ["pre-0.2.0"], "nothing left aside");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_prune_in_the_background_deletes_what_was_put_aside_and_stale_warm_folders() {
        let dir = scratch("prune-bg");
        fs::write(dir.join("record.db"), "v1").unwrap();
        for (name, at) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
            let snap = dir.join("backups").join(format!("pre-{name}"));
            fs::create_dir_all(&snap).unwrap();
            fs::write(snap.join("snapshot.json"), json!({ "files": [], "at": at }).to_string()).unwrap();
        }
        fs::create_dir_all(dir.join("backups/.trash-pre-x-1")).unwrap();
        fs::write(dir.join("backups/.trash-pre-x-1/record.db"), "old").unwrap();
        fs::create_dir_all(dir.join("backups/.pre-0.1.0.warm")).unwrap();
        // One being made now is never taken for one cut off.
        let building = dir.join("backups/pre-z");
        fs::create_dir_all(&building).unwrap();
        let held = Building::enter(&building);
        std::thread::sleep(Duration::from_millis(30));
        prune_in_background(&dir, &dir.join("backups/pre-d")).join().unwrap();
        assert_eq!(names_in(&dir.join("backups")), ["pre-b", "pre-c", "pre-d", "pre-z"]);
        drop(held);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_warm_folders_are_cleaned_and_snapshots_are_left() {
        let dir = scratch("warm-clean");
        fs::write(dir.join("record.db"), "v1").unwrap();
        let snap = snapshot(&dir, "0.1.0").unwrap();
        let warm = warm_for(&dir, "0.2.0", &["record.db"], false);
        fs::create_dir_all(dir.join("backups/.trash-pre-0.0.9-5")).unwrap();
        clean_all_warm(&dir);
        assert!(!warm.exists());
        assert_eq!(names_in(&dir.join("backups")), [".trash-pre-0.0.9-5", "pre-0.1.0"], "what the watchdog put aside is its own");
        assert!(snap.join("record.db").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A warm-named folder that holds `data`, or is `data` itself (as a
    /// mount over the warm name makes it; here `backups` is a link to the
    /// folder the warm folder is in, so no mount is needed): left as it is
    /// by both sweeps, never renamed aside nor deleted through. A link named
    /// so goes, not what it names; a stale warm folder of its own still goes.
    #[test]
    fn stale_warm_sweeps_never_delete_through_a_folder_holding_data() {
        for (n, under) in [&["data"][..], &[][..]].into_iter().enumerate() {
            let root = scratch(&format!("warm-holds-data-{n}"));
            let outer = root.join("outer");
            let data = under.iter().fold(outer.join(".pre-0.2.0.warm"), |at, part| at.join(part));
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("record.db"), "live").unwrap();
            std::os::unix::fs::symlink(&outer, data.join("backups")).unwrap();
            let plain = outer.join(".pre-0.1.0.warm");
            fs::create_dir_all(&plain).unwrap();
            fs::write(plain.join("record.db"), "copy").unwrap();
            let elsewhere = root.join("elsewhere");
            fs::create_dir_all(&elsewhere).unwrap();
            fs::write(elsewhere.join("keep"), "kept").unwrap();
            std::os::unix::fs::symlink(&elsewhere, outer.join(".pre-0.4.0.warm")).unwrap();

            clean_all_warm(&data);
            assert_eq!(fs::read_to_string(data.join("record.db")).unwrap(), "live", "the live database is untouched ({n})");
            assert_eq!(names_in(&outer), [".pre-0.2.0.warm"], "only the folder holding data is left, under its own name ({n})");
            assert_eq!(fs::read_to_string(elsewhere.join("keep")).unwrap(), "kept", "a link goes, not what it names");

            // The prune's sweep of stale warm folders passes it by too.
            fs::create_dir_all(&plain).unwrap();
            std::thread::sleep(Duration::from_millis(30));
            prune_in_background(&data, &data.join("backups/pre-none")).join().unwrap();
            assert_eq!(fs::read_to_string(data.join("record.db")).unwrap(), "live", "({n})");
            assert_eq!(names_in(&outer), [".pre-0.2.0.warm"], "({n})");
            let _ = fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// A warm folder that cannot be renamed aside (`EBUSY`, as a mount
    /// point on the same disk answers) is left where it is with all it
    /// holds, never deleted in place; a mount point is refused before any
    /// rename is tried.
    #[test]
    fn a_folder_that_cannot_be_put_aside_is_left_whole() {
        let data = scratch("warm-busy");
        let warm = data.join("backups/.pre-0.2.0.warm");
        fs::create_dir_all(warm.join("inner")).unwrap();
        fs::write(warm.join("inner/record.db"), "mounted").unwrap();
        let err = put_aside(&warm, &[&data], |_, _| Err(std::io::Error::from_raw_os_error(libc::EBUSY))).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ResourceBusy, "{err}");
        assert!(err.to_string().contains("left as it is"), "{err}");
        assert_eq!(fs::read_to_string(warm.join("inner/record.db")).unwrap(), "mounted");
        assert_eq!(names_in(&data.join("backups")), [".pre-0.2.0.warm"], "nothing put aside");
        // Without a mount to make, one the system has: told by its device.
        use std::os::unix::fs::MetadataExt;
        let root_dev = fs::metadata("/").unwrap().dev();
        if let Some(mount) = ["/proc", "/dev", "/sys"].into_iter().map(Path::new).find(|p| fs::metadata(p).is_ok_and(|m| m.dev() != root_dev)) {
            assert_eq!(kept_folder(mount, &[]).as_deref(), Some("a mount point"), "{}", mount.display());
            let err = put_aside(mount, &[], |_, _| panic!("a mount point is never renamed")).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
        }
        assert_eq!(kept_folder(&warm, &[&data]), None, "a warm folder of its own may go");
        assert!(kept_folder(&data.join("backups"), &[&data.join("backups/.pre-0.2.0.warm/inner")]).is_some(), "one holding a live folder");
        remove_folder_aside(&warm, &[&data]).unwrap();
        assert!(names_in(&data.join("backups")).is_empty(), "put aside, then deleted");
        let _ = fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    /// What was put aside before (`.trash-*`) is renamed aside again before
    /// it is deleted, so a mount point on the same disk named so (`EBUSY`)
    /// is left whole, never deleted through; one gone meanwhile (another
    /// sweep took it) is nothing left to do, never an error.
    #[test]
    fn a_trash_folder_is_renamed_aside_again_and_left_whole_when_it_cannot_be() {
        let data = scratch("trash-again");
        let trash = data.join("backups/.trash-pre-0.1.0-5");
        fs::create_dir_all(trash.join("inner")).unwrap();
        fs::write(trash.join("inner/record.db"), "mounted").unwrap();
        let mut tried = None;
        let err = put_aside(&trash, &[&data], |from, to| {
            tried = Some((from.to_path_buf(), to.to_path_buf()));
            Err(std::io::Error::from_raw_os_error(libc::EBUSY))
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ResourceBusy, "{err}");
        let (from, to) = tried.expect("renamed aside again, never deleted where it is");
        assert_eq!(from, trash);
        let to = to.file_name().unwrap().to_string_lossy().into_owned();
        assert!(to.starts_with(".trash-") && !to.starts_with(".trash-.trash-") && !to.contains("pre-0.1.0"), "a fresh name, never nested: {to}");
        assert_eq!(fs::read_to_string(trash.join("inner/record.db")).unwrap(), "mounted");
        assert_eq!(names_in(&data.join("backups")), [".trash-pre-0.1.0-5"]);

        // Gone under the rename (another sweep's): nothing left to do.
        assert!(put_aside(&trash, &[&data], |_, _| Err(std::io::Error::from(std::io::ErrorKind::NotFound))).unwrap().is_none());
        // And gone before it: the same.
        assert!(put_aside(&data.join("backups/.trash-gone"), &[&data], |_, _| panic!("nothing to rename")).unwrap().is_none());

        remove_folder_aside(&trash, &[&data]).unwrap();
        assert!(names_in(&data.join("backups")).is_empty(), "put aside again, then deleted");
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_reflink_probe_leaves_nothing_behind() {
        let dir = scratch("probe");
        fs::create_dir_all(dir.join("backups")).unwrap();
        let _ = reflink_supported(&dir);
        assert_eq!(names_in(&dir), ["backups"]);
        assert!(names_in(&dir.join("backups")).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_hub_is_told_of_the_warm_snapshot_only_by_its_own_name() {
        assert!(!features_include_warm_snapshot(None));
        assert!(!features_include_warm_snapshot(Some("")));
        assert!(!features_include_warm_snapshot(Some("warm_snapshots")));
        assert!(!features_include_warm_snapshot(Some("other")));
        assert!(features_include_warm_snapshot(Some("warm_snapshot")));
        assert!(features_include_warm_snapshot(Some("other, warm_snapshot,more")));
        let said = FEATURES.join(",");
        assert!(features_include_warm_snapshot(Some(&said)) && features_include(Some(&said), FEATURE_NODE_APP), "what it says of itself: {said}");
        assert!(!features_include(Some("warm_snapshot"), FEATURE_NODE_APP));
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_link_to_the_live_database_in_a_warm_folder_is_never_reused() {
        let dir = scratch("warm-hardlink");
        let db = bytes(DELTA_CHUNK + 50, 12);
        fs::write(dir.join("record.db"), &db).unwrap();
        let warm = warm_for(&dir, "0.2.0", &["record.db"], true);
        fs::remove_file(warm.join("record.db")).unwrap();
        fs::hard_link(dir.join("record.db"), warm.join("record.db")).unwrap();
        let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
        assert_eq!(made.method, "copy", "{made:?}");
        assert_ne!(ino(&made.dir.join("record.db")), ino(&dir.join("record.db")), "a file of its own");
        {
            use std::os::unix::fs::FileExt;
            let live = fs::OpenOptions::new().write(true).open(dir.join("record.db")).unwrap();
            live.write_all_at(b"written by the new hub", 0).unwrap();
        }
        assert_eq!(fs::read(made.dir.join("record.db")).unwrap(), db, "the snapshot is untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_copy_hard_linked_to_another_live_database_is_never_patched_through() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("warm-hardlink-other");
        let db = bytes(2 * DELTA_CHUNK + 50, 13);
        // Another of the hub's databases, the same length (so it passes
        // for the warm copy but for its bytes).
        let other = bytes(2 * DELTA_CHUNK + 50, 14);
        fs::write(dir.join("record.db"), &db).unwrap();
        fs::write(dir.join("transcripts.db"), &other).unwrap();
        for pinned in [true, false] {
            let warm = warm_for(&dir, "0.2.0", &["record.db"], pinned);
            fs::remove_file(warm.join("record.db")).unwrap();
            fs::hard_link(dir.join("transcripts.db"), warm.join("record.db")).unwrap();
            let made = snapshot_with(&dir, "0.2.0", Some(&warm), false).unwrap();
            assert_eq!(made.method, "copy", "pinned={pinned}: {made:?}");
            assert_eq!(fs::read(dir.join("transcripts.db")).unwrap(), other, "pinned={pinned}: the other database is untouched");
            assert_eq!(fs::read(dir.join("record.db")).unwrap(), db);
            let snap = made.dir.join("record.db");
            assert_eq!(fs::read(&snap).unwrap(), db, "pinned={pinned}: the snapshot holds record.db's bytes");
            assert_eq!(fs::read(made.dir.join("transcripts.db")).unwrap(), other);
            let ours = fs::metadata(&snap).unwrap();
            assert_ne!(ino(&snap), ino(&dir.join("record.db")), "pinned={pinned}");
            assert_ne!(ino(&snap), ino(&dir.join("transcripts.db")), "pinned={pinned}");
            assert_eq!(ours.nlink(), 1, "pinned={pinned}: a file of its own");
            assert_eq!(fs::metadata(dir.join("transcripts.db")).unwrap().nlink(), 1, "the second name is gone with the warm folder");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_cut_off_halfway_leaves_no_folder_behind() {
        // A copy failing on its second file (the disk filling up, say):
        // injected, so it fails as root too, where `chmod` stops nothing.
        let calls = std::cell::Cell::new(0u32);
        let failing = |src: &Path, dst: &Path, allow: bool| -> std::io::Result<bool> {
            calls.set(calls.get() + 1);
            if calls.get() >= 2 {
                return Err(std::io::Error::other("no space left (injected)"));
            }
            copy_file_with(src, dst, allow)
        };
        for warm in [false, true] {
            calls.set(0);
            let dir = scratch(&format!("cut-off-{warm}"));
            fs::write(dir.join("keys.db"), "keys").unwrap();
            fs::write(dir.join("record.db"), bytes(DELTA_CHUNK + 7, 15)).unwrap();
            fs::write(dir.join("record.db-wal"), "wal").unwrap();
            let warm_path = warm.then(|| warm_for(&dir, "0.2.0", &["record.db"], true));
            let err = snapshot_using(&dir, "0.2.0", warm_path.as_deref(), false, &failing, &|_| None).unwrap_err();
            assert_eq!(err.to_string(), "no space left (injected)", "warm={warm}: the error that cut it off, as it was");
            assert!(calls.get() >= 2, "warm={warm}: cut off in the middle, not before");
            let backups = dir.join("backups");
            assert!(fs::symlink_metadata(backups.join("pre-0.2.0")).is_err(), "warm={warm}: no pre-0.2.0 left");
            let left: Vec<String> = names_in(&backups).into_iter().filter(|n| n.starts_with(".trash-pre-0.2.0-")).collect();
            assert!(left.is_empty(), "warm={warm}: nothing put aside left over: {left:?}");
            if let Some(path) = &warm_path {
                assert!(fs::symlink_metadata(path).is_err(), "the warm folder went into it, and with it");
            }
            assert!(BUILDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().all(|d| !d.starts_with(&dir)), "warm={warm}: no longer being made");
            // A snapshot after it is made whole.
            let made = snapshot_with(&dir, "0.2.0", None, false).unwrap();
            assert_eq!(names_in(&made.dir), ["keys.db", "record.db", "record.db-wal", "snapshot.json"]);
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_hub_saying_updating_is_timed_from_the_first_time() {
        let mut said = Said::default();
        let t0 = Instant::now();
        said.hear(&json!({ "phase": "healthy" }), t0);
        assert_eq!(said.updating_since, None);
        said.hear(&json!({ "phase": "updating", "to": "0.2.0" }), t0 + Duration::from_millis(5));
        said.hear(&json!({ "phase": "updating", "kind": "beat" }), t0 + Duration::from_millis(50));
        assert_eq!(said.updating_since, Some(t0 + Duration::from_millis(5)));
    }

    // Portable: these run on Unix and on Windows alike.

    #[test]
    fn a_second_watchdog_for_the_same_folder_is_refused_by_its_lock() {
        let data = scratch("try-lock");
        let held = lock(&data).unwrap();
        let err = lock(&data).unwrap_err();
        assert!(err.to_string().contains("another pill-watchdog runs for"), "{err}");
        drop(held);
        drop(lock(&data).expect("free once the first is gone"));
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn offset_reads_and_writes_patch_only_what_differs() {
        let dir = scratch("offsets");
        let (src, dst) = (dir.join("src.db"), dir.join("dst.db"));
        let mut want = vec![7u8; DELTA_CHUNK * 2 + 10];
        want[DELTA_CHUNK + 3] = 9;
        fs::write(&src, &want).unwrap();
        let mut have = want.clone();
        have[DELTA_CHUNK + 3] = 1;
        have.truncate(DELTA_CHUNK * 2);
        fs::write(&dst, &have).unwrap();
        let written = sync_file_delta(&src, &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), want);
        assert_eq!(written, (DELTA_CHUNK + 10) as u64, "the one block that differs, and the tail");
        let file = fs::File::open(&dst).unwrap();
        let mut head = [0u8; 4];
        assert_eq!(read_full_at(&file, &mut head, (DELTA_CHUNK + 2) as u64).unwrap(), 4);
        assert_eq!(head, [7, 9, 7, 7]);
        assert_eq!(header_100b_hex_of_file(&file).unwrap(), "07".repeat(100));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_of_its_own_is_told_by_its_identity() {
        let dir = scratch("identity");
        let (a, b) = (dir.join("a"), dir.join("b"));
        fs::write(&a, b"one").unwrap();
        fs::write(&b, b"two!").unwrap();
        let (one, two) = (info_of_path(&a, true).unwrap(), info_of_path(&b, true).unwrap());
        assert!(one.is_file && one.nlink == 1 && one.len == 3);
        assert!(!same_file(&one, &two), "two files are two");
        let opened = info_of_file(&fs::File::open(&a).unwrap()).unwrap();
        assert!(same_file(&one, &opened), "by name and by handle, one file");
        assert!(!info_of_path(&dir, false).unwrap().is_file, "a folder is no file of its own");
        // Opened without following, a file of its own; a folder never.
        assert!(open_own_file(&a, true, |_| true).unwrap().is_some());
        assert!(open_own_file(&dir, false, |_| true).unwrap().is_none());
        assert_eq!(open_own_file(&dir.join("absent"), false, |_| true).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        // A program read again is the same; one written anew is not.
        let id = program_id(&a).unwrap();
        assert_eq!(program_id(&a), Some(id.clone()));
        fs::remove_file(&a).unwrap();
        fs::write(&a, b"one, again").unwrap();
        assert_ne!(program_id(&a), Some(id));
        assert_eq!(FileStamp::of(&b).unwrap().len, 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_hubs_program_has_its_suffix() {
        assert_eq!(hub_file_name(), format!("pill-hub{}", std::env::consts::EXE_SUFFIX));
        assert!(cross_device(&std::io::Error::from_raw_os_error(if cfg!(windows) { 17 } else { 18 })), "EXDEV is 18 on Linux and macOS");
    }

    #[test]
    fn a_gateway_is_told_by_the_setup_its_command_names() {
        let setup = r"C:\Users\me\.pill\gateway.json";
        assert!(command_names(&format!(r"C:\Pill\pill-gateway.exe run --setup {setup}"), setup));
        assert!(command_names(&format!(r"pill-gateway.exe --setup {}", setup.to_uppercase()), setup), "Windows' paths in any case");
        assert!(!command_names(r"C:\Pill\pill-gateway.exe run --setup C:\Users\other\.pill\gateway.json", setup), "another hub's gateway");
        assert!(!command_names("notepad.exe", setup), "a process given the id since");
        assert!(!command_names("anything", ""), "no setup names nothing");
    }

    #[test]
    fn a_process_that_is_not_the_gateway_is_left_alone() {
        let data = scratch("not-the-gateway");
        // The pid file names this very test process: no gateway, and never
        // to be killed. The hub's `gateway stop` cannot even start.
        fs::write(data.join(GATEWAY_PID_FILE), std::process::id().to_string()).unwrap();
        fs::write(data.join(GATEWAY_SETUP_FILE), "{}").unwrap();
        assert!(!is_gateway(std::process::id() as i32, &data.join(GATEWAY_SETUP_FILE)));
        assert!(!is_gateway(0, &data.join(GATEWAY_SETUP_FILE)) && !is_gateway(-1, &data.join(GATEWAY_SETUP_FILE)));
        stop_gateway_at(&data.join("no-such-hub"), &data);
        assert!(data.join(GATEWAY_PID_FILE).exists(), "its files are kept: they name no gateway that was stopped");
        let _ = fs::remove_dir_all(&data);
    }
}

