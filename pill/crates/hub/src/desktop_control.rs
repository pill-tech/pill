//! The desktop app that runs this hub, as the hub asks it of its own update.
//!
//! The app downloads, checks and puts in a release for itself and its hub as
//! one (`PILL_HUB_DESKTOP_MANAGED=1`), so only it knows that one is ready and
//! waits for a restart, and only it can restart. It says so on a loopback
//! server of its own (`desktop/src/control.rs`), whose address and token it
//! gives this hub in its environment and nobody else ([`take_env`]: taken out
//! of it before the hub starts anything that would inherit them).
//!
//! What it says is held here, live ([`DesktopControl::live`]), and laid over
//! the workspace's row for every reader ([`laid_over`]). The record keeps it
//! too (`hub.desktop_update`), only so the row moves and every screen is told:
//! it is written when the update stands elsewhere, never as a download comes
//! in, and nothing is ever told from it. So a hub started again, or one whose
//! app is gone, says nothing of an update until the app does.
//!
//! The owner may take the update and restart the app into it from any of his
//! devices ([`Press`], [`crate::way_in::WayIn`]). One he asked for goes in by
//! itself half a minute after it is ready, which the app alone counts and any
//! screen may call off. Told that the app is restarting, here or on its own
//! computer, the hub tells every screen it is updating
//! ([`DesktopControl::leaving`]) before the app stops it.
//!
//! Auto-update asks the same of the app as the workspace lets it
//! ([`auto_step`]): to download what it found, and to count down to a restart
//! once that would interrupt no more than it may. What a person called off it
//! never takes up again; the app holds it to that.

use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::Duration;

use pill_proto::fleet::{AutoUpdate, DesktopInstallMode, DesktopUpdatePhase, DesktopUpdateState, HubDesktopUpdate};
use pill_proto::{AnyRow, Command, Millis};
use serde::Deserialize;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use zeroize::Zeroizing;

use crate::fleet::{Fleet, DESKTOP_MANAGED_ENV};
use crate::record::Record;

/// Where the app's server is, and the token it asks for (`desktop/src/control.rs`).
pub const URL_ENV: &str = "PILL_DESKTOP_CONTROL_URL";
pub const TOKEN_ENV: &str = "PILL_DESKTOP_CONTROL_TOKEN";

/// How long the app may take to answer a dial, and to begin its answer.
const DIAL_FOR: Duration = Duration::from_secs(5);
/// How long it may say nothing: it says it is still there every 5 seconds.
const QUIET_FOR: Duration = Duration::from_secs(20);
/// How long what is asked of it may take to be answered: before a restart the
/// build, hundreds of megabytes, is read whole and checked again.
const ANSWER_FOR: Duration = Duration::from_secs(120);
/// The same for a countdown begun or called off, for which the app reads no
/// build: one not answered by then is asked again while it still counts.
const STEER_FOR: Duration = Duration::from_secs(3);
/// How long auto-update leaves the app to count down before it restarts, once
/// the update is ready: as one asked for there does (`desktop/src/update.rs`).
const AUTO_RESTART_DELAY_MS: u64 = 30_000;
/// How long after auto-update took a countdown back it may begin another: a
/// hub whose threads come and go is not asked about each time.
const AFTER_TAKE_BACK_MS: Millis = 60_000;
/// How long after the app would not have a countdown taken back (a person's
/// Restart is under way) it is asked again, should it still count.
const TAKE_BACK_AGAIN_MS: Millis = 5_000;
/// How soon it is dialled again, doubled each time it does not last.
const RETRY_FIRST: Duration = Duration::from_millis(500);
const RETRY_MOST: Duration = Duration::from_secs(30);
/// The longest line taken from it, a release's notes in it.
const LINE_MOST: usize = 512 * 1024;
/// The longest header line, and how many.
const HEADER_MOST: usize = 4 * 1024;
const HEADERS_MOST: usize = 32;
/// Between the app's word that it restarts and every screen's: the answer to
/// the screen that asked for it leaves first. Well within the time the app
/// leaves before it quits (`control::GRACE`).
const ANSWER_FIRST: Duration = Duration::from_millis(40);

/// Where the app's server is and the token it asks for.
#[derive(Clone)]
pub struct Access {
    /// `127.0.0.1:<port>`.
    host: String,
    token: Zeroizing<String>,
}

/// Never the token.
impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access").field("host", &self.host).finish_non_exhaustive()
    }
}

