//! The hub on this machine: made on first launch, started under
//! `pill-watchdog`, waited for until `/healthz` says healthy, and this
//! machine paired with it once as a device. Stopped with SIGTERM on quit, so
//! the hub drains as it does under any service manager. The watchdog is
//! told the app's process id: if the app dies without quitting, the
//! watchdog stops the hub and its gateway by itself. A watchdog still
//! running for the same folder at launch is adopted while the app that
//! started it lives, else stopped, before a port is chosen.
//!
//! The programs are the app's sidecars, beside its own executable (Tauri
//! `externalBin`): `pill-hub`, `pill-node`, `pill-gateway`, `pill-watchdog`,
//! and the programs they start themselves, found beside them:
//! `pill-dictation-worker` (the hub's), `pill-shim` and `pill-printenv` (the
//! node's) and the built-in channel plugins' (`pill-sendblue`,
//! `pill-linq` and `pill-photon` for iMessage, `pill-whatsapp`,
//! `pill-telegram`). The web app the hub serves
//! and its built-in plugins are the app's resources (Tauri
//! `bundle.resources`: `app/` and `plugins/` in its resource folder),
//! handed to the hub as `PILL_HUB_APP` and `PILL_HUB_PLUGINS`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::control::{Access, TOKEN_ENV, URL_ENV};
use crate::device_token::{Token, TokenStore, LOCAL};

/// How long the hub gets to come up. Only a migration that keeps
/// advancing (its step or its ticks moving on `/healthz`) pushes it back:
/// a long migration is the watchdog's to judge, a hub that is silent,
/// stuck or crashing is not waited for.
pub const START_FOR: Duration = Duration::from_secs(180);
/// How long the hub gets to drain on quit (10 s), and its watchdog to stop
/// its gateway after it, before they are killed.
pub const DRAIN_FOR: Duration = Duration::from_secs(30);

/// The sidecars, as found beside the app, and the resources the hub serves
/// and loads.
#[derive(Clone, Debug)]
pub struct Programs {
    pub hub: PathBuf,
    pub node: Option<PathBuf>,
    pub gateway: Option<PathBuf>,
    pub watchdog: Option<PathBuf>,
    /// The web app the hub serves: `app/` in the app's resources, when it
    /// holds an `index.html`.
    pub app: Option<PathBuf>,
    /// The built-in plugins: `plugins/` in the app's resources.
    pub plugins: Option<PathBuf>,
    /// Where the hub hears of this app's own update and asks for its restart
    /// (`control`): none when no port could be had for it.
    pub control: Option<Access>,
}

impl Programs {
    pub fn beside_app() -> Result<Programs, String> {
        let dir = std::env::current_exe().map_err(|e| e.to_string())?.parent().map(Path::to_path_buf).ok_or("the app has no folder")?;
        Ok(Programs::in_dir(&dir))
    }

    pub fn in_dir(dir: &Path) -> Programs {
        let at = |name: &str| {
            let p = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            p.is_file().then_some(p)
        };
        Programs { hub: dir.join(format!("pill-hub{}", std::env::consts::EXE_SUFFIX)), node: at("pill-node"), gateway: at("pill-gateway"), watchdog: at("pill-watchdog"), app: None, plugins: None, control: None }
    }

    /// The app's resource folder (Tauri's `resource_dir`, on every OS): its
    /// `app/` when it holds an `index.html`, its `plugins/` when there is one.
    pub fn with_resources(mut self, resources: Option<&Path>) -> Programs {
        self.app = resources.map(|dir| dir.join("app")).filter(|app| app.join("index.html").is_file());
        self.plugins = resources.map(|dir| dir.join("plugins")).filter(|plugins| plugins.is_dir());
        self
    }

    /// The app's own control server, for the hub it starts.
    pub fn with_control(mut self, control: Option<Access>) -> Programs {
        self.control = control;
        self
    }
}

pub struct Running {
    pub port: u16,
    /// This computer's device token; None when it has none it could read or
    /// keep (`sign_in`), and the window opens at the app's sign-in page.
    pub token: Option<Token>,
    /// What the hub said of itself once it was healthy (`hub_self`): None
    /// when it could not be read, and then nothing that needs this
    /// machine's node is offered (Ruling 44).
    pub at_start: Option<HubSelf>,
    /// The start it came of, which holds the process this app started; None
    /// for a hub adopted from another copy of the app, which stops it.
    start: Option<Arc<Start>>,
}

/// Why a start gave up: Pill quits, or puts the version before back.
const TOLD_TO_STOP: &str = "the hub was told to stop while it started";

/// One start of the hub, and the process it started, from its spawn until it
/// is stopped: so a quit stops a hub that is not up yet as it does one that
/// is, whoever comes to it first.
#[derive(Default)]
struct Start {
    state: Mutex<StartState>,
    made: Condvar,
}

#[derive(Default)]
struct StartState {
    /// Told to stop: it starts nothing any more.
    stopped: bool,
    /// `pill-hub init` runs.
    making: bool,
    child: Option<Child>,
}

impl Start {
    fn state(&self) -> MutexGuard<'_, StartState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Held from here to the spawn: a stop comes before it, and nothing is
    /// started, or after, and finds what was.
    fn go_on(&self, quitting: &AtomicBool) -> Result<MutexGuard<'_, StartState>, String> {
        let state = self.state();
        if state.stopped || quitting.load(Ordering::SeqCst) {
            return Err(TOLD_TO_STOP.to_owned());
        }
        Ok(state)
    }

    /// Makes the hub (`init`). A stop meanwhile waits for it.
    fn make<T>(&self, quitting: &AtomicBool, init: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.go_on(quitting)?.making = true;
        let made = init();
        self.state().making = false;
        self.made.notify_all();
        made
    }

    fn spawn(&self, quitting: &AtomicBool, command: &mut Command) -> Result<(), String> {
        let mut state = self.go_on(quitting)?;
        state.child = Some(command.spawn().map_err(|e| format!("{}: {e}", command.get_program().display()))?);
        Ok(())
    }

    /// How the process it started ended, if it did by itself.
    fn ended(&self) -> Option<ExitStatus> {
        self.state().child.as_mut()?.try_wait().ok().flatten()
    }

    fn alive(&self) -> bool {
        self.state().child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// Stops what it started and waits while that drains; one that asks
    /// meanwhile waits too, and then finds nothing left to stop. An `init` is
    /// waited for, never cut: a hub made half way can be neither started nor
    /// made again.
    fn stop(&self) {
        let mut state = self.state();
        state.stopped = true;
        let (mut state, _) = self.made.wait_timeout_while(state, DRAIN_FOR, |state| state.making).unwrap_or_else(|e| e.into_inner());
        if let Some(mut child) = state.child.take() {
            stop_child(&mut child);
        }
    }
}

/// The app's starts of the hub, one after another: the last one, for a quit
/// to stop while the hub is not up yet ([`boot`]).
#[derive(Default)]
pub struct Starts(Mutex<Arc<Start>>);

impl Starts {
    fn last(&self) -> MutexGuard<'_, Arc<Start>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn begin(&self) -> Arc<Start> {
        let start = Arc::<Start>::default();
        *self.last() = start.clone();
        start
    }

    /// Stops the last start, and the hub it started; the next one is not told.
    pub fn stop(&self) {
        let last = self.last().clone();
        last.stop();
    }
}

/// What the hub on a port says of itself, for the host proof (Ruling 44):
/// its `hpk_` key (`/pill.json`), and whether this machine's node runs
/// under it now (`/healthz`'s `local_node`, while it serves).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubSelf {
    pub hub_key: String,
    pub local_node: bool,
}

impl HubSelf {
    /// Whether `now` is the hub `self` was, still serving with this
    /// machine's node: the same `hpk_` key, and its node running. Another
    /// hub, the watchdog holding the port while the hub starts again, or a
    /// program that took the port and does not say this hub's key is not.
    /// Not an authentication: the `hpk_` key is public (`/pill.json`), so
    /// a program that replays it and `local_node: true` passes this check.
    pub fn still_with_node(&self, now: &HubSelf) -> bool {
        self.local_node && now.local_node && !self.hub_key.is_empty() && now.hub_key == self.hub_key
    }
}

