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
//!   before it is healthy, or fails `/healthz` at the end of its probation.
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
//!   the hub reads them), and starts the new hub on probation. If it does
//!   not come up, the old binaries and the copied databases are put back
//!   (the failed run's databases kept in `<data>/backups/failed-…`) and the
//!   old hub started again; a stop half way through that is rolled back
//!   again at the next start (`pending.json` says `rolling_back` before
//!   anything moves), never taken for the new hub still on probation.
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
//!   has been healthy for the probation and `/healthz` says so. If the
//!   gateway has nothing to replace (`none`, `ready`, or a hub that does
//!   not say), the update is through, as before. If it has, `pending.json`
//!   moves to `stage` `gateway` (the hub's sign to replace it, the update
//!   still able to be rolled back), and the update is through only once
//!   the new gateway says hello on the hub's link (`ready`) and stays so
//!   for `PILL_WATCHDOG_GATEWAY_SETTLE_MS` (3 s). A hub that stops being
//!   healthy (a SIGHUP sent to it straight drains it) is not judged: it
//!   exits 75 for a reload as in the hub's stage. It is rolled
//!   back, binaries and databases, when the hub says the new gateway is in
//!   trouble (`degraded`), the hub stops or `/healthz` fails, or the old
//!   gateway takes longer than `PILL_WATCHDOG_GATEWAY_DRAIN_MS` (190 s) to
//!   make way or the new one longer than `PILL_WATCHDOG_GATEWAY_START_MS`
//!   (60 s) to say hello; a new gateway already started is stopped then,
//!   so the old hub starts its own old one, and one that takes no SIGTERM
//!   is killed. Every start on probation (after a reload, or a watchdog
//!   started again) begins with the hub's stage again, `pending.json`
//!   keeping that the gateway's was entered (`gateway_entered`): the hub
//!   then watches a gateway it finds on the new program, or starts fresh,
//!   until it says hello, and a rollback stops it.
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
//!   `pill-hub` is still on disk holds too, until a reload. Only the
//!   newest 3 `backups/pre-*` are kept. A SIGHUP the watchdog was started
//!   ignoring (`nohup`) stays ignored.
//! - It holds `<data>/watchdog.lock` while it runs, so a second one for the
//!   same folder refuses to start, and says where it is in
//!   `<data>/watchdog.json`.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
#[cfg(unix)]
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

#[cfg(windows)]
mod windows;
mod private;

pub use private::{make_dir as make_private_dir, refresh_key_backups, KEYS_DB};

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
/// one a probation names.
pub const KEEP_SNAPSHOTS: usize = 3;
/// How many `backups/failed-*` folders are kept (what a failed run left,
/// put aside by a rollback): the newest, and always one a rollback under
/// way names.
pub const KEEP_FAILED: usize = 3;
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
/// How often the gateway's stage asks `/healthz`.
const GATEWAY_POLL: Duration = Duration::from_millis(250);
/// `/healthz` not answering this many times in a row during the gateway's
/// stage fails it: one a busy box drops is not.
const GATEWAY_UNANSWERED: u32 = 3;

/// The programs a swap puts in the install folder. Anything else in a
/// release's folder (`LICENSE`, `README.md`) is left out.
pub const BINARIES: &[&str] = &["pill", "pill-hub", "pill-node", "pill-gateway", "pill-watchdog", "pill-shim", "pill-sendblue", "pill-linq", "pill-zoho-cliq", "pill-dropbox-sign", "pill-quickbooks", "pill-printenv", "pill-photon", "pill-whatsapp", "pill-telegram", "pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph"];
/// The folders a release carries beside its programs. The app and the
/// plugins go where `PILL_HUB_APP` and `PILL_HUB_PLUGINS` say, when set
/// ([`OVERRIDES`]), else where the hub would look for them first
/// ([`default_place`]); else to `../share/pill/`, where `install.sh` puts
/// them. `cua` is Cua Driver (`cua-driver`, `cua-cursor-theme`, its licence
/// and notices), bundled for computer use: a folder of Pill's own, swapped
/// and rolled back whole with the rest, never a program on `PATH` beside a
/// person's own `cua-driver`.
pub const SHARED: &[&str] = &["app", "harnesses", "plugins", "cua"];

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
    /// The gateway's stage was entered, in this run of the hub or one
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

/// The `last.json` a rollback ends with, for `marked` (its
/// [`rollback_marker`]): rolled back, why, what went wrong (`problems`),
/// its name (`rollback_id`), and where the failed run's databases are:
/// `kept_folders`, each folder of the marker that was made, oldest first,
/// and `kept`, the first of them (where the move began).
pub fn rollback_last(marked: &Pending, why: &str, problems: &[String], at: i64) -> Value {
    let kept: Vec<&PathBuf> = marked.kept.iter().filter(|dir| dir.is_dir()).collect();
    json!({ "result": "rolled_back", "from": marked.from, "to": marked.to, "reason": why, "problems": problems, "kept": kept.first(), "kept_folders": kept, "rollback_id": marked.rollback_id, "at": at })
}

/// Where a restore of the databases is said to the hub
/// (`<data>/upgrade/restored.json`, [`restored_marker`]): the hub reads it
/// as it starts and names it in node welcomes while it is recent (within
/// `HUB_RESTORE_RECENT_MS`, a day), so a node that finds
/// the hub holds less of a thread than it acknowledged knows whether a
/// restore is why. Only a restore writes it, and the next overwrites it:
/// never a database file, so no restore puts an older one back.
pub fn restored_path(data: &Path) -> PathBuf {
    upgrade_dir(data).join("restored.json")
}

