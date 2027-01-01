//! Where the hub is in its start, said to whoever supervises it.
//!
//! A hub started by `pill-watchdog` is given a pipe (`PILL_HUB_STATUS_FD`;
//! on Windows its handle, `PILL_HUB_STATUS_HANDLE`) and writes one JSON line on it at each step: `booting` (with the part
//! it is opening), `migrating_schema` (step `k` of `n`, and a tick every
//! time SQLite does more work inside a step), `binding` (with the part it
//! is binding), `healthy`, then a beat a second while it runs, and
//! `draining` / `updating` as it stops. Inside a part, a `tick` (with a
//! short `detail`) is said each time the part really moves on (a plugin
//! installed, a channel started), never on a timer: a start that is stuck
//! goes quiet, and the watchdog sees it.
//! The watchdog rolls a new binary back when its process exits before
//! `healthy`, when it stops saying anything for too long, or when
//! `/healthz` fails; never because a migration that is still advancing
//! takes long. There is no deadline here: only progress, said.
//!
//! The phase is also what `/healthz` answers (see `crate::front`).

use std::io::Write;
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// The phase the hub is in, as `/healthz` and the status pipe say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Booting { part: &'static str },
    MigratingSchema { step: u32, total: u32 },
    Binding { part: &'static str },
    Healthy,
    Draining,
    /// Stopping to swap to a new release.
    Updating { to: String },
}

impl Phase {
    pub fn name(&self) -> &'static str {
        match self {
            Phase::Booting { .. } => "booting",
            Phase::MigratingSchema { .. } => "migrating_schema",
            Phase::Binding { .. } => "binding",
            Phase::Healthy => "healthy",
            Phase::Draining => "draining",
            Phase::Updating { .. } => "updating",
        }
    }

    /// The part of the start it is in, for `booting` and `binding`.
    pub fn part(&self) -> Option<&'static str> {
        match self {
            Phase::Booting { part } | Phase::Binding { part } => Some(part),
            _ => None,
        }
    }

    /// `booting:<part>`, `binding:<part>`, or the phase's name alone.
    pub fn label(&self) -> String {
        match self.part() {
            Some(part) => format!("{}:{part}", self.name()),
            None => self.name().to_owned(),
        }
    }

    fn json(&self) -> Value {
        match self {
            Phase::Booting { part } => json!({ "phase": "booting", "part": part }),
            Phase::Binding { part } => json!({ "phase": "binding", "part": part }),
            Phase::MigratingSchema { step, total } => json!({ "phase": "migrating_schema", "step": step, "total": total }),
            Phase::Updating { to } => json!({ "phase": "updating", "to": to }),
            other => json!({ "phase": other.name() }),
        }
    }
}

/// The longest `detail` a tick says: it is read by the watchdog, and said
/// on its `/healthz`, so it is kept short (and never names what is the
/// member's: counts, not channels).
const DETAIL_MAX_CHARS: usize = 120;

struct State {
    phase: Phase,
    /// Since when the hub has been in this phase and part: a beat, a tick,
    /// or a migration's next step leaves it be.
    phase_since: Instant,
    /// What the last tick in this phase and part said.
    detail: Option<String>,
    pipe: Option<std::fs::File>,
}

impl State {
    fn new() -> State {
        State { phase: Phase::Booting { part: "starting" }, phase_since: Instant::now(), detail: None, pipe: None }
    }

    /// Moves to `phase`: the clock and the detail start again only when
    /// its name or part changes.
    fn say(&mut self, phase: Phase, at: Instant) {
        if phase.name() != self.phase.name() || phase.part() != self.phase.part() {
            self.phase_since = at;
            self.detail = None;
        }
        self.phase = phase;
        let line = line_of(&self.phase, None, None);
        write(self, &line);
    }

    /// The part in hand moved on, as `detail` says.
    fn tick_detail(&mut self, detail: String) {
        let detail: String = detail.chars().take(DETAIL_MAX_CHARS).collect();
        let line = line_of(&self.phase, Some("tick"), Some(&detail));
        self.detail = Some(detail);
        write(self, &line);
    }