impl Access {
    /// `url` is `http://127.0.0.1:<port>` and nothing else: the token goes
    /// nowhere but to this machine.
    pub fn new(url: &str, token: &str) -> Option<Access> {
        let host = url.trim().strip_prefix("http://")?.trim_end_matches('/');
        let at: std::net::SocketAddrV4 = host.parse().ok()?;
        let token = token.trim();
        let whole = !token.is_empty() && token.len() <= 256 && token.bytes().all(|b| b.is_ascii_graphic());
        (*at.ip() == std::net::Ipv4Addr::LOCALHOST && at.port() != 0 && whole).then(|| Access { host: at.to_string(), token: Zeroizing::new(token.to_owned()) })
    }
}

/// Reads where the app's server is and takes both variables out of this
/// process's environment, whatever they say: no node, gateway, plugin or
/// agent's shell the hub starts is given them. Call it while the process has
/// one thread. None on a hub no desktop app runs.
pub fn take_env() -> Option<Access> {
    let (url, token) = (std::env::var(URL_ENV).ok(), std::env::var(TOKEN_ENV).ok().map(Zeroizing::new));
    std::env::remove_var(URL_ENV);
    std::env::remove_var(TOKEN_ENV);
    given(std::env::var(DESKTOP_MANAGED_ENV).ok().as_deref(), &url?, &token?)
}

/// The server named, on a hub a desktop app runs (`managed`).
fn given(managed: Option<&str>, url: &str, token: &str) -> Option<Access> {
    managed.filter(|managed| managed.trim() == "1").and_then(|_| Access::new(url, token))
}

/// Tells every screen the hub is updating to a version.
type Announce = Box<dyn Fn(&str) + Send + Sync>;

/// What the hub knows of the desktop app that runs it.
#[derive(Default)]
pub struct DesktopControl {
    access: OnceLock<Access>,
    live: RwLock<Option<DesktopUpdateState>>,
    /// The version the app is restarting into, once it is: said once.
    leaving: Mutex<Option<String>>,
    announce: OnceLock<Announce>,
    auto: Mutex<Auto>,
}

/// What auto-update asked of the app.
#[derive(Default)]
struct Auto {
    /// It is being asked: one thing at a time.
    asking: bool,
    /// A step taken for a version, not taken again before then.
    held: Option<(AutoStep, String, Millis)>,
}

/// Why the app did not do as it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It cannot now, and why: the app is as it was.
    No(String),
    /// It could not be asked, or did not say.
    Failed(String),
}

/// The owner's own, from a device of his.
pub const RESTART_COMMAND: &str = "fleet.desktop_restart";
pub const UPDATE_COMMAND: &str = "fleet.desktop_update";
pub const CANCEL_COMMAND: &str = "fleet.desktop_cancel_restart";

/// What the owner presses on another screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Restart into the update that is ready, now.
    Restart,
    /// Download the update found, and restart into it once it is ready.
    Update,
    /// Call that restart off.
    Cancel,
}

impl Press {
    pub fn of(command: &Command) -> Option<Press> {
        match command {
            Command::FleetDesktopRestart(_) => Some(Press::Restart),
            Command::FleetDesktopUpdate(_) => Some(Press::Update),
            Command::FleetDesktopCancelRestart(_) => Some(Press::Cancel),
            _ => None,
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Press::Restart => RESTART_COMMAND,
            Press::Update => UPDATE_COMMAND,
            Press::Cancel => CANCEL_COMMAND,
        }
    }

    /// What the owner does by it, for the log.
    pub fn said(self) -> &'static str {
        match self {
            Press::Restart => "restarts the desktop app into its update",
            Press::Update => "updates the desktop app",
            Press::Cancel => "calls off the desktop app's restart",
        }
    }

    pub fn not_desktop(self) -> String {
        self.not("this hub is not run by the desktop app")
    }

    /// That it was not done, and why.
    fn not(self, why: &str) -> String {
        let not = match self {
            Press::Restart => "Not restarted",
            Press::Update => "Not updated",
            Press::Cancel => "Not cancelled",
        };
        format!("{not}: {why}")
    }
}

/// Screens have words of their own for each, by its end
/// (`client/app/src/shell/desktopStanding.ts`).
const NO_ANSWER: &str = "the desktop app did not answer";

/// The app's code for why it did not do as it was asked, in words.
fn refusal(code: &str) -> &'static str {
    match code {
        "busy" => "an update is already under way",
        "settling" => "this version is still settling after the last update",
        "held" => "the desktop app is being moved",
        "unsupported" => "this desktop app does not install its own updates",
        "verify_failed" => "the downloaded update could not be verified",
        "no_update" => "there is no update to download",
        "put_off" => "this update was called off",
        _ => "no update is ready to install",
    }
}