/// What [`restored_path`] says of `marked`'s restore (its
/// [`rollback_marker`]), done at `at`: its name (`rollback_id`), the two
/// versions, when (`at`), and when the copy put back was made (`copy_at`,
/// the swap's `pending.at`: the snapshot is made just before it).
pub fn restored_marker(marked: &Pending, at: i64) -> Value {
    json!({ "rollback_id": marked.rollback_id, "from": marked.from, "to": marked.to, "at": at, "copy_at": marked.at })
}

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
}

/// What [`restored_marker`] wrote, read back: None for one that names no
/// rollback.
pub fn parse_restored(said: &Value) -> Option<Restored> {
    let rollback_id = said["rollback_id"].as_str().map(str::trim).filter(|id| !id.is_empty())?.to_owned();
    Some(Restored { rollback_id, at: said["at"].as_i64().unwrap_or(0), copy_at: said["copy_at"].as_i64().unwrap_or(0) })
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
        GatewayProbe { since: now, starting: (said == GatewayUpgrade::Starting).then_some(now), ready_since: None, last: said, next: now + GATEWAY_POLL, unanswered: 0 }
    }

    /// Takes what `/healthz` said (none: it did not answer) at `now`:
    /// `Some(Ok)` when the gateway is through (`ready` for the whole
    /// settle), `Some(Err)` with why when the stage failed, None while it
    /// goes on.
    pub fn hear(&mut self, health: Option<Value>, now: Instant, budgets: GatewayBudgets) -> Option<Result<(), String>> {
        let GatewayBudgets { drain, start, settle } = budgets;
        match health {
            None => {
                self.unanswered += 1;
                if self.unanswered >= GATEWAY_UNANSWERED {
                    return Some(Err(format!("nothing {} times in a row while the gateway was {}", self.unanswered, self.last.word())));
                }
            }
            Some(h) if h["status"] != 200 || h["ok"] != true => return Some(Err(format!("{h} while the gateway was {}", self.last.word()))),
            Some(h) => {
                self.unanswered = 0;
                self.last = GatewayUpgrade::of(&h);
                match self.last {
                    GatewayUpgrade::Settled => {
                        let since = *self.ready_since.get_or_insert(now);
                        if now.saturating_duration_since(since) >= settle {
                            return Some(Ok(()));
                        }
                        // Ready, not yet for long enough: no budget runs out
                        // while it is.
                        return None;
                    }
                    GatewayUpgrade::Degraded => return Some(Err(degraded_said())),
                    GatewayUpgrade::Starting => {
                        // Ready, then started again: it fell over.
                        self.ready_since = None;
                        self.starting.get_or_insert(now);
                    }
                    GatewayUpgrade::Waiting | GatewayUpgrade::Draining => self.ready_since = None,
                }
            }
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
    std::thread::spawn(move || loop {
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
    prune_snapshots(data, &made.dir, SystemTime::now());
    Ok(made.dir)
}

/// What a snapshot made, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotReport {
    /// `<data>/backups/pre-<version>`.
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
/// [`prune_in_background`] does once `pending.json` protects this one.
pub fn snapshot_for_swap(data: &Path, version: &str, warm: Option<&Path>) -> std::io::Result<SnapshotReport> {
    snapshot_with(data, version, warm, reflink_allowed())
}

/// [`snapshot_for_swap`], with copy-on-write clones tried only if
/// `allow_reflink`.
pub fn snapshot_with(data: &Path, version: &str, warm: Option<&Path>, allow_reflink: bool) -> std::io::Result<SnapshotReport> {
    snapshot_using(data, version, warm, allow_reflink, &copy_file_with)
}

/// [`snapshot_with`], each database not taken from the warm copy copied
/// with `copy` ([`copy_file_with`] but in tests, which make it fail).
fn snapshot_using(data: &Path, version: &str, warm: Option<&Path>, allow_reflink: bool, copy: &dyn Fn(&Path, &Path, bool) -> std::io::Result<bool>) -> std::io::Result<SnapshotReport> {
    let version = version.trim_start_matches('v');
    let backups = data.join("backups");
    private::make_dir(&backups)?;
    let dir = backups.join(format!("pre-{version}"));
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
    if fs::symlink_metadata(&dir).is_ok() && fs::rename(&dir, trash_path(&backups, &format!("pre-{version}"))).is_err() {
        remove_any(&dir)?;
    }
    match build_snapshot(data, &dir, warm, allow_reflink, copy) {
        Ok(made) => Ok(made),
        Err(err) => {
            // A folder cut off halfway is never left to be taken for a
            // snapshot, nor for the warm copy it may have been: it goes
            // while `_building` still keeps a prune off it.
            discard_partial(&backups, &dir, &format!("pre-{version}"));
            Err(err)
        }
    }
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

/// One prune at a time: a background one and [`snapshot`]'s never race.
static PRUNING: Mutex<()> = Mutex::new(());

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
    let (data, kept, started) = (data.to_path_buf(), kept.to_path_buf(), SystemTime::now());
    std::thread::spawn(move || prune_snapshots(&data, &kept, started))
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
/// `.trash-<name>-<ms>`, with `-2`, `-3`, … when taken.
fn trash_path(backups: &Path, name: &str) -> PathBuf {
    let base = format!(".trash-{name}-{}", now_ms());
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

/// Deletes the `backups/pre-*` snapshots beyond the newest
/// [`KEEP_SNAPSHOTS`] (by the `at` of their `snapshot.json`; one without it
/// was cut off before it was whole, and counts as the oldest), never `kept`
/// (the one just made), the one `upgrade/pending.json` names, nor one being
/// made now. Every reload into a new build makes one. Each goes aside in
/// one rename first (`.trash-*`), so one cut short is never taken for a
/// snapshot. The `.trash-*` left by any before go too, and the hub's warm
/// snapshots (`.pre-*.warm`) older than `started`: a swap made since has
/// renamed its own into place. Each is deleted as [`remove_folder_aside`]
/// says: a mount point, or a folder holding `data`, is left as it is.
fn prune_snapshots(data: &Path, kept: &Path, started: SystemTime) {
    let _one = PRUNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let backups = data.join("backups");
    let named = |path: &Path| path.file_name().map(|n| n.to_owned());
    let pending_json: Value = fs::read(upgrade_dir(data).join("pending.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let pending: Option<PathBuf> = pending_json["snapshot"].as_str().map(PathBuf::from);
    let protected = |dir: &Path| named(dir) == named(kept) || pending.as_deref().is_some_and(|p| named(p) == named(dir));
    let mut all: Vec<(i64, PathBuf)> = fs::read_dir(&backups)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("pre-")))
        .map(|dir| {
            let at = fs::read(dir.join("snapshot.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|v| v["at"].as_i64())
                .unwrap_or(0);
            (at, dir)
        })
        .collect();
    // Newest first; the protected ones count toward what is kept.
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut room = KEEP_SNAPSHOTS.saturating_sub(all.iter().filter(|(_, d)| protected(d)).count());
    for (_, dir) in all {
        if protected(&dir) {
            continue;
        }
        if room > 0 {
            room -= 1;
            continue;
        }
        let aside = {
            let building = BUILDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if building.iter().any(|b| named(b) == named(&dir)) {
                continue;
            }
            let trash = trash_path(&backups, &dir.file_name().unwrap_or_default().to_string_lossy());
            fs::rename(&dir, &trash).map(|()| trash)
        };
        match aside.and_then(|trash| delete_aside(&trash, &[data])) {
            Ok(()) => eprintln!("pill-watchdog: deleted the old snapshot {}", dir.display()),
            Err(err) => eprintln!("pill-watchdog: the old snapshot {}: {err}", dir.display()),
        }
    }
    // What failed runs left, the newest [`KEEP_FAILED`] of them, and any a
    // rollback under way has put aside.
    let rolling: Vec<PathBuf> = pending_json["kept"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(PathBuf::from)).collect();
    let mut left: Vec<(i64, PathBuf)> = fs::read_dir(&backups)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|e| Some((failed_at(e.file_name().to_str()?)?, e.path())))
        .collect();
    left.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (_, dir) in left.into_iter().skip(KEEP_FAILED).filter(|(_, dir)| !rolling.iter().any(|kept| named(kept) == named(dir))) {
        match remove_folder_aside(&dir, &[data]) {
            Ok(()) => eprintln!("pill-watchdog: deleted what an old failed run left, {}", dir.display()),
            Err(err) => eprintln!("pill-watchdog: {err}"),
        }
    }
    for entry in fs::read_dir(&backups).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stale = name.starts_with(".trash-") || (is_warm_name(&name) && entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at < started));
        // Never deleted through a mount, nor where it cannot be renamed
        // aside, nor a folder holding `data` ([`remove_folder_aside`]).
        if stale {
            if let Err(err) = remove_folder_aside(&entry.path(), &[data]) {
                eprintln!("pill-watchdog: {err}");
            }
        }
    }
}

/// When a [`failed_folder`] named `name` was made, from its name; the oldest
/// (0) where it does not say. None for a folder of another kind.
fn failed_at(name: &str) -> Option<i64> {
    let mut parts = name.strip_prefix("failed-")?.rsplit('-').map(|part| part.parse::<i64>().ok());
    // `-<ms>`, or `-<ms>-<n>`.
    let (last, before) = (parts.next().flatten(), parts.next().flatten());
    Some(before.filter(|ms| *ms > 1_000_000_000_000).or(last).unwrap_or(0))
}

/// Puts a snapshot's databases back. What the failed run left (the
/// databases it migrated, a `-wal`, `-shm` or hot `-journal` it left) is
/// moved first to `<data>/backups/failed-<version>-<ms>/`: it is the only
/// copy of anything written while the new hub was up, and is kept until
/// [`KEEP_FAILED`] rollbacks after it have each left theirs.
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
/// where the disk makes them, else a plain copy: the snapshot itself is
/// never touched, so a rollback cut short can be made again from it.
pub fn restore_into(data: &Path, snapshot: &Path, kept: &Path) -> std::io::Result<()> {
    let listed: Value = serde_json::from_slice(&fs::read(snapshot.join("snapshot.json"))?).map_err(std::io::Error::other)?;
    let held: Vec<String> = listed["files"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    // Nothing of the live ones moves for a snapshot that is not whole.
    for name in &held {
        fs::metadata(snapshot.join(name)).map_err(|err| while_doing(err, format_args!("the snapshot's {name}")))?;
    }
    if let Some(backups) = kept.parent() {
        private::make_dir(backups)?;
    }
    private::make_dir(kept)?;
    for file in database_files(data) {
        let name = file.file_name().unwrap().to_owned();
        fs::rename(&file, kept.join(&name))?;
    }
    let allow_reflink = reflink_allowed();
    for name in held {
        let tmp = data.join(format!("{name}.restoring"));
        copy_file_with(&snapshot.join(&name), &tmp, allow_reflink)?;
        if let Ok(f) = fs::File::open(&tmp) {
            let _ = f.sync_all();
        }
        fs::rename(&tmp, data.join(&name))?;
    }
    Ok(())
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
    raw.is_some_and(|raw| raw.split(',').any(|feature| feature.trim() == FEATURE_WARM_SNAPSHOT))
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
pub fn clean_stale_warm(data: &Path) {
    let backups = data.join("backups");
    let mut aside = Vec::new();
    for entry in fs::read_dir(&backups).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_warm_name(&name) {
            match put_aside(&entry.path(), &[data], |from, to| fs::rename(from, to)) {
                Ok(Some(at)) => aside.push(at),
                Ok(None) => {}
                Err(err) => eprintln!("pill-watchdog: a stale warm snapshot: {err}"),
            }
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
/// (`.trash-<name>-<ms>` beside it, unless named `.trash-*` already), then
/// deleted. A folder that is a mount point (on another disk than the folder
/// it is in), or one of `live` or a folder holding one (by device and
/// inode, however reached), is refused and left as it is, before and after
/// the rename; one that cannot be renamed aside (`EBUSY`: a mount point on
/// the same disk) is left too, never deleted where it is. Only the folder
/// itself is looked at, not what is in it. The error says what was left.
pub fn remove_folder_aside(dir: &Path, live: &[&Path]) -> std::io::Result<()> {
    match put_aside(dir, live, |from, to| fs::rename(from, to))? {
        Some(at) => delete_aside(&at, live),
        None => Ok(()),
    }
}

/// The first half of [`remove_folder_aside`], renaming with `rename`:
/// answers where the folder is now, to be deleted ([`delete_aside`]), or
/// `None` once nothing is left to delete (gone already, or a link or a
/// file, deleted by its name).
fn put_aside(path: &Path, live: &[&Path], rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<Option<PathBuf>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if !meta.is_dir() {
        return remove_name(path).map(|()| None);
    }
    refuse_kept(path, live)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.starts_with(".trash-") {
        return Ok(Some(path.to_path_buf()));
    }
    let trash = trash_path(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")), &name);
    match rename(path, &trash) {
        Ok(()) => Ok(Some(trash)),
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
        Err(err) => return Err(err),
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

/// Puts the programs and folders of `staged` where `planned` says
/// ([`plan`], with the data folder, or [`plan_with_overrides`]), keeping
/// what was there as `<name>.prev`. One rename each, on the same disk
/// (else a copy beside it first; see `move_in`). `before` is told what
/// will move, before the first rename, so it can be written down and
/// undone after a stop half way.
pub fn swap_planned(install: &Path, staged: &Path, planned: Vec<(String, String)>, before: impl FnOnce(&[String], &[String]) -> std::io::Result<()>) -> std::io::Result<(Vec<String>, Vec<String>)> {
    // Old `.prev` from the swap before go first, so after a stop any
    // `.prev` there is one this swap made.
    // So is a `.incoming` a copy across disks left when it was stopped.
    for (_, to) in &planned {
        for left in [format!("{to}.prev"), format!("{to}.incoming")] {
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
        if let Err(err) = moved {
            // Half-done: what was moved goes back before the error is said.
            let _ = unswap(install, &swapped, &added);
            return Err(err);
        }
    }
    Ok((swapped, added))
}

/// Puts the `.prev` files back.
pub fn unswap(install: &Path, swapped: &[String], added: &[String]) -> std::io::Result<()> {
    for name in added {
        remove_any(&install.join(name))?;
    }
    for name in swapped {
        let prev = install.join(format!("{name}.prev"));
        // A link kept aside counts, whether or not what it names is there.
        if !prev.exists() && !prev.is_symlink() {
            continue;
        }
        let now = install.join(name);
        remove_any(&now)?;
        fs::rename(&prev, &now)?;
    }
    Ok(())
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
    std::thread::spawn(move || loop {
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
                std::thread::spawn(move || hold(stream, &said, &crashes));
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

/// What a `pill-hub` program says it is (`pill-hub self-check`), or None
/// when it does not answer within 30 seconds or the watchdog is told to
/// stop meanwhile. The self-check gets the watchdog's environment: with
/// `PILL_APP_VERSION` set (the desktop app's bundle) it says that version,
/// not its build's.
pub fn version_of(program: &Path) -> Option<String> {
    let mut child = Command::new(program).arg("self-check").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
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
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{'))?;
    let said: Value = serde_json::from_str(line).ok()?;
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
    /// it, so the old hub starts its own.
    gateway_replaced: AtomicBool,
    /// When the last run ended, and when it first said `updating` in it.
    last_exit: Mutex<Option<(Instant, Option<Instant>)>>,
    /// The swap under way, timed from the old hub saying `updating` to the
    /// new one healthy.
    swap_clock: Mutex<Option<SwapClock>>,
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

impl Watchdog {
    /// Takes the hub's folder and binds the clients' address. Nothing is
    /// served until [`Watchdog::run`].
    pub fn bind(options: Options) -> std::io::Result<Watchdog> {
        let lock = lock(&options.data)?;
        let listener = TcpListener::bind(&options.clients).map_err(|e| std::io::Error::new(e.kind(), format!("the clients' address {}: {e}", options.clients)))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr().map(|a| a.to_string()).unwrap_or_default();
        #[cfg(windows)]
        let listener = Arc::new(Mutex::new(Some(listener)));
        let watchdog = Watchdog { options, listener, address, serving: Arc::new(AtomicBool::new(true)), said: Arc::default(), crashes: Arc::default(), reloading: AtomicBool::new(false), reload_killed: AtomicBool::new(false), gateway_replaced: AtomicBool::new(false), last_exit: Mutex::new(None), swap_clock: Mutex::new(None), _lock: lock };
        let info = json!({ "pid": std::process::id(), "clients": watchdog.address(), "parent": watchdog.options.parent, "features": [FEATURE_WARM_SNAPSHOT], "at": now_ms() });
        if let Err(err) = write_json(&watchdog.options.data.join("watchdog.json"), &info) {
            eprintln!("pill-watchdog: watchdog.json: {err}");
        }
        Ok(watchdog)
    }

    pub fn address(&self) -> String {
        self.address.clone()
    }

    fn hub_program(&self) -> PathBuf {
        self.options.install.join(hub_file_name())
    }

    /// Starts the hub once with a status pipe, its write end handed on
    /// (`PILL_HUB_STATUS_HANDLE`), in a process group of its own (a stop is
    /// passed to it as Ctrl+Break). The clients' address is let go first
    /// for the hub to bind ([`Watchdog::hold_again`] takes it back).
    #[cfg(windows)]
    fn spawn(&self) -> std::io::Result<(Child, fs::File)> {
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
            .env(WATCHDOG_FEATURES_ENV, FEATURE_WARM_SNAPSHOT)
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
    fn spawn(&self) -> std::io::Result<(Child, fs::File)> {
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
            .env(WATCHDOG_FEATURES_ENV, FEATURE_WARM_SNAPSHOT)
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
        Ok((child, unsafe { fs::File::from_raw_fd(read) }))
    }

    /// Runs the hub until it ends. `on_passed` is called once, when the
    /// hub is healthy; on probation, only once it has been healthy for the
    /// probation and `/healthz` agrees. With no `pending.json` to move on,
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
    fn run_once_for(&self, probation: bool, file: &Option<Value>, mut to_gateway: impl FnMut() -> bool, mut on_passed: impl FnMut(bool)) -> Ended {
        *self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Said::default();
        self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_retry_at = None;
        self.serving.store(true, Ordering::SeqCst);
        // A reload asked before this start is this start: the hub is the
        // one on disk now. One asked from here on is for this hub.
        RELOAD.store(false, Ordering::SeqCst);
        self.reloading.store(false, Ordering::SeqCst);
        self.reload_killed.store(false, Ordering::SeqCst);
        self.gateway_replaced.store(false, Ordering::SeqCst);
        let (mut child, pipe) = match self.spawn() {
            Ok(spawned) => spawned,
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
        CHILD.store(child.id() as i32, Ordering::SeqCst);
        // Told to stop between the spawn and here: the handler had no
        // child to pass it to.
        if stopping() {
            request_stop_child();
        }
        let said = self.said.clone();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                let Ok(line) = line else { break };
                let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
                said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hear(&value, Instant::now());
            }
        });
        let mut passed = false;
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
                        // `/healthz` may say it drains before its pipe does:
                        // no verdict on that answer either.
                        let draining = said.as_ref().is_some_and(|h| h["phase"] == "draining") || self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phase != "healthy";
                        if draining {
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
                } else if now.healthy_since.is_some() {
                    if !probation {
                        passed = true;
                        on_passed(same);
                    } else if through_probation(&now, Instant::now(), self.options.probation) {
                        match healthz(&self.address()) {
                            Some(h) if h["status"] == 200 && h["ok"] == true => match GatewayUpgrade::of(&h) {
                                GatewayUpgrade::Settled => {
                                    passed = true;
                                    on_passed(same);
                                }
                                GatewayUpgrade::Degraded => {
                                    // A replacement started before the hub
                                    // was through (no `pending.json` stage
                                    // held it) and is in trouble.
                                    self.gateway_replaced.store(true, Ordering::SeqCst);
                                    let _ = child.kill();
                                    let _ = child.wait();
                                    break Ended::Unhealthy { said: degraded_said() };
                                }
                                waiting => {
                                    if to_gateway() {
                                        eprintln!("pill-watchdog: the hub is through its probation; its gateway is {}, and is replaced on probation now", waiting.word());
                                        if waiting == GatewayUpgrade::Starting {
                                            self.gateway_replaced.store(true, Ordering::SeqCst);
                                        }
                                        gate = Some(GatewayProbe::new(waiting));
                                    } else {
                                        eprintln!("pill-watchdog: the hub is through its probation; its gateway ({}) is replaced with no probation of its own", waiting.word());
                                        passed = true;
                                        on_passed(same);
                                    }
                                }
                            },
                            other => {
                                let _ = child.kill();
                                let _ = child.wait();
                                break Ended::Unhealthy { said: other.map(|h| h.to_string()).unwrap_or_else(|| "nothing".into()) };
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let updating = self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).updating_since;
        *self.last_exit.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((Instant::now(), updating));
        CHILD.store(0, Ordering::SeqCst);
        // Every way out has the hub ended: its address is the watchdog's
        // to hold again.
        #[cfg(windows)]
        {
            let _ = child.wait();
            self.hold_again();
        }
        self.serving.store(true, Ordering::SeqCst);
        let _ = reader.join();
        ended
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
    /// until it is through. What would be put back is kept as it was.
    fn hub_stage_again(&self, pending: &Pending) {
        let on_disk: Option<Pending> = fs::read(self.pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if on_disk.is_some_and(|p| p.stage == Stage::Gateway) {
            eprintln!("pill-watchdog: {} was on its gateway's probation; it starts again with the hub's", pending.to);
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

    fn last(&self, value: Value) {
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
            problems.push(format!("the binaries: {err}"));
        }
        let _ = fs::remove_file(self.intent_path());
        eprintln!("pill-watchdog: it stopped in the middle of the swap to {to}; the old binaries are back");
        self.last(json!({ "result": "rolled_back", "from": from, "to": to, "reason": "the watchdog stopped in the middle of the swap", "problems": problems, "at": now_ms() }));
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
            // As after any rollback that entered the gateway's stage: the
            // old hub starts its own old gateway.
            self.stop_gateway();
        }
        (pending.bundled && !pending.reloaded).then_some(EXIT_ROLLED_BACK)
    }

    /// The swap the hub asked for: snapshot, binaries in place, on
    /// probation. When it is not made, `last.json` says so, with the
    /// versions from the request.
    fn begin_swap(&self, running: &str) -> Option<Pending> {
        let path = upgrade_dir(&self.options.data).join("request.json");
        let read = fs::read(&path).map_err(|e| format!("{}: {e}", path.display())).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| format!("{}: {e}", path.display())));
        let _ = fs::remove_file(&path);
        let request = read.as_ref().cloned().unwrap_or(Value::Null);
        let to = request["version"].as_str().unwrap_or_default().to_owned();
        let from = request["from"].as_str().filter(|v| !v.is_empty()).unwrap_or(running).to_owned();
        let made = read.map_err(|err| ("refused", err)).and_then(|request| self.swap_to(&request, &from, &to));
        match made {
            Ok(pending) => Some(pending),
            Err((result, reason)) => {
                eprintln!("pill-watchdog: the swap was not made: {reason}");
                self.last(json!({ "result": result, "from": from, "to": to, "reason": format!("the swap was not made: {reason}"), "problems": [], "at": now_ms() }));
                None
            }
        }
    }

    fn swap_to(&self, request: &Value, from: &str, to: &str) -> Result<Pending, (&'static str, String)> {
        let refused = |reason: String| ("refused", reason);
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
        let planned = plan(&install, &real, Some(&self.options.data)).map_err(|e| refused(format!("where the release goes: {e}")))?;
        let (exited, updating) = self.last_exit.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or((Instant::now(), None));
        let warm = request["warm_snapshot"].as_str().filter(|w| !w.is_empty()).map(PathBuf::from);
        let began = Instant::now();
        let made = snapshot_for_swap(&self.options.data, to, warm.as_deref()).map_err(|e| refused(format!("the snapshot: {e}")))?;
        let snapshot_done = Instant::now();
        let snap = made.dir.clone();
        let intent = self.intent_path();
        let (swapped, added) = swap_planned(&install, &real, planned, |swapped, added| {
            write_json(&intent, &json!({ "from": from, "to": to, "swapped": swapped, "added": added, "snapshot": snap, "at": now_ms() }))
        })
        .map_err(|e| {
            let _ = fs::remove_file(&intent);
            ("rolled_back", format!("the swap: {e}"))
        })?;
        let pending = Pending { from: from.to_owned(), to: to.to_owned(), swapped, added, snapshot: snap, at: now_ms(), bundled: false, reloaded: false, stage: Stage::Hub, gateway_entered: false, rolling_back: None, rollback_id: None, kept: Vec::new() };
        if let Err(err) = write_json(&self.pending_path(), &serde_json::to_value(&pending).unwrap()) {
            let _ = unswap(&install, &pending.swapped, &pending.added);
            let _ = fs::remove_file(&intent);
            return Err(("rolled_back", format!("pending.json: {err}")));
        }
        let _ = fs::remove_file(&intent);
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

    fn roll_back(&self, pending: &Pending, why: &str) {
        eprintln!("pill-watchdog: {} did not come up ({why}); putting {} back", pending.to, pending.from);
        *self.swap_clock.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        // Written down before anything moves: a stop from here on (the old
        // binaries back, the databases moved aside and not all copied
        // back) is rolled back again at the next start
        // ([`Watchdog::finish_interrupted_rollback`]), never taken for the
        // new build still on probation.
        // A rollback resumed keeps the name it was given, and adds the
        // folder this run of it moves the databases aside to.
        let folder = failed_folder(&self.options.data, &pending.to, now_ms());
        let marked = rollback_marker(pending, why, &folder, || new_rollback_id(&pending.to));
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
            problems.push(format!("the binaries: {err}"));
        }
        match restore_into(&self.options.data, &pending.snapshot, &folder) {
            // Said to the hub before it starts again, so its first welcome
            // names the restore.
            Ok(()) => {
                if let Err(err) = write_json(&restored_path(&self.options.data), &restored_marker(&marked, now_ms())) {
                    eprintln!("pill-watchdog: restored.json: {err}");
                }
            }
            Err(err) => problems.push(format!("the databases: {err}")),
        }
        // `last.json` first: a stop between the two (or a `pending.json`
        // that will not go) leaves a marker the next start sees is finished
        // ([`rollback_said`]), never one it restores again over what the
        // old hub has written since.
        self.last(rollback_last(&marked, why, &problems, now_ms()));
        let _ = fs::remove_file(self.pending_path());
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
    /// stays up as it was, unless the rollback was in the gateway's stage:
    /// then the one from the new program was stopped, and none runs until
    /// a hub starts one. `why` is said once that is so.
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
        self.finish_interrupted_swap();
        if let Some(code) = self.finish_interrupted_rollback() {
            return self.finish(code);
        }
        // The file `running` was read from: another one in its place is
        // read again before it starts.
        let mut running_file = program_id(&self.hub_program());
        let mut running = self.version_here(running_file.as_ref()).unwrap_or_default();
        // Whether `running` was read after a reload (or a pill-hub put in
        // place with no SIGHUP), rather than at the start or after a swap
        // or rollback of the watchdog's own: a probation begun once its
        // version is learned is then a reload's, and holds on a failure.
        let mut reload_origin = false;
        // A swap was on probation when the watchdog stopped: it goes on.
        let mut pending: Option<Pending> = fs::read(self.pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok());
        // In the gateway's stage when it stopped: what starts now begins
        // with the hub's (on disk too, before it starts), the stage known
        // to have been entered.
        if let Some(p) = pending.as_mut() {
            if p.stage == Stage::Gateway {
                p.gateway_entered = true;
            }
            p.stage = Stage::Hub;
        }
        let held = if pending.is_none() { self.still_held(&running) } else { None };
        if let Some(version) = held {
            // Stopped while it held after a reload's build did not come up,
            // and that build is still on disk: it holds again, rather than
            // run it on probation again and exit 4, over and over.
            if !self.hold_until_reload(&format!("{version} did not come up after a reload and is still in place")) {
                return self.finish(0);
            }
            self.after_reload(&mut running, &mut running_file, &mut pending, &mut reload_origin);
        } else if pending.is_none() {
            pending = self.probation_for_new_bundle(&running, false);
        }
        let mut crashes = 0u32;
        // The file of the build seen healthy in this run, as read before it
        // started: another put in its place is not known good by it.
        let mut healthy_file: Option<Option<Value>> = None;
        loop {
            if stopping() {
                return self.finish(0);
            }
            // A file that cannot be read for a moment (a deploy's rename) is
            // not taken for another build.
            if program_id(&self.hub_program()).is_some_and(|now| running_file.as_ref() != Some(&now)) {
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
                    self.last(done);
                }
                *self.crashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Crashes { known_good: true, ..Crashes::default() };
            });
            if entered.get() {
                // Kept through a reload or a rollback from here on: the
                // stage goes back to the hub's, never this.
                if let Some(p) = pending.as_mut() {
                    p.gateway_entered = true;
                }
            }
            let passed = matches!(ended, Ended::Exited { healthy: true, .. }) || (pending.is_some() && !self.pending_path().exists());
            if passed {
                healthy_file = Some(file.clone());
                crashes = 0;
            }
            let reloaded = self.reloaded(&ended);
            // Passed a reload, however the run then ended.
            let forwarded = self.reloading.load(Ordering::SeqCst);
            if let Some(mut p) = pending.take() {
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
                    // A gateway the hub started from the new program before
                    // it was through (`degraded` on the hub's own stage)
                    // counts as one the gateway's stage started: the
                    // rollback's marker keeps it, so a rollback a stop cuts
                    // short and the next start finishes stops it too.
                    p.gateway_entered |= self.gateway_replaced.load(Ordering::SeqCst);
                    self.roll_back(&p, &ended.why());
                    if p.gateway_entered {
                        // The gateway the failed hub started from the new
                        // program (one wedged, never ready, among them;
                        // one started between two looks, or before a
                        // reload or a restart, too): stopped, so the hub
                        // that starts next starts its own, from the program
                        // put back. Never on a failure in the hub's own
                        // stage, which leaves the gateway as it was.
                        eprintln!("pill-watchdog: stopping the gateway started on probation");
                        self.stop_gateway();
                    }
                    self.crashed(0, &ended, false);
                    if holds {
                        // A reload's build: exiting 4 would have a service
                        // manager start the same build again, on probation
                        // again, in a loop. The databases are back; hold
                        // until the next reload (a fix, or the old build
                        // put back) or a stop.
                        if !self.hold_until_reload(&format!("{} did not come up; databases put back", p.to)) {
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
        for name in ["pill", "pill-hub", "pill-node", "pill-gateway", "pill-watchdog", "pill-shim", "pill-sendblue", "pill-linq", "pill-zoho-cliq", "pill-dropbox-sign", "pill-quickbooks", "pill-printenv", "pill-photon", "pill-whatsapp", "pill-telegram", "pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph", "pill-hub.exe"] {
            fs::write(staged.join(name), name).unwrap();
        }
        for name in ["LICENSE", "README.md", "notes"] {
            fs::write(staged.join(name), name).unwrap();
        }
        fs::write(install.join("pill-hub"), "old hub").unwrap();
        let plan = plan_with_overrides(&install, &staged, None, None, None).unwrap();
        let planned: Vec<String> = plan.iter().map(|(_, to)| to.clone()).collect();
        assert!(!planned.iter().any(|to| to.contains("LICENSE") || to.contains("README") || to == "notes"), "{planned:?}");
        // Every sandbox provider's program goes beside the hub, which runs it from there.
        for program in ["pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph"] {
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
    /// the programs when an install keeps it there.
    #[test]
    fn cua_driver_is_installed_upgraded_and_rolled_back_with_the_release() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("cua");
        let (install, staged) = staged_release(&dir);
        let stage_cua = |staged: &Path, version: &str| {
            fs::create_dir_all(staged.join("cua")).unwrap();
            for name in ["cua-driver", "cua-cursor-theme"] {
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
        stage_cua(&next, "0.74.0");
        let planned = plan_with_overrides(&install, &next, None, None, None).unwrap();
        assert!(planned.contains(&("cua".to_owned(), "../share/pill/cua".to_owned())), "where it is now: {planned:?}");
        let (swapped, added) = swap_planned(&install, &next, planned, |_, _| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(&driver).unwrap(), "cua-driver 0.74.0");
        assert_eq!(fs::read_to_string(dir.join("share/pill/cua/cua-cursor-theme")).unwrap(), "cua-cursor-theme 0.74.0", "the pair moves together");
        assert_eq!(fs::read_to_string(dir.join("share/pill/cua.prev/cua-driver")).unwrap(), "cua-driver 0.73.7", "the old one kept for a rollback");
        unswap(&install, &swapped, &added).unwrap();
        assert_eq!(fs::read_to_string(&driver).unwrap(), "cua-driver 0.73.7", "rolled back whole");
        assert_eq!(fs::read_to_string(dir.join("share/pill/cua/cua-cursor-theme")).unwrap(), "cua-cursor-theme 0.73.7");

        // An install that keeps it beside the programs keeps it there.
        let flat = scratch("cua-flat");
        let (install, staged) = staged_release(&flat);
        fs::create_dir_all(install.join("cua")).unwrap();
        fs::write(install.join("cua/cua-driver"), "old").unwrap();
        stage_cua(&staged, "0.74.0");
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
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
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
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound, "{err}");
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
    /// its own budget from when the new gateway is started; trouble, a
    /// `/healthz` that fails, or one that does not answer three times in a
    /// row fails it.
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

        // `/healthz` fails, or does not answer three times in a row (two
        // are forgiven once it answers again).
        let mut probe = GatewayProbe::new(GatewayUpgrade::Draining);
        assert!(probe.hear(Some(json!({ "status": 503, "ok": false })), Instant::now(), budgets).unwrap().is_err());
        let mut probe = GatewayProbe::new(GatewayUpgrade::Draining);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert_eq!(probe.hear(said("draining"), Instant::now(), budgets), None);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert_eq!(probe.hear(None, Instant::now(), budgets), None);
        assert!(probe.hear(None, Instant::now(), budgets).unwrap().unwrap_err().contains("3 times in a row"));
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
        let mut other = Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.1; done"]).spawn().unwrap();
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
        let mut left: Vec<String> = fs::read_dir(dir.join("backups")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["failed-x-1", "pre-a", "pre-e", "pre-f"]);
        assert_eq!(fs::read_to_string(made.join("record.db")).unwrap(), "v1");
        // With nothing on probation: the newest 3.
        fs::remove_file(upgrade_dir(&dir).join("pending.json")).unwrap();
        snapshot(&dir, "g").unwrap();
        let mut left: Vec<String> = fs::read_dir(dir.join("backups")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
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
            let mut left: Vec<String> = fs::read_dir(dir.join("backups")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "pre-f").collect();
            left.sort();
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
        let mut left: Vec<String> = fs::read_dir(dir.join("backups")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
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
        let marked = Pending { rollback_id: Some("r7".into()), at: 1_000, ..pending_for(&dir) };
        assert_eq!(parse_restored(&restored_marker(&marked, 2_000)), Some(Restored { rollback_id: "r7".into(), at: 2_000, copy_at: 1_000 }));
        assert_eq!(parse_restored(&restored_marker(&Pending { rollback_id: None, ..marked.clone() }, 2_000)), None, "no rollback named");
        assert_eq!(parse_restored(&json!({ "rollback_id": " ", "at": 2_000 })), None, "an empty name");
        assert_eq!(restored_path(&dir), dir.join("upgrade/restored.json"));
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

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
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
        clean_stale_warm(&dir);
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

            clean_stale_warm(&data);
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
        assert!(err.to_string().contains("left as it is"), "{err}");
        assert_eq!(fs::read_to_string(warm.join("inner/record.db")).unwrap(), "mounted");
        assert_eq!(names_in(&data.join("backups")), [".pre-0.2.0.warm"], "nothing put aside");
        // Without a mount to make, one the system has: told by its device.
        use std::os::unix::fs::MetadataExt;
        let root_dev = fs::metadata("/").unwrap().dev();
        if let Some(mount) = ["/proc", "/dev", "/sys"].into_iter().map(Path::new).find(|p| fs::metadata(p).is_ok_and(|m| m.dev() != root_dev)) {
            assert_eq!(kept_folder(mount, &[]).as_deref(), Some("a mount point"), "{}", mount.display());
        }
        assert_eq!(kept_folder(&warm, &[&data]), None, "a warm folder of its own may go");
        assert!(kept_folder(&data.join("backups"), &[&data.join("backups/.pre-0.2.0.warm/inner")]).is_some(), "one holding a live folder");
        remove_folder_aside(&warm, &[&data]).unwrap();
        assert!(names_in(&data.join("backups")).is_empty(), "put aside, then deleted");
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
            let err = snapshot_using(&dir, "0.2.0", warm_path.as_deref(), false, &failing).unwrap_err();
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