    fn tick_detail_while(&mut self, phase: &Phase, detail: String) {
        if self.phase.name() == phase.name() && self.phase.part() == phase.part() {
            self.tick_detail(detail);
        }
    }
}

/// Where the hub is, for `/healthz`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    /// How long it has been in this phase and part.
    pub elapsed: Duration,
    /// What the last tick in it said.
    pub detail: Option<String>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static SEQ: AtomicU64 = AtomicU64::new(0);
/// The clients' socket the watchdog handed down, until it is taken.
#[cfg(unix)]
static CLIENTS_FD: AtomicI32 = AtomicI32::new(-1);

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| Mutex::new(State::new()))
}

/// Whether the watchdog that started this hub takes a warm snapshot, as
/// its `PILL_WATCHDOG_FEATURES` said at the start ([`init_from_env`]).
static WATCHDOG_WARM_SNAPSHOT: OnceLock<bool> = OnceLock::new();
/// The same, of the node's app.
static WATCHDOG_NODE_APP: OnceLock<bool> = OnceLock::new();

/// Whether the watchdog that runs this hub swaps the node's app
/// (`PillNode.app`, [`pill_watchdog::FEATURE_NODE_APP`]), as it said at the
/// start: one from before it did runs on, its own program swapped, until its
/// service is started again.
pub fn watchdog_swaps_node_app() -> bool {
    WATCHDOG_NODE_APP.get().copied().unwrap_or(false)
}

/// Whether the watchdog that runs this hub takes a warm snapshot: as it
/// said at the start, the variable gone since; read from the environment
/// where [`init_from_env`] never ran (a test).
pub fn watchdog_supports_warm_snapshot() -> bool {
    WATCHDOG_WARM_SNAPSHOT.get().copied().unwrap_or_else(pill_watchdog::watchdog_supports_warm_snapshot)
}

/// Whether the features the variable `name` lists name the warm snapshot,
/// and the node's app; the variable leaves the environment, so nothing the hub starts (its
/// node, a harness's shell, an older `pill-watchdog` run from one) is told
/// what only this hub's own watchdog does.
fn take_watchdog_features(name: &str) -> (bool, bool) {
    let said = std::env::var(name).ok();
    std::env::remove_var(name);
    (pill_watchdog::features_include_warm_snapshot(said.as_deref()), pill_watchdog::features_include(said.as_deref(), pill_watchdog::FEATURE_NODE_APP))
}

/// Takes the status pipe the watchdog gave (`PILL_HUB_STATUS_FD`), and has
/// migrations report into it; keeps the clients' socket it handed down
/// (`PILL_HUB_CLIENTS_FD`) for [`take_clients_fd`]; and what the watchdog
/// takes (`PILL_WATCHDOG_FEATURES`), for
/// [`watchdog_supports_warm_snapshot`] and [`watchdog_swaps_node_app`]. Once, at the start of
/// `pill-hub run`, while the process still has one thread: both leave the
/// environment here, and both are closed on exec at once, so nothing the
/// hub starts (its node, its gateway, a shim) holds the pipe or the
/// clients' address open after the hub exits, or inherits the features.
///
/// On Windows the watchdog hands down its status pipe's write handle
/// (`PILL_HUB_STATUS_HANDLE`, inherited, its value in decimal); it is made
/// not inheritable here before anything else, so nothing the hub starts
/// holds it open and keeps the watchdog's reader waiting after the hub
/// exits. The clients' address is bound by the hub itself
/// (`PILL_HUB_CLIENTS`).
pub fn init_from_env() {
    #[cfg(unix)]
    {
        let fd_of = |name: &str| std::env::var(name).ok().and_then(|fd| fd.trim().parse::<i32>().ok()).filter(|fd| *fd > 2);
        if let Some(fd) = fd_of("PILL_HUB_STATUS_FD") {
            use std::os::fd::FromRawFd;
            close_on_exec(fd);
            // SAFETY: the watchdog opened this descriptor for this process
            // alone and names it in the environment; nothing else owns it.
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            held().pipe = Some(file);
        }
        if let Some(fd) = fd_of("PILL_HUB_CLIENTS_FD") {
            keep_clients_fd(fd);
        }
        std::env::remove_var("PILL_HUB_STATUS_FD");
        std::env::remove_var("PILL_HUB_CLIENTS_FD");
    }
    #[cfg(windows)]
    if let Some(file) = take_status_handle(STATUS_HANDLE_ENV) {
        held().pipe = Some(file);
    }
    let (warm, node_app) = take_watchdog_features(pill_watchdog::WATCHDOG_FEATURES_ENV);
    let _ = WATCHDOG_WARM_SNAPSHOT.set(warm);
    let _ = WATCHDOG_NODE_APP.set(node_app);
    pill_record::report_progress(|progress| match progress {
        pill_record::Progress::Step { step, total, .. } => say(Phase::MigratingSchema { step, total }),
        pill_record::Progress::Tick { step, total } => tick(step, total),
    });
    say(Phase::Booting { part: "starting" });
}