/// What auto-update asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoStep {
    /// Download what it found: it interrupts nobody.
    Download,
    /// Count down to a restart into what is ready.
    Restart,
    /// Call off the countdown it began: it may not restart now.
    TakeBack,
}

/// What auto-update (`mode`, its schedule `open` now or not) asks of the app
/// whose update stands as `now` says, with `running` threads at work; `ahead`:
/// what is found is downloaded whatever the mode, and waits. Whose countdown
/// runs is the app's word (`restart_auto`), so a hub started again meanwhile
/// knows it too: one a person asked for is none of auto-update's.
pub fn auto_step(now: &DesktopUpdateState, mode: AutoUpdate, ahead: bool, open: bool, running: usize) -> Option<AutoStep> {
    if now.install_mode != DesktopInstallMode::SelfUpdate {
        return None;
    }
    let on = open && mode != AutoUpdate::Off;
    let may_restart = on && (mode == AutoUpdate::All || running == 0);
    match now.phase {
        DesktopUpdatePhase::Available if on || ahead => Some(AutoStep::Download),
        DesktopUpdatePhase::Ready if now.restart_at.is_some() => (now.restart_auto && !may_restart).then_some(AutoStep::TakeBack),
        DesktopUpdatePhase::Ready if may_restart && now.can_restart => Some(AutoStep::Restart),
        _ => None,
    }
}

/// What the app answers what it is asked with.
#[derive(Deserialize)]
struct Answered {
    ok: bool,
    #[serde(default)]
    version: String,
    #[serde(default)]
    code: String,
}

impl DesktopControl {
    /// The app that runs this hub: once, as the hub starts.
    pub fn set_access(&self, access: Access) {
        let _ = self.access.set(access);
    }

    /// How every screen is told the hub is updating.
    pub fn announce_with(&self, announce: impl Fn(&str) + Send + Sync + 'static) {
        let _ = self.announce.set(Box::new(announce));
    }