/// Reads `/healthz` (its status and body) and `/pill.json` (its body) into
/// what the hub says of itself: None unless it serves (healthy) and names
/// an `hpk_` key. A hub that does not say `local_node` runs none.
pub fn read_hub_self(health_status: Option<u16>, health_body: &str, pill_json: &str) -> Option<HubSelf> {
    if read_health(health_status, health_body) != Health::Healthy {
        return None;
    }
    let health = serde_json::from_str::<serde_json::Value>(health_body).ok()?;
    let ids = serde_json::from_str::<serde_json::Value>(pill_json).ok()?;
    let hub_key = ids["hub_key"].as_str().filter(|k| k.len() > 4 && k.starts_with("hpk_") && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))?;
    Some(HubSelf { hub_key: hub_key.to_owned(), local_node: health["local_node"] == true })
}

/// Asks the hub on `port` what it says of itself (`read_hub_self`).
pub fn hub_self(port: u16) -> Option<HubSelf> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).redirects(0).build();
    let get = |path: &str| match agent.get(&format!("http://127.0.0.1:{port}{path}")).call() {
        Ok(resp) => {
            let status = resp.status();
            Some((status, resp.into_string().ok()?))
        }
        Err(ureq::Error::Status(code, resp)) => Some((code, resp.into_string().unwrap_or_default())),
        Err(_) => None,
    };
    let (status, health) = get("/healthz")?;
    let (ids_status, ids) = get("/pill.json")?;
    if ids_status != 200 {
        return None;
    }
    read_hub_self(Some(status), &health, &ids)
}

/// A switch of a demo's or a test's hub, which turns off what asks for a
/// paired device (`crates/hub/src/socket.rs`): never handed on to the hub
/// this app starts, whatever the app itself was started with.
const DEMO_SEATS: &str = "PILL_HUB_DEMO_SEATS";

/// The environment the hub runs with, as `crates/hub/src/config.rs` reads it.
pub fn hub_env(data: &Path, port: u16, programs: &Programs) -> Vec<(String, String)> {
    let mut env = vec![
        ("PILL_HUB_DATA".to_owned(), data.join("hub").display().to_string()),
        ("PILL_HUB_CLIENTS".to_owned(), format!("127.0.0.1:{port}")),
        // The app updates the hub with itself: the hub does not.
        ("PILL_HUB_DESKTOP_MANAGED".to_owned(), "1".to_owned()),
    ];
    if let Some(node) = &programs.node {
        env.push(("PILL_HUB_LOCAL_NODE".to_owned(), node.display().to_string()));
    }
    if let Some(gateway) = &programs.gateway {
        env.push(("PILL_HUB_GATEWAY".to_owned(), gateway.display().to_string()));
    }
    if let Some(app) = &programs.app {
        env.push(("PILL_HUB_APP".to_owned(), app.display().to_string()));
    }
    if let Some(plugins) = &programs.plugins {
        env.push(("PILL_HUB_PLUGINS".to_owned(), plugins.display().to_string()));
    }
    if let Some(control) = &programs.control {
        env.extend(control.env());
    }
    env
}

/// What is started: the watchdog with the hub under it, or the hub alone in
/// a build that has no watchdog. `pill-watchdog -- <program> <args>` is the
/// watchdog's form for what it supervises; `--parent-pid` is this app.
pub fn supervised(programs: &Programs, parent: u32) -> (PathBuf, Vec<String>) {
    let hub = programs.hub.display().to_string();
    match &programs.watchdog {
        Some(watchdog) => (watchdog.clone(), vec!["--parent-pid".into(), parent.to_string(), "--".into(), hub, "run".into()]),
        None => (programs.hub.clone(), vec!["run".into()]),
    }
}

/// Where a hub that is not healthy yet says it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub phase: String,
    pub step: Option<u64>,
    /// How many lines the hub has said this run (the watchdog counts its
    /// ticks); None from a hub alone.
    pub lines: Option<u64>,
}

/// What `/healthz` said.
#[derive(Debug, PartialEq, Eq)]
pub enum Health {
    Healthy,
    /// Up and working its way there (booting, migrating, binding), or
    /// crashing under the watchdog.
    Busy(Progress),
    /// No answer.
    Silent,
}

pub fn read_health(status: Option<u16>, body: &str) -> Health {
    let value = serde_json::from_str::<serde_json::Value>(body).unwrap_or_default();
    let busy = || Progress { phase: value["phase"].as_str().unwrap_or_default().to_owned(), step: value["step"].as_u64(), lines: value["lines"].as_u64() };
    match status {
        Some(200) if value["ok"] == true && value["phase"].as_str().is_none_or(|p| p == "healthy") => Health::Healthy,
        Some(_) => Health::Busy(busy()),
        None => Health::Silent,
    }
}

/// Whether a hub moved on since it was last asked: only a migration
/// whose step or ticks went on (or a hub alone, which says no ticks)
/// counts.
pub fn advanced(before: Option<&Progress>, now: &Progress) -> bool {
    if now.phase != "migrating_schema" {
        return false;
    }
    match before {
        _ if now.step.is_none() && now.lines.is_none() => true,
        Some(before) => before.phase != now.phase || before.step != now.step || before.lines != now.lines,
        None => true,
    }
}

pub fn health(port: u16) -> Health {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
    match agent.get(&format!("http://127.0.0.1:{port}/healthz")).call() {
        Ok(resp) => {
            let status = resp.status();
            read_health(Some(status), &resp.into_string().unwrap_or_default())
        }
        Err(ureq::Error::Status(code, resp)) => read_health(Some(code), &resp.into_string().unwrap_or_default()),
        Err(_) => Health::Silent,
    }
}

fn log_file(data: &Path) -> Result<std::fs::File, String> {
    let dir = data.join("logs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::OpenOptions::new().create(true).append(true).open(dir.join("hub.log")).map_err(|e| e.to_string())
}

/// Says a line of the app's, `pill-desktop: ` before it, on stderr and in
/// `logs/hub.log` beside the hub's own lines: a Finder or Dock launch on
/// macOS drops stderr, so only the log keeps it. Never a value: no key,
/// proof, token or body is ever in `line`. Its text and line end go in one
/// append, so the app's own lines stay whole against each other; the hub and
/// the watchdog write a line of theirs in pieces, and one of the app's can
/// land between them.
pub fn say(data: &Path, line: &str) {
    eprintln!("pill-desktop: {line}");
    if let Ok(mut file) = log_file(data) {
        let _ = file.write_all(format!("pill-desktop: {line}\n").as_bytes());
    }
}

/// `program` (the hub, or its watchdog) with `env` over this app's own
/// variables, less what names the AppImage it runs from and every entry of a
/// list that lies in its mount: the hub and its node start the desktop's own
/// programs, which may fail with the AppImage's libraries, and agents' shells.
/// What `AppRun` sets that is no such path (`GTK_THEME`,
/// `PYTHONDONTWRITEBYTECODE`) may still be there. Pill's own programs need
/// nothing of the mount from it: each finds what it ships with from where it
/// lies itself (`pill-vm-krun` its libkrun by its rpath), and `env` names the
/// rest by whole paths, in the mount as they are.
fn own_program(program: &Path, env: &[(String, String)]) -> Command {
    let mut command = Command::new(program);
    crate::update::drop_mount(&mut command, &crate::update::ThisProcess::now());
    // This launch's alone, given in `env`: never what the app was itself started with.
    command.env_remove(URL_ENV).env_remove(TOKEN_ENV);
    command.envs(env.iter().map(|(k, v)| (k, v))).env_remove(DEMO_SEATS);
    command
}

fn run_once(program: &Path, args: &[&str], env: &[(String, String)], data: &Path) -> Result<String, String> {
    let mut command = own_program(program, env);
    // The hub that runs is given the app's control server, no other program.
    command.env_remove(URL_ENV).env_remove(TOKEN_ENV);
    // No console window flashes up for `init` or `device`.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, crate::win_os::CREATE_NO_WINDOW);
    let out = command
        .args(args)
        .stdin(Stdio::null())
        .stderr(log_file(data)?)
        .output()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        let why = refusal(&said).map(|why| format!(": {why}")).unwrap_or_default();
        return Err(format!("{} {} failed ({}){why}", program.display(), args.first().unwrap_or(&""), out.status));
    }
    Ok(said)
}