/// Where the watchdog names its status pipe's handle on Windows.
#[cfg(windows)]
const STATUS_HANDLE_ENV: &str = "PILL_HUB_STATUS_HANDLE";

/// The status pipe's write handle named in `name`: the variable leaves the
/// environment, and the handle is made not inheritable before it is held
/// (one that cannot be, an id that names no handle here, is let be).
#[cfg(windows)]
fn take_status_handle(name: &str) -> Option<std::fs::File> {
    use std::os::windows::io::{FromRawHandle, RawHandle};
    let value = std::env::var(name).ok();
    std::env::remove_var(name);
    let handle = value?.trim().parse::<usize>().ok().filter(|handle| *handle != 0)? as RawHandle;
    // SAFETY: the handle the watchdog gave this process, not yet owned by
    // anything here; a value that names no handle fails the call.
    if unsafe { crate::win_os::not_inherited(handle) }.is_err() {
        // One that could not be made not inheritable is never held, nor
        // left open for a child to inherit: closed (a value that names no
        // handle fails to close, harmlessly).
        // SAFETY: the handle the watchdog gave this process alone.
        drop(unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(handle) });
        return None;
    }
    // SAFETY: the watchdog opened this handle for this process alone and
    // names it in the environment; nothing else owns it.
    Some(unsafe { std::fs::File::from_raw_handle(handle) })
}