    /// Where the app's update stands now; None while there is nothing to say,
    /// or nobody to say it.
    pub fn live(&self) -> Option<DesktopUpdateState> {
        self.live.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn set_live(&self, now: Option<DesktopUpdateState>) {
        *self.live.write().unwrap_or_else(std::sync::PoisonError::into_inner) = now.filter(DesktopUpdateState::is_active);
    }

    /// The app is restarting into `version`: every screen is told so, once,
    /// after the answer to the one that asked had time to leave.
    fn leaving(self: &Arc<Self>, version: &str) {
        {
            let mut leaving = self.leaving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if leaving.is_some() {
                return;
            }
            *leaving = Some(version.to_owned());
        }
        let (control, version) = (self.clone(), version.to_owned());
        tokio::spawn(async move {
            tokio::time::sleep(ANSWER_FIRST).await;
            eprintln!("pill-hub: the desktop app is updating to {version}");
            if let Some(announce) = control.announce.get() {
                announce(&version);
            }
        });
    }

    /// What the owner pressed, asked of the app: the version it is about.
    pub async fn press(self: &Arc<Self>, press: Press) -> Result<String, Refused> {
        let (path, asks, within) = match press {
            Press::Restart => ("/updater/restart", String::new(), ANSWER_FOR),
            Press::Update => ("/updater/download", serde_json::json!({ "auto_restart": true }).to_string(), ANSWER_FOR),
            Press::Cancel => ("/updater/cancel_restart", String::new(), STEER_FOR),
        };
        if self.access.get().is_none() {
            return Err(Refused::No(press.not_desktop()));
        }
        let version = self.post(path, &asks, within).await.map_err(|no| match no {
            Some(code) => Refused::No(press.not(refusal(&code))),
            None => Refused::Failed(press.not(NO_ANSWER)),
        })?;
        if press == Press::Restart {
            self.leaving(&version);
        }
        Ok(version)
    }

    /// Asks the app: the version its answer is about, or its code for why not;
    /// None where it did not answer `within` that long.
    async fn post(&self, path: &str, asks: &str, within: Duration) -> Result<String, Option<String>> {
        let access = self.access.get().ok_or(None)?;
        let answer = tokio::time::timeout(within, async {
            let (status, mut from) = ask(access, "POST", path, asks).await?;
            Ok::<_, String>((status, line(&mut from, LINE_MOST).await?))
        });
        let (status, body) = match answer.await {
            Ok(Ok(answered)) => answered,
            Ok(Err(why)) => {
                eprintln!("pill-hub: the desktop app was asked {path}: {why}");
                return Err(None);
            }
            Err(_) => return Err(None),
        };
        match (status, serde_json::from_str::<Answered>(&body)) {
            (200, Ok(Answered { ok: true, version, .. })) => Ok(version),
            (409, Ok(Answered { code, .. })) => Err(Some(code)),
            _ => Err(None),
        }
    }

    /// Auto-update's look at the app, once a tick: asks what [`auto_step`]
    /// says, on a task of its own, so the tick never waits on the app.
    pub fn auto(self: &Arc<Self>, mode: AutoUpdate, ahead: bool, open: bool, running: usize) {
        let Some(live) = self.live() else { return };
        let version = live.available_version.clone().unwrap_or_default();
        let step = {
            let Some(step) = auto_step(&live, mode, ahead, open, running) else { return };
            let mut auto = self.lock_auto();
            let now = crate::now_ms();
            if auto.asking || auto.held.as_ref().is_some_and(|(held, of, until)| *held == step && *of == version && now < *until) {
                return;
            }
            auto.asking = true;
            step
        };
        let control = self.clone();
        tokio::spawn(async move {
            let (path, asks, within) = match step {
                // Whether it may restart is asked anew once it is ready, never decided as the download begins.
                AutoStep::Download => ("/updater/download", serde_json::json!({ "auto_restart": false }), ANSWER_FOR),
                AutoStep::Restart => ("/updater/schedule_restart", serde_json::json!({ "delay_ms": AUTO_RESTART_DELAY_MS, "auto": true }), STEER_FOR),
                AutoStep::TakeBack => ("/updater/cancel_restart", serde_json::json!({ "auto": true }), STEER_FOR),
            };
            let answered = control.post(path, &asks.to_string(), within).await;
            match &answered {
                Ok(_) => eprintln!("pill-hub: auto-update asked the desktop app: {step:?} {version}"),
                Err(why) => eprintln!("pill-hub: auto-update's {step:?} of the desktop app's {version} was not done: {}", why.as_deref().map_or(NO_ANSWER, refusal)),
            }
            let now = crate::now_ms();
            let mut auto = control.lock_auto();
            auto.asking = false;
            auto.held = match (step, answered) {
                (AutoStep::TakeBack, Ok(_)) => Some((AutoStep::Restart, version, now + AFTER_TAKE_BACK_MS)),
                (AutoStep::TakeBack, Err(Some(_))) => Some((AutoStep::TakeBack, version, now + TAKE_BACK_AGAIN_MS)),
                // Not answered, it may still count: asked again at the next look.
                (AutoStep::TakeBack, Err(None)) => None,
                (step, _) => Some((step, version, now + crate::fleet::AUTO_RETRY_MS)),
            };
        });
    }

    fn lock_auto(&self) -> std::sync::MutexGuard<'_, Auto> {
        self.auto.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// `row` as a reader is told it: the workspace's with where the app's update
/// stands now, never as the record last kept it. Any other as it was.
pub fn laid_over(places: &crate::places::Places, row: AnyRow) -> AnyRow {
    match row {
        AnyRow::Workspace(mut workspace) => {
            workspace.desktop_update = places.fleet.get().and_then(|fleet| fleet.desktop.live());
            AnyRow::Workspace(workspace)
        }
        row => row,
    }
}

/// Asks the app one thing: its status, and the answer's body to be read.
async fn ask(access: &Access, method: &str, path: &str, asks: &str) -> Result<(u16, BufReader<TcpStream>), String> {
    let mut socket = tokio::time::timeout(DIAL_FOR, TcpStream::connect(&access.host)).await.map_err(|_| "it did not answer".to_owned())?.map_err(|err| err.to_string())?;
    let request = Zeroizing::new(format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{asks}", access.host, *access.token, asks.len()));
    tokio::time::timeout(DIAL_FOR, socket.write_all(request.as_bytes())).await.map_err(|_| "it did not take the request".to_owned())?.map_err(|err| err.to_string())?;
    let mut from = BufReader::new(socket);
    let first = line(&mut from, HEADER_MOST).await?;
    let status = first.strip_prefix("HTTP/1.").and_then(|rest| rest.split(' ').nth(1)).and_then(|status| status.parse().ok()).ok_or("its answer is no answer")?;
    for _ in 0..HEADERS_MOST {
        if line(&mut from, HEADER_MOST).await?.is_empty() {
            return Ok((status, from));
        }
    }
    Err("its answer has too many headers".into())
}

/// The next line, without its end; the last one may have none. An error at
/// the end, or for a line longer than `most`.
async fn line(from: &mut (impl AsyncBufRead + Unpin), most: usize) -> Result<String, String> {
    let mut bytes = Vec::new();
    let read = (&mut *from).take(most as u64).read_until(b'\n', &mut bytes).await.map_err(|err| err.to_string())?;
    if read == 0 {
        return Err("it ended".into());
    }
    if bytes.last() != Some(&b'\n') && read == most {
        return Err("a line of it is too long".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
    Ok(text.trim_end_matches(['\r', '\n']).to_owned())
}

/// What the record was last told, by this run of the hub.
struct Kept {
    /// None: it may still hold what a run before this one left.
    told: Option<Option<DesktopUpdateState>>,
    count: u64,
}

impl Kept {
    /// Tells the record where the update stands, if that moved: first that
    /// nothing does, whatever a run before left there. Without it, the same
    /// said again by an app that is where it was would move nothing, and no
    /// screen would hear of it. Not taken, it is told again at the next word.
    async fn keep(&mut self, record: &Record, control: &DesktopControl) -> bool {
        if self.told.is_none() && !self.tell(record, None).await {
            return false;
        }
        let now = control.live();
        let same = match (self.told.as_ref().and_then(Option::as_ref), &now) {
            (None, None) => true,
            (Some(told), Some(now)) => told.same_standing(now),
            _ => false,
        };
        same || self.tell(record, now).await
    }

    async fn tell(&mut self, record: &Record, update: Option<DesktopUpdateState>) -> bool {
        self.count += 1;
        let id = format!("desktop-update:{}:{}", crate::now_ms(), self.count);
        let taken = record.hub(id, Command::HubDesktopUpdate(HubDesktopUpdate { update: update.clone() })).await;
        if let Err(err) = &taken {
            eprintln!("pill-hub: where the desktop app's update stands was not kept: {err:?}");
            return false;
        }
        self.told = Some(update);
        true
    }
}

/// Follows the app's update for as long as the hub runs. On a hub no desktop
/// app runs, only lets go of what one left in the record.
pub fn run(fleet: Arc<Fleet>, record: Record) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let control = fleet.desktop.clone();
        let weak = Arc::downgrade(&fleet);
        drop(fleet);
        let mut kept = Kept { told: None, count: 0 };
        let mut wait = RETRY_FIRST;
        while !kept.keep(&record, &control).await {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RETRY_MOST);
        }
        let Some(access) = control.access.get() else { return };
        let mut wait = RETRY_FIRST;
        let mut said = false;
        loop {
            let began = tokio::time::Instant::now();
            let why = follow(access, &control, &record, &mut kept, &weak).await;
            // Gone, it says nothing: never what it said last.
            control.set_live(None);
            kept.keep(&record, &control).await;
            if began.elapsed() >= QUIET_FOR {
                (wait, said) = (RETRY_FIRST, false);
            }
            if !said {
                said = true;
                eprintln!("pill-hub: the desktop app's word of its update ended ({why}); asking again");
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RETRY_MOST);
        }
    })
}

/// Listens to the app until it goes: why it did.
async fn follow(access: &Access, control: &Arc<DesktopControl>, record: &Record, kept: &mut Kept, fleet: &Weak<Fleet>) -> String {
    let mut from = match tokio::time::timeout(QUIET_FOR, ask(access, "GET", "/updater/events", "")).await {
        Ok(Ok((200, from))) => from,
        Ok(Ok((status, _))) => return format!("it answered {status}"),
        Ok(Err(why)) => return why,
        Err(_) => return "it did not answer".into(),
    };
    loop {
        let said = match tokio::time::timeout(QUIET_FOR, line(&mut from, LINE_MOST)).await {
            Ok(Ok(said)) => said,
            Ok(Err(why)) => return why,
            Err(_) => return "it went quiet".into(),
        };
        // An empty line only says it is still there.
        if !said.is_empty() {
            let Ok(now) = serde_json::from_str::<DesktopUpdateState>(&said) else { return "it said what this hub cannot read".into() };
            let restarting = (now.phase == DesktopUpdatePhase::Restarting).then(|| now.available_version.clone().unwrap_or_default());
            let moved = control.live().is_none_or(|was| !was.same_standing(&now));
            control.set_live(Some(now));
            // Auto-update has its say at once, not a tick later: no screen first offers what is about to be taken.
            if let Some(fleet) = moved.then(|| fleet.upgrade()).flatten() {
                fleet.wake();
            }
            if let Some(version) = restarting {
                control.leaving(&version);
            }
        }
        kept.keep(record, control).await;
    }
}

#[cfg(test)]
pub(crate) mod tests;