/// Why the hub refused, from the JSON line its program printed.
fn refusal(out: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(out.lines().rev().find(|l| l.trim_start().starts_with('{'))?).ok()?;
    v["error"].as_str().map(str::to_owned)
}

/// Whether no device has its access to the hub any more, from `pill-hub get
/// rows` of its devices: the owner reset them (`pill-hub reset-devices`), so
/// a token kept here is nobody's. False for an answer that is not one.
fn none_paired(out: &str) -> bool {
    let answer: serde_json::Value = serde_json::from_str(out.trim()).unwrap_or_default();
    answer["ok"] == true && answer["result"].as_array().is_some_and(|rows| rows.iter().all(|row| row["row"]["revoked"] == true))
}

/// The name this machine goes by.
pub fn machine_name() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is ours and its length is passed.
        if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0 {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
            let name = String::from_utf8_lossy(&buf[..end]).trim().trim_end_matches(".local").to_owned();
            if !name.is_empty() {
                return name;
            }
        }
    }
    std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "Desktop".into())
}

fn owner_name() -> String {
    ["USER", "USERNAME", "LOGNAME"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty())).unwrap_or_else(|| "Me".into())
}

/// The device token's JSON line from `pill-hub device`.
pub fn read_token(out: &str) -> Option<Token> {
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{'))?;
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    (v["ok"] == true).then(|| v["token"].as_str().map(|token| Token::new(token.to_owned()))).flatten().filter(|t| !t.is_empty())
}

/// Windows: owner-only from its first moment (`pill-platform`'s access
/// list), flushed and put in place in one step (`ReplaceFileW`).
#[cfg(windows)]
pub(crate) fn write_secret(path: &Path, text: &str) -> Result<(), String> {
    crate::win_os::write_private_atomic(path, text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub(crate) fn write_secret(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
        // One a write cut off left there keeps the mode it had.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        }
        file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Makes the hub on first launch, starts it, waits for it, pairs this
/// machine once. `data` is the app's data folder. Gives up, with what it
/// started stopped, once `quitting` is set or `starts` is told to stop.
pub fn boot(data: &Path, programs: &Programs, starts: &Starts, quitting: &AtomicBool) -> Result<Running, String> {
    let start = starts.begin();
    if !programs.hub.is_file() {
        return Err(format!("{} is missing", programs.hub.display()));
    }
    std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
    let adopted = match existing(data) {
        Existing::Adopt(port) => Some(port),
        Existing::None => None,
    };
    let port = match adopted {
        Some(port) => port,
        None => crate::port::pick(data)?,
    };
    let env = hub_env(data, port, programs);
    let hub_data = data.join("hub");
    if adopted.is_none() && !hub_data.join("owner").is_file() {
        start.make(quitting, || run_once(&programs.hub, &["init", "--workspace", "Pill", "--owner", &owner_name()], &env, data))?;
    }
    if adopted.is_none() {
        let (program, args) = supervised(programs, std::process::id());
        let log = log_file(data)?;
        let mut command = own_program(&program, &env);
        // A hidden console of its own, in a process group of its own:
        // the watchdog passes Ctrl+Break on to the hub in it, and is
        // sent one itself to stop ([`stop_child`]).
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, crate::win_os::CREATE_NO_WINDOW | crate::win_os::CREATE_NEW_PROCESS_GROUP);
        command.args(&args).stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        start.spawn(quitting, &mut command)?;
    }
    // Told to stop: what it started has been stopped once this answers.
    let given_up = || {
        let told = start.go_on(quitting).err();
        if told.is_some() {
            start.stop();
        }
        told
    };
    let mut moved = Instant::now();
    let mut seen: Option<Progress> = None;
    loop {
        if let Some(why) = given_up() {
            return Err(why);
        }
        if let Some(status) = start.ended() {
            return Err(format!("the hub stopped ({status})"));
        }
        match health(port) {
            Health::Healthy => break,
            Health::Busy(now) => {
                if advanced(seen.as_ref(), &now) {
                    moved = Instant::now();
                }
                seen = Some(now);
            }
            Health::Silent => {}
        }
        if moved.elapsed() > START_FOR {
            start.stop();
            let said = seen.map(|p| format!(" (last said: {})", p.phase)).unwrap_or_default();
            return Err(format!("the hub did not come up on port {port} in {} s{said}", START_FOR.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if let Some(why) = given_up() {
        return Err(why);
    }
    // Without it the hub stays up, for every other device it lets in, and
    // the window opens at the app's sign-in page.
    let token = match sign_in(data, programs, &env) {
        Ok(token) => Some(token),
        Err(why) => {
            say(data, &format!("this computer is not signed in, and Pill opens at its sign-in page: {why}"));
            None
        }
    };
    let at_start = hub_self(port);
    // Fails closed, and says so once (never the key, the proof or a body):
    // with no `at_start`, or none with this machine's node, no page is
    // offered this machine's host proof until Pill is opened again (this
    // is read only here, at launch or the failure page's retry, never when
    // the watchdog starts the hub again).
    match &at_start {
        None => say(data, &format!("the hub on port {port} did not say which hub it is once healthy; no page is offered this machine's host proof until Pill is opened again")),
        Some(said) if !said.local_node => say(data, &format!("the hub on port {port} runs no node of this machine; no page is offered this machine's host proof until Pill is opened again")),
        Some(_) => {}
    }
    if let Some(why) = given_up() {
        return Err(why);
    }
    Ok(Running { port, token, at_start, start: adopted.is_none().then_some(start) })
}

/// This computer's device token: the one kept (`device_token`), or a new
/// one, for which the hub pairs this computer. The hub does that for the
/// first device alone: once one is paired, the rest are let in by a pairing
/// link, approved on a paired device or in the hub's own terminal. So none
/// is made that could not be kept, nor while the store cannot say whether it
/// holds one: unlocked, the next launch signs in by itself.
fn sign_in(data: &Path, programs: &Programs, env: &[(String, String)]) -> Result<Token, String> {
    let store = crate::device_token::native(data, LOCAL);
    sign_in_with(data, store.as_deref(), programs, env)
}

fn sign_in_with(data: &Path, store: Option<&dyn TokenStore>, programs: &Programs, env: &[(String, String)]) -> Result<Token, String> {
    let line = |line: &str| say(data, line);
    let kept = crate::device_token::find(data, LOCAL, store, &line);
    let reset = || run_once(&programs.hub, &["get", "rows", r#"{"kind":"device"}"#], env, data).is_ok_and(|out| none_paired(&out));
    if let Some(token) = kept.token.as_ref().filter(|_| !reset()) {
        return Ok(token.clone());
    }
    let unlock = |why: String| format!("{why}. Unlock it and open Pill again, or set PILL_KEYCHAIN=0 to keep the sign-in in a file of its owner's alone");
    if let Some(unread) = kept.unread {
        return Err(unlock(unread));
    }
    crate::device_token::ready(data, store).map_err(unlock)?;
    let name = machine_name();
    let pair = |more: &[&str]| run_once(&programs.hub, &[&["device", name.as_str()], more].concat(), env, data).and_then(|out| read_token(&out).ok_or_else(|| "pill-hub device printed no token".to_owned()));
    // Linked to this computer's node, where the hub has said which it is, so
    // the two are told as one: active while either is. A node the hub no
    // longer takes never keeps this computer from signing in.
    let paired = match crate::host_proof::read_local_node_id(data) {
        Some(node) => pair(&["--node", &node]).or_else(|_| pair(&[])),
        None => pair(&[]),
    };
    match (paired, kept.token) {
        (Ok(token), _) => {
            // Tried just now, so this is rare (a full disk, a store locked
            // since): the token still opens this window, and another device
            // can be paired in it.
            if let Err(why) = crate::device_token::keep(data, LOCAL, store, &token, &line) {
                say(data, &format!("this computer's device token could not be kept, and is good until Pill quits. Pair another device before then, or stop the hub after and run `pill-hub reset-devices`: {why}"));
            }
            Ok(token)
        }
        // Not paired anew: the window opens with the one there is.
        (Err(why), Some(token)) => {
            say(data, &format!("this computer was not paired again: {why}"));
            Ok(token)
        }
        (Err(why), None) => Err(format!("this computer's sign-in was not found. {why}")),
    }
}

fn stop_child(child: &mut Child) {
    // Ended by itself, and so waited for: its id may be another's by now.
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }
    #[cfg(any(unix, windows))]
    {
        // Not asked (on Windows, a console that could not be joined): no
        // drain to wait for; killed at once.
        if ask_to_stop(child.id() as i32) {
            let until = Instant::now() + DRAIN_FOR;
            while Instant::now() < until {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Running {
    /// SIGTERM, then a wait while the hub drains; killed only past it. An
    /// adopted hub is left to the app that started it.
    pub fn stop(self) {
        if let Some(start) = &self.start {
            start.stop();
        }
    }

    /// Whether the process this app started is still running: the
    /// watchdog when there is one (the hub runs under it, and may be
    /// starting again while it does), else the hub itself. Always true
    /// for a hub adopted from another copy of the app, which this app did
    /// not start. It says nothing of which program answers the port now:
    /// what needs that asks the port itself (`hub_self`).
    pub fn alive(&mut self) -> bool {
        self.start.as_ref().is_none_or(|start| start.alive())
    }
}

/// A watchdog found running for the hub's folder at launch.
#[derive(Debug, PartialEq, Eq)]
pub enum Existing {
    /// None, or one that was stopped.
    None,
    /// Another copy of this app runs it: its port is used.
    Adopt(u16),
}

/// What `<hub>/watchdog.json` says: the watchdog's process, its address,
/// and the app that started it.
pub fn read_watchdog(text: &str) -> Option<(i32, u16, Option<i32>)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let pid = v["pid"].as_i64().filter(|p| *p > 1)? as i32;
    let port = v["clients"].as_str()?.rsplit_once(':')?.1.parse().ok()?;
    Some((pid, port, v["parent"].as_i64().map(|p| p as i32)))
}

#[cfg(unix)]
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[cfg(windows)]
fn alive(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(crate::win_os::alive)
}

/// Asks the watchdog (or a hub started bare) to stop and drain: SIGTERM,
/// or on Windows Ctrl+Break to its process group.
/// Says whether it was asked: always on Unix; on Windows, false when its
/// console could not be joined (the caller kills it, with no drain to wait
/// for).
#[cfg(unix)]
fn ask_to_stop(pid: i32) -> bool {
    // SAFETY: a signal to the process this app started and has not waited
    // for, so its id is still its own.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    true
}

/// On Windows only the child [`boot`] started, which leads a process group
/// of its own (`CREATE_NEW_PROCESS_GROUP`): its console's other processes
/// are not checked, as the send reaches its group alone.
#[cfg(windows)]
fn ask_to_stop(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(crate::win_os::ctrl_break)
}

/// [`ask_to_stop`] for the watchdog `watchdog.json` names, a process this
/// app did not start: only while it still runs `pill-watchdog` (its id may be
/// another program's by now, or the file may say anything). On Windows that is
/// read on a handle held across the send, on Unix by [`signal_watchdog`].
#[cfg(unix)]
fn ask_to_stop_watchdog(pid: i32) -> bool {
    signal_watchdog(pid, libc::SIGTERM)
}

/// The watchdog's program: the only one not started here that is ever signalled.
#[cfg(unix)]
const WATCHDOG_PROGRAM: &str = "pill-watchdog";

/// Sends `signal` to `pid` only while it runs `pill-watchdog`, and says
/// whether it was sent. The process itself is held (a pidfd, taken before its
/// program is read), so an id given to another process meanwhile is never hit.
/// A kernel with none (before 5.3) reads the program right before the send.
#[cfg(target_os = "linux")]
fn signal_watchdog(pid: i32, signal: libc::c_int) -> bool {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // Never a group (0, negative) nor init.
    if pid <= 1 {
        return false;
    }
    // SAFETY: pidfd_open takes an id and no flags; what it gives is a new descriptor, owned here alone.
    let held = unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd as i32))
    };
    if program_of(pid).as_deref() != Some(WATCHDOG_PROGRAM) {
        return false;
    }
    // SAFETY: a signal to the process held, or to the one id just read to be the watchdog's.
    unsafe {
        match held {
            Some(process) => libc::syscall(libc::SYS_pidfd_send_signal, process.as_raw_fd(), signal, std::ptr::null::<libc::siginfo_t>(), 0) == 0,
            None => libc::kill(pid, signal) == 0,
        }
    }
}

/// Sends `signal` to `pid` only while it runs `pill-watchdog`, read right
/// before the send, and says whether it was sent.
#[cfg(all(unix, not(target_os = "linux")))]
fn signal_watchdog(pid: i32, signal: libc::c_int) -> bool {
    // Never a group (0, negative) nor init.
    // SAFETY: a signal to the one process just read to be the watchdog.
    pid > 1 && program_of(pid).as_deref() == Some(WATCHDOG_PROGRAM) && unsafe { libc::kill(pid, signal) == 0 }
}

/// The name of the program file `pid` runs, if it can be read (this user's processes alone).
#[cfg(target_os = "linux")]
fn program_of(pid: i32) -> Option<String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let name = exe.file_name()?.to_str()?;
    // The kernel's own words for a file replaced since it started (an update).
    Some(name.strip_suffix(" (deleted)").unwrap_or(name).to_owned())
}

#[cfg(target_os = "macos")]
fn program_of(pid: i32) -> Option<String> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is ours and its size is passed; the answer is the bytes written.
    let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(len).ok().filter(|len| *len > 0)?);
    Path::new(std::str::from_utf8(&path).ok()?).file_name()?.to_str().map(str::to_owned)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn program_of(_pid: i32) -> Option<String> {
    None
}

#[cfg(windows)]
fn ask_to_stop_watchdog(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(|pid| crate::win_os::ctrl_break_if(pid, crate::win_os::WATCHDOG_PROGRAM))
}

/// Kills the watchdog past its drain, once its program is read again as
/// `pill-watchdog`: SIGKILL ([`signal_watchdog`]), or on Windows a
/// `TerminateProcess` on the handle it was read on.
#[cfg(unix)]
fn kill_watchdog(pid: i32) {
    signal_watchdog(pid, libc::SIGKILL);
}

#[cfg(windows)]
fn kill_watchdog(pid: i32) {
    if let Ok(pid) = u32::try_from(pid) {
        crate::win_os::terminate_if(pid, crate::win_os::WATCHDOG_PROGRAM);
    }
}

/// Whether a watchdog holds `<hub>/watchdog.lock` now.
#[cfg(unix)]
fn locked(hub_data: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).open(hub_data.join("watchdog.lock")) else { return false };
    // SAFETY: flock on a descriptor this process owns; released at once.
    unsafe {
        if libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 {
            libc::flock(file.as_raw_fd(), libc::LOCK_UN);
            return false;
        }
    }
    true
}

/// Whether a watchdog holds `<hub>/watchdog.lock` now (`LockFileEx`, as
/// its own `try_lock` takes it). The lock file opened as itself: a link or
/// a folder in its place holds nothing.
#[cfg(windows)]
fn locked(hub_data: &Path) -> bool {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    let Ok(file) = crate::win_os::no_follow(&mut options).open(hub_data.join("watchdog.lock")) else { return false };
    if crate::win_os::is_link_or_dir(&file) {
        return false;
    }
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => false,
    }
}

/// A watchdog still running for this hub's folder: one left by an app
/// that did not quit (it stops itself when it sees that; it is stopped
/// here if it has not yet), or one another copy of the app runs, which is
/// adopted. A stale `watchdog.json` is removed. `data` is the app's data
/// folder, the hub's own `hub` in it.
#[cfg(any(unix, windows))]
pub fn existing(data: &Path) -> Existing {
    let hub_data = &data.join("hub");
    let file = hub_data.join("watchdog.json");
    let Some((pid, port, parent)) = std::fs::read_to_string(&file).ok().as_deref().and_then(read_watchdog) else { return Existing::None };
    if !locked(hub_data) {
        let _ = std::fs::remove_file(&file);
        return Existing::None;
    }
    let ours = std::process::id() as i32;
    if parent.is_some_and(|p| p != ours && alive(p)) && health(port) != Health::Silent {
        return Existing::Adopt(port);
    }
    say(data, &format!("stopping the hub left running (watchdog {pid})"));
    // Not asked (not the watchdog's program, or on Windows a console that
    // could not be joined): no drain to wait for.
    if ask_to_stop_watchdog(pid) {
        let until = Instant::now() + DRAIN_FOR + Duration::from_secs(10);
        while locked(hub_data) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if locked(hub_data) && alive(pid) {
        kill_watchdog(pid);
        let until = Instant::now() + Duration::from_secs(5);
        while locked(hub_data) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Existing::None
}

#[cfg(not(any(unix, windows)))]
pub fn existing(_data: &Path) -> Existing {
    Existing::None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy(phase: &str, step: Option<u64>, lines: Option<u64>) -> Progress {
        Progress { phase: phase.into(), step, lines }
    }

    #[test]
    fn healthz_is_healthy_only_on_200_ok_healthy() {
        assert_eq!(read_health(Some(200), r#"{"ok":true,"phase":"healthy","version":"0.2.0"}"#), Health::Healthy);
        assert_eq!(read_health(Some(200), r#"{"ok":true}"#), Health::Healthy);
        assert_eq!(read_health(Some(200), r#"{"ok":true,"phase":"migrating_schema"}"#), Health::Busy(busy("migrating_schema", None, None)));
        assert_eq!(read_health(Some(503), r#"{"ok":false,"phase":"booting"}"#), Health::Busy(busy("booting", None, None)));
        assert_eq!(read_health(Some(200), "<html>"), Health::Busy(Progress::default()));
        assert_eq!(read_health(None, ""), Health::Silent);
        let held = r#"{"ok":false,"phase":"crashed","step":null,"total":null,"lines":0,"holding":true,"crash_count":2,"last_exit":"exit 1"}"#;
        assert_eq!(read_health(Some(503), held), Health::Busy(busy("crashed", None, Some(0))));
    }

    #[test]
    fn a_line_said_is_kept_in_the_log_after_the_hubs_own() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-say-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // No `logs` folder yet: made for the line.
        say(&dir, "the hub on port 4100 runs no node of this machine");
        let log = dir.join("logs").join("hub.log");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "pill-desktop: the hub on port 4100 runs no node of this machine\n");
        // Appended after what the hub wrote, never over it.
        std::fs::write(&log, "pill-hub: healthy\n").unwrap();
        say(&dir, "a second line");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "pill-hub: healthy\npill-desktop: a second line\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each line is one append: the app's own lines, said at once through
    /// files opened apart, never land inside one another.
    #[test]
    fn lines_said_at_once_are_each_kept_whole() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-say-at-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::thread::scope(|scope| {
            for who in 0..8 {
                let dir = &dir;
                scope.spawn(move || (0..100).for_each(|n| say(dir, &format!("line {n} of {who}"))));
            }
        });
        let log = std::fs::read_to_string(dir.join("logs").join("hub.log")).unwrap();
        let mut kept: Vec<&str> = log.lines().collect();
        kept.sort_unstable();
        let mut said: Vec<String> = (0..8).flat_map(|who| (0..100).map(move |n| format!("pill-desktop: line {n} of {who}"))).collect();
        said.sort_unstable();
        assert_eq!(kept, said);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_the_hub_says_of_itself() {
        const KEY: &str = r#"{"url":"/","hub_key":"hpk_0123456789abcdef0123"}"#;
        let healthy = |node: &str| format!(r#"{{"ok":true,"phase":"healthy","version":"0.4.0"{node}}}"#);
        let with = read_hub_self(Some(200), &healthy(r#","local_node":true"#), KEY).unwrap();
        assert_eq!(with, HubSelf { hub_key: "hpk_0123456789abcdef0123".into(), local_node: true });
        assert!(!read_hub_self(Some(200), &healthy(r#","local_node":false"#), KEY).unwrap().local_node);
        // A hub from before `local_node`, or one that says it otherwise, runs none.
        for node in ["", r#","local_node":"true""#, r#","local_node":1"#, r#","local_node":null"#] {
            assert!(!read_hub_self(Some(200), &healthy(node), KEY).unwrap().local_node, "{node}");
        }
        // Not serving: starting, held by the watchdog, silent, not JSON.
        let held = r#"{"ok":false,"phase":"crashed","holding":true,"local_node":true}"#;
        for (status, body) in [(Some(503), held), (Some(503), r#"{"ok":false,"phase":"booting","local_node":true}"#), (None, ""), (Some(200), "<html>")] {
            assert_eq!(read_hub_self(status, body, KEY), None, "{body}");
        }
        // No `hpk_` key it can be told by.
        for ids in [r#"{"url":"/"}"#, r#"{"hub_key":""}"#, r#"{"hub_key":"hpk_"}"#, r#"{"hub_key":"xyz_0123"}"#, r#"{"hub_key":7}"#, r#"{"hub_key":"hpk_a"b"}"#, "<html>"] {
            assert_eq!(read_hub_self(Some(200), &healthy(r#","local_node":true"#), ids), None, "{ids}");
        }
    }

    #[test]
    fn the_hub_is_still_the_one_with_this_machines_node_only_by_its_key_and_its_node() {
        let hub = |key: &str, node| HubSelf { hub_key: key.into(), local_node: node };
        let start = hub("hpk_a", true);
        assert!(start.still_with_node(&hub("hpk_a", true)));
        assert!(!start.still_with_node(&hub("hpk_b", true)), "another hub on the port");
        assert!(!start.still_with_node(&hub("hpk_a", false)), "its node stopped (a demotion)");
        assert!(!hub("hpk_a", false).still_with_node(&hub("hpk_a", true)), "none when it started");
        assert!(!hub("", true).still_with_node(&hub("", true)), "no key");
    }

    #[test]
    fn only_a_migration_that_moves_pushes_the_start_back() {
        let m = |step, lines| busy("migrating_schema", Some(step), Some(lines));
        assert!(advanced(None, &m(1, 4)));
        assert!(advanced(Some(&m(1, 4)), &m(1, 5)), "a tick");
        assert!(advanced(Some(&m(1, 4)), &m(2, 4)), "a step");
        assert!(!advanced(Some(&m(1, 4)), &m(1, 4)), "stuck");
        assert!(!advanced(None, &busy("booting", None, Some(1))));
        assert!(!advanced(Some(&busy("booting", None, Some(1))), &busy("crashed", None, Some(0))));
        assert!(!advanced(None, &busy("binding", None, Some(9))));
        // A hub alone says no ticks: a migration is taken at its word.
        assert!(advanced(Some(&busy("migrating_schema", None, None)), &busy("migrating_schema", None, None)));
    }

    #[test]
    fn the_watchdog_file_is_read() {
        assert_eq!(read_watchdog(r#"{"pid":4242,"clients":"127.0.0.1:7421","parent":99,"at":1}"#), Some((4242, 7421, Some(99))));
        assert_eq!(read_watchdog(r#"{"pid":4242,"clients":"127.0.0.1:7421","parent":null}"#), Some((4242, 7421, None)));
        assert_eq!(read_watchdog(r#"{"pid":1,"clients":"127.0.0.1:7421"}"#), None);
        assert_eq!(read_watchdog("nonsense"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_stale_watchdog_file_is_cleared_and_a_live_orphan_is_stopped() {
        let data = std::env::temp_dir().join(format!("pill-desktop-existing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let dir = data.join("hub");
        let log = data.join("logs").join("hub.log");
        std::fs::create_dir_all(&dir).unwrap();
        // Nothing holds the lock: the file is stale.
        std::fs::write(dir.join("watchdog.lock"), "").unwrap();
        std::fs::write(dir.join("watchdog.json"), r#"{"pid":999999,"clients":"127.0.0.1:1","parent":null}"#).unwrap();
        assert_eq!(existing(&data), Existing::None);
        assert!(!dir.join("watchdog.json").exists());
        assert!(!log.exists(), "nothing was stopped, so nothing is said");
        // A live holder whose app is gone: stopped, and only when it runs the
        // watchdog's program (here a shell under its name). Its trap is set
        // before it takes the lock: it may be told to stop as soon as the lock
        // is seen.
        let script = format!("trap 'exit 0' TERM; exec 9>>'{}'; flock -x 9; while :; do sleep 0.05; done", dir.join("watchdog.lock").display());
        if std::process::Command::new("sh").args(["-c", "command -v flock"]).output().is_ok_and(|o| o.status.success()) {
            let shell = std::fs::canonicalize("/bin/sh").unwrap();
            let program = data.join("pill-watchdog");
            assert!(std::process::Command::new("cp").arg(&shell).arg(&program).status().unwrap().success());
            let mut holder = std::process::Command::new(&program).args(["-c", &script]).spawn().unwrap();
            let until = Instant::now() + Duration::from_secs(5);
            while !locked(&dir) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(locked(&dir));
            std::fs::write(dir.join("watchdog.json"), format!(r#"{{"pid":{},"clients":"127.0.0.1:1","parent":999999}}"#, holder.id())).unwrap();
            assert_eq!(existing(&data), Existing::None);
            assert!(holder.wait().unwrap().success(), "it was told to stop");
            assert!(!locked(&dir));
            assert_eq!(std::fs::read_to_string(&log).unwrap(), format!("pill-desktop: stopping the hub left running (watchdog {})\n", holder.id()));
        }
        std::fs::remove_dir_all(&data).unwrap();
    }

    /// The id `watchdog.json` gives may be any process's by now: one that does
    /// not run the watchdog's program is never signalled, whatever it holds.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_process_that_is_not_the_watchdog_is_never_signalled() {
        let mut other = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = other.id() as i32;
        let until = Instant::now() + Duration::from_secs(5);
        while program_of(pid).is_none_or(|name| name.starts_with("pill_desktop")) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(program_of(pid).as_deref(), Some(WATCHDOG_PROGRAM));
        assert!(!ask_to_stop_watchdog(pid));
        kill_watchdog(pid);
        std::thread::sleep(Duration::from_millis(100));
        assert!(matches!(other.try_wait(), Ok(None)), "still running");
        other.kill().unwrap();
        other.wait().unwrap();
        // Gone, a group, every process, init, this app itself.
        for pid in [pid, 0, -1, -pid, 1, std::process::id() as i32] {
            assert!(!signal_watchdog(pid, 0), "{pid}");
        }
    }

    #[test]
    fn the_hub_runs_under_the_watchdog_when_there_is_one() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-progs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Programs::in_dir(&dir);
        assert!(p.watchdog.is_none());
        assert_eq!(supervised(&p, 77).1, vec!["run".to_owned()]);
        std::fs::write(dir.join(format!("pill-watchdog{}", std::env::consts::EXE_SUFFIX)), b"").unwrap();
        std::fs::write(dir.join(format!("pill-node{}", std::env::consts::EXE_SUFFIX)), b"").unwrap();
        let p = Programs::in_dir(&dir);
        let (program, args) = supervised(&p, 77);
        assert!(program.ends_with(format!("pill-watchdog{}", std::env::consts::EXE_SUFFIX)));
        assert_eq!(args, vec!["--parent-pid".to_owned(), "77".to_owned(), "--".to_owned(), p.hub.display().to_string(), "run".to_owned()]);
        let env = hub_env(Path::new("/data"), 7420, &p);
        assert!(env.contains(&("PILL_HUB_CLIENTS".into(), "127.0.0.1:7420".into())));
        assert!(env.iter().any(|(k, v)| k == "PILL_HUB_DATA" && v.ends_with("hub")));
        assert!(env.iter().any(|(k, _)| k == "PILL_HUB_LOCAL_NODE"));
        assert!(env.contains(&("PILL_HUB_DESKTOP_MANAGED".into(), "1".into())));
        assert!(!env.iter().any(|(k, _)| k == "PILL_HUB_APP" || k == "PILL_HUB_PLUGINS"), "no resources given: the hub looks near itself");
        assert!(!env.iter().any(|(k, _)| k == URL_ENV || k == TOKEN_ENV), "no control server: none is named");
        // The app's own control server, for the hub that runs and no program run once.
        let control = crate::control::bind().unwrap().access();
        let with = p.clone().with_control(Some(control.clone()));
        let env = hub_env(Path::new("/data"), 7420, &with);
        assert!(control.env().iter().all(|given| env.contains(given)));
        let given = |command: &Command, name: &str| command.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| v).is_some();
        let hub = own_program(&with.hub, &env);
        assert!(given(&hub, URL_ENV) && given(&hub, TOKEN_ENV));
        let bare = own_program(&with.hub, &hub_env(Path::new("/data"), 7420, &p));
        assert!(!given(&bare, URL_ENV) && !given(&bare, TOKEN_ENV));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_apps_resources_give_the_hub_its_web_app_and_plugins() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-resources-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let resources = dir.join("Resources");
        std::fs::create_dir_all(&resources).unwrap();
        let env_of = |p: &Programs| hub_env(Path::new("/data"), 7420, p);
        let has = |env: &[(String, String)], key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());

        // An empty resource folder, or none: nothing is passed.
        let p = Programs::in_dir(&dir).with_resources(Some(&resources));
        assert_eq!((p.app.as_ref(), p.plugins.as_ref()), (None, None));
        assert_eq!(has(&env_of(&p), "PILL_HUB_APP"), None);
        let p = Programs::in_dir(&dir).with_resources(None);
        assert_eq!((p.app.as_ref(), p.plugins.as_ref()), (None, None));

        // An app/ with no index.html is no app; plugins/ is a folder of plugins.
        std::fs::create_dir_all(resources.join("app")).unwrap();
        std::fs::create_dir_all(resources.join("plugins/sendblue")).unwrap();
        let p = Programs::in_dir(&dir).with_resources(Some(&resources));
        assert_eq!(has(&env_of(&p), "PILL_HUB_APP"), None);
        assert_eq!(has(&env_of(&p), "PILL_HUB_PLUGINS"), Some(resources.join("plugins").display().to_string()));

        // The built app: both handed to the hub.
        std::fs::write(resources.join("app/index.html"), b"<html>").unwrap();
        let p = Programs::in_dir(&dir).with_resources(Some(&resources));
        let env = env_of(&p);
        assert_eq!(has(&env, "PILL_HUB_APP"), Some(resources.join("app").display().to_string()));
        assert_eq!(has(&env, "PILL_HUB_PLUGINS"), Some(resources.join("plugins").display().to_string()));
        assert!(env.contains(&("PILL_HUB_CLIENTS".into(), "127.0.0.1:7420".into())), "the rest is as before");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_token_is_read_from_pill_hub_device() {
        assert_eq!(read_token("{\"ok\":true,\"device\":\"d1\",\"token\":\"ab12\"}\n").as_ref().map(|token| token.as_str()), Some("ab12"));
        assert_eq!(read_token("{\"ok\":false,\"error\":\"x\"}"), None);
        assert_eq!(read_token("noise"), None);
    }

    #[test]
    fn a_refusal_is_said_in_the_hubs_words() {
        assert_eq!(refusal("{\"ok\":false,\"error\":\"a device is already paired\"}\n").as_deref(), Some("a device is already paired"));
        assert_eq!(refusal("noise"), None);
        assert_eq!(refusal("{\"ok\":true}"), None);
    }

    #[test]
    fn a_kept_token_is_nobodys_only_once_every_device_was_reset() {
        assert!(none_paired(r#"{"ok":true,"result":[]}"#));
        assert!(none_paired(r#"{"ok":true,"result":[{"kind":"device","row":{"revoked":true}}]}"#));
        assert!(!none_paired(r#"{"ok":true,"result":[{"kind":"device","row":{"revoked":true}},{"kind":"device","row":{"revoked":false}}]}"#));
        // Not said to be revoked, not an answer: the token is kept.
        for odd in [r#"{"ok":true,"result":[{"kind":"device","row":{}}]}"#, r#"{"ok":false,"error":"x"}"#, r#"{"ok":true}"#, "", "noise"] {
            assert!(!none_paired(odd), "{odd}");
        }
    }

    /// A stand-in `pill-hub` for [`sign_in`]: `get rows` answers `rows`,
    /// `device` answers `device`, each run noted in `ran`, its words whole in
    /// `words`.
    #[cfg(unix)]
    fn stand_in_hub(name: &str, rows: &str, device: &str) -> (PathBuf, Programs) {
        let dir = std::env::temp_dir().join(format!("pill-desktop-sign-in-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hub = dir.join("pill-hub");
        let script = format!("#!/bin/sh\necho \"$1\" >>'{0}/ran'\necho \"$*\" >>'{0}/words'\ncase \"$1\" in get) echo '{rows}' ;; device) echo '{device}'; case '{device}' in *'\"ok\":false'*) exit 1 ;; esac ;; esac\n", dir.display());
        crate::test_programs::write_program(&hub, &script);
        (dir.clone(), Programs { hub, node: None, gateway: None, watchdog: None, app: None, plugins: None, control: None })
    }

    #[cfg(unix)]
    fn words(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("words")).unwrap_or_default()
    }

    // A folder in the temporary directory is never given a system store
    // (`device_token::native`), so these keep the token in its file.
    #[cfg(unix)]
    #[test]
    fn this_computer_is_paired_once_and_again_only_after_a_reset() {
        const PAIRED: &str = r#"{"ok":true,"result":[{"kind":"device","row":{"revoked":false}}]}"#;
        const RESET: &str = r#"{"ok":true,"result":[{"kind":"device","row":{"revoked":true}}]}"#;
        const NEW: &str = r#"{"ok":true,"device":"dev_1","token":"ab12"}"#;
        const REFUSED: &str = r#"{"ok":false,"error":"a device is already paired with this hub"}"#;
        let ran = |dir: &Path| std::fs::read_to_string(dir.join("ran")).unwrap_or_default();
        // The first launch.
        let (dir, programs) = stand_in_hub("first", PAIRED, NEW);
        assert_eq!(sign_in(&dir, &programs, &[]).unwrap().as_str(), "ab12");
        // The next: the same token, and nothing paired.
        std::fs::remove_file(dir.join("ran")).unwrap();
        assert_eq!(sign_in(&dir, &programs, &[]).unwrap().as_str(), "ab12");
        assert_eq!(ran(&dir), "get\n");
        assert!(words(&dir).contains("device ") && !words(&dir).contains("--node"), "no node of this computer's known");
        let _ = std::fs::remove_dir_all(&dir);
        // Every device reset: the one kept is nobody's, a new one is made.
        let (dir, programs) = stand_in_hub("reset", RESET, NEW);
        std::fs::write(dir.join("device-token"), "cd34").unwrap();
        assert_eq!(sign_in(&dir, &programs, &[]).unwrap().as_str(), "ab12");
        assert_eq!(std::fs::read_to_string(dir.join("device-token")).unwrap(), "ab12");
        let _ = std::fs::remove_dir_all(&dir);
        // Reset, and refused all the same: the one kept is used.
        let (dir, programs) = stand_in_hub("reset-refused", RESET, REFUSED);
        std::fs::write(dir.join("device-token"), "cd34").unwrap();
        assert_eq!(sign_in(&dir, &programs, &[]).unwrap().as_str(), "cd34");
        let _ = std::fs::remove_dir_all(&dir);
        // None kept, and another device paired: why, in the hub's words.
        let (dir, programs) = stand_in_hub("lost", PAIRED, REFUSED);
        let why = sign_in(&dir, &programs, &[]).unwrap_err();
        assert!(why.contains("sign-in was not found") && why.contains("a device is already paired with this hub"), "{why}");
        assert!(!dir.join("device-token").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// This computer is paired as running on its own node, once the hub has
    /// said which that is; and all the same without it, should the hub not
    /// take that node.
    #[cfg(unix)]
    #[test]
    fn this_computer_is_paired_as_running_on_its_own_node() {
        use std::os::unix::fs::PermissionsExt;
        const NODE: &str = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
        const NEW: &str = r#"{"ok":true,"device":"dev_1","token":"ab12"}"#;
        for taken in [true, false] {
            let (dir, programs) = stand_in_hub(&format!("own-node-{taken}"), r#"{"ok":true,"result":[]}"#, NEW);
            if !taken {
                let script = format!("#!/bin/sh\necho \"$*\" >>'{0}/words'\ncase \"$1 $*\" in get*) echo '{{\"ok\":true,\"result\":[]}}' ;; *--node*) echo '{{\"ok\":false,\"error\":\"revoked\"}}'; exit 1 ;; *) echo '{NEW}' ;; esac\n", dir.display());
                crate::test_programs::write_program(&programs.hub, &script);
            }
            let id = dir.join("hub/local-node/id");
            std::fs::create_dir_all(id.parent().unwrap()).unwrap();
            std::fs::write(&id, NODE).unwrap();
            std::fs::set_permissions(&id, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(crate::host_proof::read_local_node_id(&dir).as_deref(), Some(NODE));
            assert_eq!(sign_in(&dir, &programs, &[]).unwrap().as_str(), "ab12");
            let said = words(&dir);
            let paired: Vec<&str> = said.lines().filter(|line| line.starts_with("device ")).collect();
            assert!(paired[0].ends_with(&format!(" --node {NODE}")), "{said}");
            assert_eq!(paired.len(), if taken { 1 } else { 2 }, "{said}");
            assert!(taken || !paired[1].contains("--node"), "{said}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A key store nobody unlocks: this computer is not paired with a token
    /// that would be lost as Pill quits (the hub would pair it no second
    /// time), and no file is written in the store's place.
    #[cfg(unix)]
    #[test]
    fn with_its_store_locked_this_computer_is_not_paired_and_no_file_is_written() {
        struct Locked {
            reads: bool,
        }
        impl TokenStore for Locked {
            fn name(&self) -> &'static str {
                "test store"
            }
            fn read(&self, _data: &Path) -> Result<Option<Token>, crate::device_token::Fault> {
                match self.reads {
                    true => Ok(None),
                    false => Err(crate::device_token::Fault::Refused("it is locked".into())),
                }
            }
            fn store(&self, _data: &Path, _token: &str) -> Result<(), crate::device_token::Fault> {
                Err(crate::device_token::Fault::Refused("it is locked".into()))
            }
            fn delete(&self, _data: &Path) -> Result<(), crate::device_token::Fault> {
                Err(crate::device_token::Fault::Refused("it is locked".into()))
            }
        }
        for reads in [false, true] {
            let (dir, programs) = stand_in_hub(&format!("locked-{reads}"), r#"{"ok":true,"result":[]}"#, r#"{"ok":true,"device":"dev_1","token":"ab12"}"#);
            let why = sign_in_with(&dir, Some(&Locked { reads }), &programs, &[]).unwrap_err();
            assert!(why.contains("it is locked") && why.contains("Unlock it"), "{why}");
            assert!(!std::fs::read_to_string(dir.join("ran")).unwrap_or_default().contains("device"), "paired all the same");
            assert!(!dir.join("device-token").exists());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Connecting this computer to another device stops the hub this app
    /// started, and never one another copy of the app runs.
    #[cfg(unix)]
    #[test]
    fn an_adopted_hub_is_left_running() {
        let mut theirs = Command::new("sleep").arg("30").spawn().unwrap();
        Running { port: 1, token: None, at_start: None, start: None }.stop();
        assert!(matches!(theirs.try_wait(), Ok(None)), "still running");
        theirs.kill().unwrap();
        theirs.wait().unwrap();
        let ours = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = ours.id() as i32;
        let start = Arc::new(Start::default());
        start.state().child = Some(ours);
        let mut running = Running { port: 1, token: None, at_start: None, start: Some(start.clone()) };
        assert!(running.alive());
        running.stop();
        assert!(!alive(pid) && !start.alive());
    }

    /// Pill quits, or puts the version before back, while the hub starts: the
    /// stop answers only once the hub has drained, and the start gives up.
    #[cfg(unix)]
    #[test]
    fn a_hub_still_starting_is_stopped_with_the_app() {
        for quits in [true, false] {
            let (dir, programs) = crate::test_programs::slow_hub(&format!("stop-starting-{quits}"), "0");
            let (starts, quitting) = (Starts::default(), AtomicBool::new(false));
            std::thread::scope(|scope| {
                let booting = scope.spawn(|| boot(&dir.join("data"), &programs, &starts, &quitting).err());
                let _quits = crate::test_programs::QuitsOnDrop(&quitting);
                let pid = crate::test_programs::wait_for(&dir.join("run")).trim().parse().unwrap();
                assert!(alive(pid));
                let began = Instant::now();
                quitting.store(quits, Ordering::SeqCst);
                starts.stop();
                assert!(!alive(pid) && dir.join("drained").exists(), "asked, and waited for");
                assert_eq!(booting.join().unwrap().as_deref(), Some(TOLD_TO_STOP));
                assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
            });
            // Another stop finds nothing, and a later start is not told of this one.
            starts.stop();
            assert!(starts.begin().go_on(&AtomicBool::new(false)).is_ok());
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// The start sees the quit by itself too.
    #[cfg(unix)]
    #[test]
    fn a_start_stops_its_hub_once_pill_quits() {
        let (dir, programs) = crate::test_programs::slow_hub("quit-starting", "0");
        let (starts, quitting) = (Starts::default(), AtomicBool::new(false));
        std::thread::scope(|scope| {
            let booting = scope.spawn(|| boot(&dir.join("data"), &programs, &starts, &quitting).err());
            let _quits = crate::test_programs::QuitsOnDrop(&quitting);
            let pid = crate::test_programs::wait_for(&dir.join("run")).trim().parse().unwrap();
            quitting.store(true, Ordering::SeqCst);
            assert_eq!(booting.join().unwrap().as_deref(), Some(TOLD_TO_STOP));
            assert!(!alive(pid) && dir.join("drained").exists());
        });
        // And one that begins after the quit starts nothing.
        for left in ["run", "making", "made", "drained"] {
            let _ = std::fs::remove_file(dir.join(left));
        }
        assert_eq!(boot(&dir.join("data"), &programs, &starts, &quitting).err().as_deref(), Some(TOLD_TO_STOP));
        assert!(!dir.join("making").exists() && !dir.join("run").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A hub being made is made whole before the app goes, and not started.
    #[cfg(unix)]
    #[test]
    fn a_quit_while_the_hub_is_made_waits_for_that_and_starts_none() {
        let (dir, programs) = crate::test_programs::slow_hub("quit-making", "0.5");
        let (starts, quitting) = (Starts::default(), AtomicBool::new(false));
        std::thread::scope(|scope| {
            let booting = scope.spawn(|| boot(&dir.join("data"), &programs, &starts, &quitting).err());
            let _quits = crate::test_programs::QuitsOnDrop(&quitting);
            crate::test_programs::wait_for(&dir.join("making"));
            quitting.store(true, Ordering::SeqCst);
            starts.stop();
            assert!(dir.join("made").exists(), "never cut half way");
            assert_eq!(booting.join().unwrap().as_deref(), Some(TOLD_TO_STOP));
        });
        assert!(!dir.join("run").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `PILL_HUB_DEMO_SEATS` turns off what asks for a paired device: the
    /// programs this app runs never get it from the app's own environment.
    #[cfg(unix)]
    #[test]
    fn a_demos_switch_is_never_handed_to_the_hub() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-demo-seats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("says-its-env");
        crate::test_programs::write_program(&program, "#!/bin/sh\necho \"seats=${PILL_HUB_DEMO_SEATS-unset} other=${OTHER-unset}\"\n");
        let given = [(DEMO_SEATS.to_owned(), "1".to_owned()), ("OTHER".to_owned(), "2".to_owned())];
        assert_eq!(run_once(&program, &[], &given, &dir).unwrap(), "seats=unset other=2\n");
        // And where the hub itself is started: every program is, by `own_program`.
        let src = include_str!("hub.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").unwrap()];
        assert_eq!(["Command::new(", ".envs(", ".env_remove(DEMO_SEATS)"].map(|part| code.matches(part).count()), [1; 3]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As `AppRun` starts this app, both ways it starts the hub: nothing of the
    /// mount is left in what the hub, and so its node, looks for programs and
    /// libraries in. Its own programs are still named where they lie, in there.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_hub_is_started_with_nothing_of_the_appimage() {
        if let Some(mount) = crate::test_programs::in_mount() {
            let programs = Programs::in_dir(&mount.join("usr/bin")).with_resources(Some(&mount.join("usr/lib/Pill")));
            let why = boot(&mount.with_file_name("data"), &programs, &Starts::default(), &AtomicBool::new(false)).err().unwrap();
            assert!(why.contains("the hub stopped"), "{why}");
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-desktop-hub-mount-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mount = dir.join(".mount_PillAbC");
        for folder in ["usr/bin", "usr/lib/Pill/app"] {
            std::fs::create_dir_all(mount.join(folder)).unwrap();
        }
        std::fs::write(mount.join("usr/lib/Pill/app/index.html"), "").unwrap();
        crate::test_programs::write_program(&mount.join("usr/bin/pill-hub"), &format!("#!/bin/sh\nenv >'{}/'\"$1\"\n", dir.display()));
        crate::test_programs::write_program(&mount.join("usr/bin/pill-node"), "#!/bin/sh\n");
        let m = mount.display().to_string();
        crate::test_programs::again_in_mount(
            &mount,
            module_path!(),
            "the_hub_is_started_with_nothing_of_the_appimage",
            &[("XDG_DATA_DIRS", format!("{m}/usr/share/:/usr/local/share:/usr/share")), ("GIO_EXTRA_MODULES", format!("{m}/usr/lib/gio/modules")), ("GTK_THEME", "Adwaita".to_owned())],
        );
        for how in ["init", "run"] {
            let had = std::fs::read_to_string(dir.join(how)).unwrap();
            let of = |name: &str| had.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
            for gone in ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "LD_LIBRARY_PATH", "GIO_EXTRA_MODULES"] {
                assert_eq!(of(gone), None, "{how}: {gone}");
            }
            assert_eq!(of("PATH"), Some("/usr/local/bin:/usr/bin:/bin"), "{how}");
            assert_eq!(of("GTK_THEME"), Some("Adwaita"), "{how}: no path in the mount");
            assert_eq!(of("XDG_DATA_DIRS"), Some("/usr/local/share:/usr/share"), "{how}");
            assert_eq!(of("PILL_HUB_LOCAL_NODE"), Some(format!("{m}/usr/bin/pill-node").as_str()), "{how}");
            assert_eq!(of("PILL_HUB_APP"), Some(format!("{m}/usr/lib/Pill/app").as_str()), "{how}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_secret_is_its_owners_alone_whatever_was_left_in_its_way() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-desktop-secret-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (path, left) = (dir.join("a-secret"), dir.join("a-secret.tmp"));
        std::fs::write(&left, "cut off").unwrap();
        std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o666)).unwrap();
        write_secret(&path, "ab12").unwrap();
        assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), std::fs::metadata(&path).unwrap().permissions().mode() & 0o777), ("ab12", 0o600));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_no_watchdog_is_none_and_an_unheld_lock_holds_nothing() {
        let data = std::env::temp_dir().join(format!("pill-desktop-hub-{}", std::process::id()));
        let hub = data.join("hub");
        std::fs::create_dir_all(&hub).unwrap();
        assert_eq!(existing(&data), Existing::None);
        std::fs::write(hub.join("watchdog.lock"), b"").unwrap();
        assert!(!locked(&hub), "no one holds it");
        let held = std::fs::OpenOptions::new().read(true).write(true).open(hub.join("watchdog.lock")).unwrap();
        held.try_lock().unwrap();
        assert!(locked(&hub), "a watchdog's own try_lock is seen");
        drop(held);
        // A stale watchdog.json naming no live lock is cleared.
        std::fs::write(hub.join("watchdog.json"), r#"{"pid": 4242, "clients": "127.0.0.1:1"}"#).unwrap();
        assert_eq!(existing(&data), Existing::None);
        assert!(!hub.join("watchdog.json").exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_junction_in_the_locks_place_holds_nothing() {
        let hub = std::env::temp_dir().join(format!("pill-desktop-hub-junction-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&hub);
        let elsewhere = hub.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        crate::win_os::make_junction(&hub.join("watchdog.lock"), &elsewhere);
        assert!(!locked(&hub));
        let _ = std::fs::remove_dir(hub.join("watchdog.lock"));
        let _ = std::fs::remove_dir_all(&hub);
    }
}