#[cfg(unix)]
fn close_on_exec(fd: i32) {
    // SAFETY: fcntl on a descriptor the watchdog handed to this process.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

#[cfg(unix)]
fn keep_clients_fd(fd: i32) {
    close_on_exec(fd);
    CLIENTS_FD.store(fd, Ordering::SeqCst);
}

/// The clients' socket the watchdog handed down, once: whoever takes it
/// owns it.
#[cfg(unix)]
pub fn take_clients_fd() -> Option<i32> {
    Some(CLIENTS_FD.swap(-1, Ordering::SeqCst)).filter(|fd| *fd > 2)
}

fn held() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Moves to a phase and says so.
pub fn say(phase: Phase) {
    held().say(phase, Instant::now());
}

/// A migration step did more work.
fn tick(step: u32, total: u32) {
    let mut held = held();
    let phase = Phase::MigratingSchema { step, total };
    let line = line_of(&phase, Some("tick"), None);
    write(&mut held, &line);
}

/// The part of the start in hand really moved on (a plugin installed, a
/// channel started), as `detail` says: a `tick` on the status pipe, in the
/// phase and part it is in. Said only on such progress, never on a timer,
/// so a start that is stuck goes quiet.
pub fn tick_detail(detail: impl Into<String>) {
    held().tick_detail(detail.into());
}

/// [`tick_detail`], only while the hub is still in `phase` (its name and
/// part): what goes on past its part's bound, in the background, never
/// says it moves the part the hub is in now.
pub fn tick_detail_while(phase: &Phase, detail: impl Into<String>) {
    held().tick_detail_while(phase, detail.into());
}

/// The hub is alive in the phase it is in.
pub fn beat() {
    let mut held = held();
    let line = line_of(&held.phase, Some("beat"), None);
    write(&mut held, &line);
}

/// The phase now.
pub fn now() -> Phase {
    held().phase.clone()
}

/// The phase now, how long it has been in it, and what its last tick said.
pub fn status() -> Status {
    let held = held();
    Status { phase: held.phase.clone(), elapsed: held.phase_since.elapsed(), detail: held.detail.clone() }
}

/// Whether a watchdog supervises this hub (it gave a status pipe).
pub fn supervised() -> bool {
    held().pipe.is_some()
}

fn line_of(phase: &Phase, kind: Option<&str>, detail: Option<&str>) -> String {
    let mut value = phase.json();
    value["seq"] = json!(SEQ.fetch_add(1, Ordering::Relaxed));
    value["at"] = json!(crate::now_ms());
    if let Some(kind) = kind {
        value["kind"] = json!(kind);
    }
    if let Some(detail) = detail {
        value["detail"] = json!(detail);
    }
    let mut text = value.to_string();
    text.push('\n');
    text
}

fn write(held: &mut State, line: &str) {
    let broken = match held.pipe.as_mut() {
        Some(pipe) => pipe.write_all(line.as_bytes()).and_then(|()| pipe.flush()).is_err(),
        None => false,
    };
    // The watchdog went away: the hub runs on, unwatched.
    if broken {
        held.pipe = None;
    }
}

/// A beat a second, from the moment the hub is healthy, until it stops.
pub fn beating() -> tokio::task::JoinHandle<()> {
    tokio::spawn(async {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            every.tick().await;
            beat();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::fd::IntoRawFd;

    /// The watchdog's features are read once and leave the environment:
    /// under a name of the test's own, never the hub's variable, which
    /// other tests read.
    #[test]
    fn the_watchdogs_features_are_taken_once_and_leave_the_environment() {
        let name = format!("PILL_WATCHDOG_FEATURES_PHASE_TEST_{}", std::process::id());
        std::env::set_var(&name, "other, warm_snapshot");
        assert_eq!(take_watchdog_features(&name), (true, false), "a watchdog from before it swapped the node's app");
        assert!(std::env::var_os(&name).is_none(), "gone, so nothing the hub starts inherits it");
        assert_eq!(take_watchdog_features(&name), (false, false), "taken once: gone after");
        std::env::set_var(&name, "warm_snapshot,node_app");
        assert_eq!(take_watchdog_features(&name), (true, true));
        std::env::set_var(&name, "other");
        assert_eq!(take_watchdog_features(&name), (false, false));
        assert!(std::env::var_os(&name).is_none());
    }

    /// Set only for [`init_from_env_in_a_process_of_its_own`], run by
    /// [`init_from_env_takes_the_watchdogs_features_once_and_scrubs_them`]:
    /// whether the child is told `warm_snapshot` (`on`) or not (`off`).
    /// Unset (a bare `cargo test -- --ignored`), the child does nothing.
    const INIT_CHILD: &str = "PILL_HUB_PHASE_TEST_INIT_CHILD";

    /// `init_from_env` itself, end to end, in a process of its own (it
    /// sets a `OnceLock` once per process and changes the environment):
    /// the features are kept as they were at the start, the variable is
    /// gone, and setting it again afterwards changes nothing.
    #[test]
    fn init_from_env_takes_the_watchdogs_features_once_and_scrubs_them() {
        for (warm, features) in [("on", Some("other,warm_snapshot")), ("off", None), ("off", Some("other"))] {
            let mut child = std::process::Command::new(std::env::current_exe().expect("this test's own program"));
            child
                .args(["--ignored", "--exact", "phase::tests::init_from_env_in_a_process_of_its_own", "--test-threads=1", "--nocapture"])
                .env(INIT_CHILD, warm)
                .env_remove("PILL_HUB_STATUS_FD")
                .env_remove("PILL_HUB_CLIENTS_FD");
            match features {
                Some(features) => child.env(pill_watchdog::WATCHDOG_FEATURES_ENV, features),
                None => child.env_remove(pill_watchdog::WATCHDOG_FEATURES_ENV),
            };
            let out = child.output().expect("a process of this test's own");
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains(&format!("warm_snapshot={warm} kept")), "{features:?}: {said}{}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    #[ignore = "run in a process of its own by init_from_env_takes_the_watchdogs_features_once_and_scrubs_them"]
    fn init_from_env_in_a_process_of_its_own() {
        let warm = match std::env::var(INIT_CHILD).as_deref() {
            Ok("on") => true,
            Ok("off") => false,
            _ => return,
        };
        let name = pill_watchdog::WATCHDOG_FEATURES_ENV;
        init_from_env();
        assert!(std::env::var_os(name).is_none(), "{name} is gone, so nothing the hub starts inherits it");
        assert_eq!(watchdog_supports_warm_snapshot(), warm, "as it was at the start");
        assert!(!pill_watchdog::watchdog_supports_warm_snapshot(), "the watchdog's own reading sees the variable gone");
        // Set again since: what was taken at the start still holds.
        std::env::set_var(name, if warm { "" } else { "warm_snapshot" });
        assert_eq!(watchdog_supports_warm_snapshot(), warm, "the start's, not the environment's now");
        assert_eq!(pill_watchdog::watchdog_supports_warm_snapshot(), !warm, "the environment's now");
        std::env::remove_var(name);
        println!("warm_snapshot={} kept", if warm { "on" } else { "off" });
    }

    /// A state of its own (never the hub's), writing into a file read back.
    fn writing(name: &str) -> (State, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("pill-phase-{name}-{}", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        (State { pipe: Some(file), ..State::new() }, path)
    }

    fn lines(path: &std::path::Path) -> Vec<Value> {
        std::fs::read_to_string(path).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// `booting` and `binding` both say their part, on the pipe and as a
    /// label; the other phases have none.
    #[test]
    fn booting_and_binding_say_their_part() {
        let (mut state, path) = writing("parts");
        let at = Instant::now();
        state.say(Phase::Booting { part: "channels_start" }, at);
        state.say(Phase::Binding { part: "nodes" }, at);
        state.say(Phase::Healthy, at);
        let said = lines(&path);
        assert_eq!((said[0]["phase"].as_str(), said[0]["part"].as_str()), (Some("booting"), Some("channels_start")), "{said:?}");
        assert_eq!((said[1]["phase"].as_str(), said[1]["part"].as_str()), (Some("binding"), Some("nodes")), "{said:?}");
        assert_eq!((said[2]["phase"].as_str(), said[2].get("part")), (Some("healthy"), None), "{said:?}");
        assert!(said.iter().all(|line| line.get("kind").is_none() && line.get("detail").is_none()), "{said:?}");
        assert_eq!(Phase::Binding { part: "local_node" }.label(), "binding:local_node");
        assert_eq!(Phase::Booting { part: "keys" }.label(), "booting:keys");
        assert_eq!(Phase::Healthy.label(), "healthy");
        assert_eq!(Phase::MigratingSchema { step: 1, total: 2 }.part(), None);
        let _ = std::fs::remove_file(path);
    }

    /// The clock starts again only when the phase or its part changes: a
    /// tick, or the same part said again, leaves it be; a tick's detail is
    /// kept, short, until the part changes.
    #[test]
    fn the_phase_clock_starts_again_only_when_the_phase_or_its_part_changes() {
        let (mut state, path) = writing("clock");
        let start = Instant::now();
        state.say(Phase::Booting { part: "channels_install" }, start);
        assert_eq!(state.phase_since, start);
        state.tick_detail("plugins 1/3 installed".into());
        state.say(Phase::Booting { part: "channels_install" }, start + Duration::from_secs(1));
        assert_eq!(state.phase_since, start, "the same part said again keeps its clock");
        assert_eq!(state.detail.as_deref(), Some("plugins 1/3 installed"));

        let next = start + Duration::from_secs(2);
        state.say(Phase::Booting { part: "channels_start" }, next);
        assert_eq!((state.phase_since, state.detail.clone()), (next, None), "a new part starts its clock and forgets the detail");
        let bound = start + Duration::from_secs(3);
        state.say(Phase::Binding { part: "channels_start" }, bound);
        assert_eq!(state.phase_since, bound, "the same part in another phase is another place");

        state.tick_detail("x".repeat(500));
        assert_eq!(state.detail.as_ref().map(|d| d.chars().count()), Some(DETAIL_MAX_CHARS));
        let said = lines(&path);
        let ticks: Vec<&Value> = said.iter().filter(|line| line["kind"] == "tick").collect();
        assert_eq!(ticks.len(), 2, "{said:?}");
        assert_eq!((ticks[0]["phase"].as_str(), ticks[0]["part"].as_str(), ticks[0]["detail"].as_str()), (Some("booting"), Some("channels_install"), Some("plugins 1/3 installed")));
        assert_eq!((ticks[1]["phase"].as_str(), ticks[1]["part"].as_str()), (Some("binding"), Some("channels_start")));
        let _ = std::fs::remove_file(path);
    }

    /// What goes on past its part, in the background, ticks no other part.
    #[test]
    fn a_tick_for_a_part_left_behind_is_not_said() {
        let (mut state, path) = writing("while");
        let installing = Phase::Booting { part: "channels_install" };
        state.say(installing.clone(), Instant::now());
        state.tick_detail_while(&installing, "built-in plugins 1/2 checked".into());
        state.say(Phase::Booting { part: "services" }, Instant::now());
        state.tick_detail_while(&installing, "built-in plugins 2/2 checked".into());
        assert_eq!(state.detail, None);
        let ticks: Vec<Value> = lines(&path).into_iter().filter(|line| line["kind"] == "tick").collect();
        assert_eq!(ticks.len(), 1, "{ticks:?}");
        assert_eq!(ticks[0]["detail"], "built-in plugins 1/2 checked");
        let _ = std::fs::remove_file(path);
    }

    #[cfg(unix)]
    /// The socket handed down is closed on exec as soon as it is kept,
    /// and taken once.
    #[test]
    fn the_clients_socket_is_closed_on_exec_and_taken_once() {
        let fd = std::net::TcpListener::bind("127.0.0.1:0").unwrap().into_raw_fd();
        // As the watchdog hands it down: open across exec.
        // SAFETY: fcntl on a descriptor this test owns.
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::fcntl(fd, libc::F_GETFD) & !libc::FD_CLOEXEC);
            assert_eq!(libc::fcntl(fd, libc::F_GETFD) & libc::FD_CLOEXEC, 0);
        }
        keep_clients_fd(fd);
        // SAFETY: as above.
        assert_ne!(unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC, 0);
        assert_eq!(take_clients_fd(), Some(fd));
        assert_eq!(take_clients_fd(), None);
        // SAFETY: the descriptor this test made.
        unsafe {
            libc::close(fd);
        }
    }

    /// On Windows the status pipe's handle is taken from its variable,
    /// which leaves the environment, and made not inheritable before it is
    /// held: nothing the hub starts keeps the watchdog's pipe open.
    #[cfg(windows)]
    #[test]
    fn the_status_handle_is_taken_once_and_never_inherited() {
        use std::io::Read;
        use std::os::windows::io::{AsRawHandle, IntoRawHandle};
        use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
        let (mut reader, writer) = std::io::pipe().unwrap();
        let handle = writer.into_raw_handle();
        // As the watchdog hands it down: inheritable.
        // SAFETY: a handle this test holds; only its inherit flag changes.
        assert_ne!(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }, 0);
        // SAFETY: the pipe's write handle, held by this test.
        assert!(unsafe { crate::win_os::is_inherited(handle) }.unwrap());
        let name = "PILL_HUB_TEST_STATUS_HANDLE";
        std::env::set_var(name, (handle as usize).to_string());
        let mut file = take_status_handle(name).expect("the handle");
        assert!(std::env::var_os(name).is_none(), "the variable left the environment");
        // SAFETY: the file's own handle, open.
        assert!(!unsafe { crate::win_os::is_inherited(file.as_raw_handle()) }.unwrap(), "never inherited");
        std::io::Write::write_all(&mut file, b"ok\n").unwrap();
        drop(file);
        let mut said = String::new();
        reader.read_to_string(&mut said).unwrap();
        assert_eq!(said, "ok\n");
        assert!(take_status_handle(name).is_none(), "taken once");
    }
}
