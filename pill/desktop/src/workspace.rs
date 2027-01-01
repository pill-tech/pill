//! Whose Pill the app's window shows, and changing it:
//!
//! - `local`: the hub on this computer, as every install starts.
//! - `connected`: another device's. No hub or node runs here.
//! - `choosing`: neither yet. Nothing here starts until the person chooses.
//!
//! In the last two the page is the app's own (`page_server`), at an address
//! of its own. The mode is kept in `<app-data>/workspace-mode.json`, with no
//! secret in it: the sign-in to the other device is in the system's key
//! store (`device_token::CONNECTED`). No file is `local`; one that does not
//! read is `choosing`, never a hub started unasked.
//!
//! Nothing here deletes, resets or signs out the Pill on this computer: its
//! data folder and its own device token stay as they are, whatever is
//! chosen. Only the hub this app started is stopped (`hub::Running::stop`):
//! one adopted from another copy of the app, or a `pill-node` installed on
//! its own, is left alone.
//!
//! A change is one at a time (`Turn`), and is made when the mode file is
//! written: a step that fails before it leaves everything as it was. The
//! main window is then made again, since what a page is told of its mode is
//! written in the script it starts with.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindow};
use zeroize::Zeroizing;

use crate::device_token::{self, Token, TokenStore, CONNECTED};
use crate::hub::{self, say};
use crate::notify::MAIN;
use crate::page_server::PageServer;
use crate::Shell;

/// The commands the page in the main window may call, as `build.rs` names them.
pub const COMMANDS: &[&str] = &["pill_workspace_connect", "pill_workspace_disconnect", "pill_workspace_use_this_computer", "pill_workspace_retry", "pill_workspace_rename"];

const FILE: &str = "workspace-mode.json";
const VERSION: u32 = 1;
/// The mode file is a line of text; the longest name kept of a computer.
const FILE_MOST: u64 = 64 * 1024;
const NAME_MOST: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Local,
    Connected,
    Choosing,
}

/// Whether the Pill on this computer had been used when it was left, as its
/// page said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Local {
    Used,
    Unused,
}

/// Where the other device is and which it is: what the page keeps of a hub,
/// less the token. Anything else sent with it, a token above all, is not
/// read, so it is never written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Way>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    Direct,
    Relay,
}

impl Entry {
    /// Whether it can be kept: addresses with no user, password, query or
    /// fragment (where a pairing link has its secret), and plain ids.
    fn is_good(&self) -> bool {
        let address = |text: &str, schemes: &[&str]| {
            text.len() <= 2048
                && Url::parse(text).is_ok_and(|url| schemes.contains(&url.scheme()) && url.host_str().is_some() && url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none())
        };
        let id = |text: &Option<String>| text.as_deref().is_none_or(|id| (1..=256).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':')));
        let relay = self.relay_url.as_deref().map(|at| address(at, &["https", "http", "wss", "ws"]));
        let way = match self.mode {
            Some(Way::Relay) => address(&self.url, &["https", "http", "wss", "ws"]) && relay == Some(true) && self.hub_key.is_some(),
            _ => address(&self.url, &["wss", "ws"]) && relay != Some(false),
        };
        way && id(&self.hub_id) && id(&self.hub_key) && id(&self.device)
    }
}

/// What the mode file holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    v: u32,
    pub mode: Mode,
    pub local: Local,
    /// The other computer's name, as last heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<Entry>,
}

impl Saved {
    /// `local` or `choosing`: with no other device.
    fn of(mode: Mode, local: Local) -> Saved {
        Saved { v: VERSION, mode, local, name: None, entry: None }
    }
}

impl Default for Saved {
    fn default() -> Saved {
        Saved::of(Mode::Local, Local::Used)
    }
}

/// The mode Pill was left in. None kept: `local`. One that does not read, or
/// that names no other device it is connected to: `choosing`, and said.
pub fn load(data: &Path) -> Saved {
    let file = data.join(FILE);
    let unread = |why: String| {
        say(data, &format!("{} could not be read, so Pill asks which device to use: {why}", file.display()));
        Saved::of(Mode::Choosing, Local::Used)
    };
    match std::fs::metadata(&file) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Saved::default(),
        Err(err) => return unread(err.to_string()),
        Ok(meta) if meta.len() > FILE_MOST => return unread("it is too long".into()),
        Ok(_) => {}
    }
    // Why it does not parse is not said: the error may quote it.
    let saved = std::fs::read(&file).map_err(|e| e.to_string()).and_then(|text| serde_json::from_slice::<Saved>(&text).map_err(|_| "it is not one".to_owned()));
    match saved {
        Ok(saved) if saved.v != VERSION => unread(format!("it is of version {}", saved.v)),
        Ok(saved) if saved.mode == Mode::Connected && !saved.entry.as_ref().is_some_and(Entry::is_good) => unread("it names no device".into()),
        Ok(saved) => saved,
        Err(why) => unread(why),
    }
}

/// Written whole, in one step.
fn save(data: &Path, saved: &Saved) -> Result<(), String> {
    let text = serde_json::to_vec(saved).map_err(|e| e.to_string())?;
    pill_release::trust::write_atomic(&data.join(FILE), &text).map_err(|e| e.to_string())
}

/// What a page is told of the mode it is in (`script::BRIDGE`): constants
/// for as long as its window lives, and never a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Facts {
    pub mode: Mode,
    /// This computer's name: what the other device shows as it is approved.
    pub computer: String,
    pub local: Local,
    pub name: Option<String>,
    pub entry: Option<Entry>,
    pub fault: Option<Fault>,
}

/// Why a connected computer is not signed in: its key store did not give the
/// sign-in back. The pairing is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    KeyStore,
}

impl Facts {
    fn of(saved: &Saved, fault: Option<Fault>) -> Facts {
        Facts { mode: saved.mode, computer: hub::machine_name(), local: saved.local, name: saved.name.clone(), entry: saved.entry.clone(), fault }
    }
}

/// What the windows show now, and where: the hub's own page while it runs
/// here, else the app's. Every window, grant and check of a caller goes by
/// this; only the host proof and the stop go by the hub (`Shell::hub`).
#[derive(Clone)]
pub struct Page {
    pub port: u16,
    pub token: Option<Token>,
    /// This machine's node, while the hub here says it runs it (Ruling 44).
    pub here: Option<String>,
    pub facts: Facts,
    /// The theme the page before it was drawn in, for a page with none yet.
    pub theme: Option<String>,
}

impl Page {
    /// The hub's here, once it is up.
    pub fn local(running: &hub::Running, data: &Path, saved: &Saved) -> Page {
        // The hub writes its node's id before it reports healthy, so it is
        // there now, for a hub started here or one adopted. Read only while
        // the hub says it runs that node: a hub that runs none (standalone,
        // demoted, revoked, no `pill-node`) leaves the last id on disk, and a
        // page offered it would show a dead node's proof instead of "open
        // Pill there".
        let here = running.at_start.as_ref().filter(|hub| hub.local_node).and_then(|_| crate::host_proof::read_local_node_id(data));
        Page { port: running.port, token: running.token.clone(), here, facts: Facts::of(&Saved::of(Mode::Local, saved.local), None), theme: None }
    }

    /// Whether the app itself is behind it: the Menu Bar's popover has
    /// something to show.
    pub fn has_app(&self) -> bool {
        self.facts.mode == Mode::Local || (self.facts.mode == Mode::Connected && self.token.is_some())
    }
}

/// How a change went, as the page hears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    KeyStore,
    Page,
    Start,
    Busy,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Done {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<Why>,
}

impl From<Result<(), Why>> for Done {
    fn from(went: Result<(), Why>) -> Done {
        Done { ok: went.is_ok(), why: went.err() }
    }
}

/// What the page asks to connect with, once the other device approved it.
#[derive(Deserialize)]
pub struct Connect {
    entry: Entry,
    #[serde(deserialize_with = "wiped")]
    token: Zeroizing<String>,
    #[serde(default)]
    name: Option<String>,
    local: Local,
    #[serde(default)]
    theme: Option<String>,
}

/// A token as it is read, wiped from memory once it is let go.
fn wiped<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Zeroizing<String>, D::Error> {
    String::deserialize(from).map(Zeroizing::new)
}

/// A computer's name as it may be shown and kept.
fn clean_name(name: &str) -> Option<String> {
    Some(crate::notify::clean_line(name, NAME_MOST)).filter(|name| !name.is_empty())
}

fn clean_theme(theme: Option<&str>) -> Option<String> {
    theme.filter(|theme| ["dark", "light", "system"].contains(theme)).map(str::to_owned)
}

// ------------------------------------------------------------------------- the switch itself, with no window

/// Connects to another device: its token kept and read back, the app's own
/// page served (`serve`), then the mode written, which is the switch. A step
/// that fails takes back the ones before it. Whether the Pill here was used
/// is its own page's to say; where Pill is choosing (`was`), it was said as
/// that one was left, and stands.
fn connect_with<S>(data: &Path, store: Option<&dyn TokenStore>, was: &Saved, ask: &Connect, serve: impl FnOnce() -> Result<S, String>) -> Result<(Saved, S), Why> {
    let line = |line: &str| say(data, line);
    let undo = |why: &str, at: Why| {
        say(data, &format!("not connected to another device: {why}"));
        if let Err(why) = device_token::forget(data, CONNECTED, store, &line) {
            say(data, &why);
        }
        at
    };
    if !ask.entry.is_good() {
        say(data, "not connected to another device: its address does not read");
        return Err(Why::Page);
    }
    device_token::keep(data, CONNECTED, store, &ask.token, &line).map_err(|why| undo(&why, Why::KeyStore))?;
    let served = serve().map_err(|why| undo(&why, Why::Page))?;
    let saved = Saved { v: VERSION, mode: Mode::Connected, local: if was.mode == Mode::Choosing { was.local } else { ask.local }, name: ask.name.as_deref().and_then(clean_name), entry: Some(ask.entry.clone()) };
    save(data, &saved).map_err(|why| undo(&why, Why::Page))?;
    Ok((saved, served))
}

/// Lets go of the other device: its token first, then the mode. A store that
/// will not let go of it keeps no one here: the token was revoked there, and
/// the next one is kept over it.
fn disconnect_with(data: &Path, store: Option<&dyn TokenStore>, was: &Saved) -> Result<Saved, Why> {
    if let Err(why) = device_token::forget(data, CONNECTED, store, &|line| say(data, line)) {
        say(data, &why);
    }
    let saved = Saved::of(Mode::Choosing, was.local);
    save(data, &saved).map_err(|why| {
        say(data, &format!("the choice was not kept: {why}"));
        Why::Page
    })?;
    Ok(saved)
}

/// What is kept once the other computer's name is heard from the page shown,
/// which is of `shown`: None where nothing changes, or where another change
/// was made since that page was, so one device's name is never another's.
fn renamed(saved: &Saved, shown: Option<&Entry>, name: &str) -> Option<Saved> {
    let its = saved.mode == Mode::Connected && shown.is_some() && saved.entry.as_ref() == shown;
    (its && saved.name.as_deref() != Some(name)).then(|| Saved { name: Some(name.to_owned()), ..saved.clone() })
}

/// The sign-in to the other device, or that it was not given back. One not
/// found counts as that too: a store that fails for a moment can answer as
/// an empty one, and the pairing is only let go of when the person says so.
fn signed_in(data: &Path, store: Option<&dyn TokenStore>) -> Result<Token, Fault> {
    device_token::find(data, CONNECTED, store, &|line| say(data, line)).token.ok_or(Fault::KeyStore)
}

// ------------------------------------------------------------------------- the shell's part

/// What the shell keeps of it.
#[derive(Default)]
pub struct State {
    saved: Mutex<Option<Saved>>,
    page: Mutex<Option<Page>>,
    server: Mutex<Option<PageServer>>,
    /// A change is under way.
    busy: Arc<AtomicBool>,
    /// The main window is being made again: closing the last one is no quit.
    swapping: AtomicBool,
    /// The page shown now has come up in the main window (`settle` in `main.rs`).
    loaded: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    pub fn page(&self) -> Option<Page> {
        lock(&self.page).clone()
    }

    /// The port every window's page is on, while there is one.
    pub fn port(&self) -> Result<u16, String> {
        lock(&self.page).as_ref().map(|page| page.port).ok_or_else(|| "Pill is not running".to_owned())
    }

    pub fn show(&self, page: Page) {
        self.loaded.store(false, Ordering::SeqCst);
        *lock(&self.page) = Some(page);
    }

    pub fn holds_exit(&self) -> bool {
        self.swapping.load(Ordering::SeqCst)
    }

    pub fn has_loaded(&self) {
        self.loaded.store(true, Ordering::SeqCst);
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.load(Ordering::SeqCst)
    }

    /// The mode, read from its file the first time it is asked for.
    pub fn saved(&self, data: &Path) -> Saved {
        lock(&self.saved).get_or_insert_with(|| load(data)).clone()
    }
}

/// One change's turn, for as long as it is held.
struct Turn(Arc<AtomicBool>);

impl Turn {
    fn take(busy: &Arc<AtomicBool>) -> Option<Turn> {
        busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| Turn(busy.clone()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// The app's own page served, unless it is already, and its port.
fn serve(shell: &Shell) -> Result<u16, String> {
    let mut server = lock(&shell.workspace.server);
    if let Some(server) = server.as_ref() {
        return Ok(server.port());
    }
    let app: PathBuf = shell.resources.as_deref().ok_or("the app has no resources")?.join("app");
    let started = PageServer::start(&app, crate::port::pick_page(&shell.data)?)?;
    let port = started.port();
    *server = Some(started);
    Ok(port)
}

/// A launch with no hub here: the page of the app's own, signed in to the
/// other device when it is connected to one.
pub fn boot(shell: &Shell, saved: &Saved) -> Result<Page, String> {
    let port = serve(shell)?;
    let (token, fault) = match saved.mode {
        Mode::Connected => match signed_in(&shell.data, device_token::native(&shell.data, CONNECTED).as_deref()) {
            Ok(token) => (Some(token), None),
            Err(fault) => (None, Some(fault)),
        },
        _ => (None, None),
    };
    Ok(Page { port, token, here: None, facts: Facts::of(saved, fault), theme: None })
}

/// Shows `page` in a new main window in the old one's place, everything of
/// the page before it put away first; `after` is done once it is up, before
/// another change may begin. On a thread of its own: the page that asked is
/// answered before its window goes.
fn swap(app: AppHandle, turn: Turn, page: Page, after: impl FnOnce(&AppHandle) + Send + 'static) {
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        // The answer to the page's own call, on its way out.
        std::thread::sleep(ANSWERED);
        crate::notify::forget_all(&app);
        shell.workspace.swapping.store(true, Ordering::SeqCst);
        let place = on_main(&app, move |app| {
            crate::tray::page_gone(app);
            crate::windows::close_all(app);
            app.state::<Shell>().workspace.show(page);
            let main = app.get_webview_window(MAIN)?;
            let place = crate::Placed::of(&main);
            let _ = main.destroy();
            place
        })
        .flatten();
        // Two windows cannot both be `main`: the next is made once this one is gone.
        let until = Instant::now() + GONE_IN;
        while app.get_webview_window(MAIN).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !shell.quitting.load(Ordering::SeqCst) {
            on_main(&app, move |app| crate::show_app(app, place));
        }
        shell.workspace.swapping.store(false, Ordering::SeqCst);
        after(&app);
        drop(turn);
    });
}

const ANSWERED: Duration = Duration::from_millis(60);
const GONE_IN: Duration = Duration::from_secs(5);

/// `f` on the main thread, waited for: None when Pill is closing.
fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&AppHandle) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(f(&handle));
    })
    .ok()?;
    rx.recv().ok()
}

/// Only the main window, on the page's own address (`host_proof`'s rule).
fn check<R: Runtime>(window: &WebviewWindow<R>, shell: &Shell) -> Result<(), String> {
    let port = shell.workspace.port()?;
    let url = window.url().map_err(|_| "no page".to_owned())?;
    crate::host_proof::is_allowed_caller(window.label(), &url, port).then_some(()).ok_or_else(|| "not allowed".to_owned())
}

/// A change, in its turn and off the async threads.
async fn change(window: WebviewWindow, app: AppHandle, f: impl FnOnce(AppHandle, Turn) -> Result<(), Why> + Send + 'static) -> Result<Done, String> {
    let turn = {
        let shell = app.state::<Shell>();
        check(&window, &shell)?;
        Turn::take(&shell.workspace.busy).filter(|_| !shell.quitting.load(Ordering::SeqCst))
    };
    let Some(turn) = turn else { return Ok(Err(Why::Busy).into()) };
    tauri::async_runtime::spawn_blocking(move || f(app, turn)).await.map(Done::from).map_err(|_| "it did not finish".to_owned())
}

/// Connects this computer to another device, which has approved it.
#[tauri::command]
pub async fn pill_workspace_connect(window: WebviewWindow, app: AppHandle, req: Connect) -> Result<Done, String> {
    change(window, app, move |app, turn| {
        let shell = app.state::<Shell>();
        let was = shell.workspace.saved(&shell.data);
        if was.mode == Mode::Connected {
            return Err(Why::Busy);
        }
        let store = device_token::native(&shell.data, CONNECTED);
        // Served already where Pill is choosing: only one started here is taken back.
        let serving = lock(&shell.workspace.server).is_some();
        let connected = {
            let mut kept = lock(&shell.workspace.saved);
            let connected = connect_with(&shell.data, store.as_deref(), &was, &req, || serve(&shell));
            if let Ok((saved, _)) = &connected {
                *kept = Some(saved.clone());
            }
            connected
        };
        let (saved, port) = connected.inspect_err(|_| {
            if !serving {
                lock(&shell.workspace.server).take();
            }
        })?;
        let page = Page { port, token: Some(req.token.clone()), here: None, facts: Facts::of(&saved, None), theme: clean_theme(req.theme.as_deref()) };
        // The hub is held before another change may start one, and drained after: up to `hub::DRAIN_FOR`, which a quit
        // waits for on the same lock (`stop_hub`).
        swap(
            app.clone(),
            turn,
            page,
            |app| {
                let (told, held) = std::sync::mpsc::channel();
                let app = app.clone();
                std::thread::spawn(move || {
                    let shell = app.state::<Shell>();
                    let mut hub = shell.hub.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = told.send(());
                    if let Some(running) = hub.take() {
                        running.stop();
                    }
                });
                let _ = held.recv();
            },
        );
        Ok(())
    })
    .await
}

/// Lets go of the other device, and asks again which to use.
#[tauri::command]
pub async fn pill_workspace_disconnect(window: WebviewWindow, app: AppHandle) -> Result<Done, String> {
    change(window, app, |app, turn| {
        let shell = app.state::<Shell>();
        let port = shell.workspace.port().map_err(|_| Why::Busy)?;
        let was = shell.workspace.saved(&shell.data);
        if was.mode != Mode::Connected {
            return Err(Why::Busy);
        }
        let saved = {
            let mut kept = lock(&shell.workspace.saved);
            let saved = disconnect_with(&shell.data, device_token::native(&shell.data, CONNECTED).as_deref(), &was)?;
            *kept = Some(saved.clone());
            saved
        };
        let page = Page { port, token: None, here: None, facts: Facts::of(&saved, None), theme: None };
        swap(app.clone(), turn, page, |_| {});
        Ok(())
    })
    .await
}

/// Starts the Pill on this computer and shows it, everything in it as it
/// was: answered once it is up, or did not come up and Pill still asks.
#[tauri::command]
pub async fn pill_workspace_use_this_computer(window: WebviewWindow, app: AppHandle) -> Result<Done, String> {
    change(window, app, |app, turn| {
        let shell = app.state::<Shell>();
        let was = shell.workspace.saved(&shell.data);
        if was.mode != Mode::Choosing {
            return Err(Why::Busy);
        }
        // One still draining since Pill connected elsewhere: gone first.
        drop(shell.hub.lock().unwrap_or_else(|e| e.into_inner()));
        let booted = hub::Programs::beside_app().and_then(|programs| hub::boot(&shell.data, &programs.with_resources(shell.resources.as_deref()).with_control(shell.control.clone()), &shell.starts, &shell.quitting));
        let running = booted.map_err(|why| {
            say(&shell.data, &why);
            Why::Start
        })?;
        let saved = Saved::of(Mode::Local, was.local);
        let page = Page::local(&running, &shell.data, &saved);
        {
            // Decided under `shell.hub`, as a launch does: a quit finds this hub there and stops it, or it is stopped here.
            let mut hub = shell.hub.lock().unwrap_or_else(|e| e.into_inner());
            if shell.quitting.load(Ordering::SeqCst) {
                running.stop();
                return Err(Why::Busy);
            }
            let mut kept = lock(&shell.workspace.saved);
            if let Err(why) = save(&shell.data, &saved) {
                say(&shell.data, &format!("the choice was not kept: {why}"));
                running.stop();
                return Err(Why::Page);
            }
            *kept = Some(saved);
            *hub = Some(running);
        }
        if was.local == Local::Unused {
            crate::windows::open_main_on(&app, SET_UP);
        }
        swap(
            app.clone(),
            turn,
            page,
            |app| {
                lock(&app.state::<Shell>().workspace.server).take();
            },
        );
        Ok(())
    })
    .await
}

/// Where a Pill never used before opens: its first step of setup.
const SET_UP: &str = "#/onboarding/assistant";

/// The sign-in to the other device asked of the key store again, once the
/// person unlocked it: the app when it is given back.
#[tauri::command]
pub async fn pill_workspace_retry(window: WebviewWindow, app: AppHandle) -> Result<Done, String> {
    change(window, app, |app, turn| {
        let shell = app.state::<Shell>();
        let saved = shell.workspace.saved(&shell.data);
        if saved.mode != Mode::Connected {
            return Err(Why::Busy);
        }
        let page = boot(&shell, &saved).map_err(|why| {
            say(&shell.data, &why);
            Why::Page
        })?;
        if page.facts.fault.is_some() {
            return Err(Why::KeyStore);
        }
        swap(app.clone(), turn, page, |_| {});
        Ok(())
    })
    .await
}

/// The other computer's name, as its hub says it: for Settings while it is
/// out of reach, and at the next launch.
#[tauri::command]
pub async fn pill_workspace_rename(window: WebviewWindow, app: AppHandle, name: String) -> Result<(), String> {
    let shell = app.state::<Shell>();
    check(&window, &shell)?;
    let shown = shell.workspace.page().and_then(|page| page.facts.entry);
    let Some(name) = clean_name(&name) else { return Ok(()) };
    // No turn is taken for it, which would have a press meanwhile refused. A change writes what is saved under this
    // lock before its page is shown: whichever came first, the name goes with the device it is of, or nowhere.
    let mut kept = lock(&shell.workspace.saved);
    let Some((saved, next)) = kept.as_mut().and_then(|saved| renamed(saved, shown.as_ref(), &name).map(|next| (saved, next))) else { return Ok(()) };
    save(&shell.data, &next).map_err(|_| "not kept".to_owned())?;
    *saved = next;
    if let Some(page) = lock(&shell.workspace.page).as_mut() {
        page.facts.name = Some(name);
    }
    Ok(())
}

/// The IPC the page in the main window gets for this, and nothing else: the
/// commands above, for exactly `http://127.0.0.1:<port>`.
pub fn capability(port: u16) -> String {
    serde_json::json!({
        "identifier": format!("workspace-{port}"),
        "description": "The app's page in the main window may connect this computer to another device, disconnect it, and start the Pill on this computer.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [MAIN],
        "permissions": COMMANDS.iter().map(|c| format!("allow-{}", c.replace('_', "-"))).collect::<Vec<_>>(),
    })
    .to_string()
}

/// Gives the page these commands, once per port.
pub fn allow_ipc<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    static ALLOWED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut allowed = lock(&ALLOWED);
    if allowed.contains(&port) {
        return Ok(());
    }
    app.add_capability(capability(port)).map_err(|e| format!("the workspace capability: {e}"))?;
    allowed.push(port);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const LOCAL_TOKEN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    struct Scratch(PathBuf);
    impl Scratch {
        /// An app data folder with a Pill of this computer's own in it.
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-workspace-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("hub/local-node")).unwrap();
            std::fs::write(dir.join("hub/owner"), "mem_1").unwrap();
            std::fs::write(dir.join("hub/record.db"), [0u8, 1, 2, 255]).unwrap();
            std::fs::write(dir.join("hub/local-node/id"), "nod_1").unwrap();
            std::fs::write(dir.join("device-token"), LOCAL_TOKEN).unwrap();
            std::fs::write(dir.join("port"), "7420\n").unwrap();
            Scratch(dir)
        }
        /// Every file here, by its path: its bytes.
        fn files(&self) -> BTreeMap<String, Vec<u8>> {
            fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        walk(root, &path, out);
                    } else {
                        out.insert(path.strip_prefix(root).unwrap().display().to_string(), std::fs::read(&path).unwrap());
                    }
                }
            }
            let mut out = BTreeMap::new();
            walk(&self.0, &self.0, &mut out);
            out
        }
        /// The Pill of this computer's own: everything but what this module writes.
        fn own(&self) -> BTreeMap<String, Vec<u8>> {
            let mut files = self.files();
            files.retain(|path, _| path != FILE && path != "logs/hub.log" && path != "connected-token");
            files
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Default)]
    struct Memory {
        held: RefCell<Option<String>>,
        locked: Cell<bool>,
        garbles: Cell<bool>,
        absent: Cell<bool>,
    }
    impl Memory {
        fn there(&self) -> Result<(), device_token::Fault> {
            match (self.absent.get(), self.locked.get()) {
                (true, _) => Err(device_token::Fault::Absent("none".into())),
                (_, true) => Err(device_token::Fault::Refused("it is locked".into())),
                _ => Ok(()),
            }
        }
    }
    impl TokenStore for Memory {
        fn name(&self) -> &'static str {
            "test store"
        }
        fn read(&self, _: &Path) -> Result<Option<Token>, device_token::Fault> {
            self.there()?;
            Ok(self.held.borrow().clone().map(Zeroizing::new))
        }
        fn store(&self, _: &Path, token: &str) -> Result<(), device_token::Fault> {
            self.there()?;
            *self.held.borrow_mut() = Some(if self.garbles.get() { "abc".into() } else { token.to_owned() });
            Ok(())
        }
        fn delete(&self, _: &Path) -> Result<(), device_token::Fault> {
            self.there()?;
            self.held.borrow_mut().take();
            Ok(())
        }
    }

    fn ask() -> Connect {
        serde_json::from_value(serde_json::json!({
            "entry": { "url": "https://pill.link/pair/hub_1", "mode": "relay", "relayUrl": "https://pill.link", "hubId": "hub_1", "hubKey": "Ab-_9", "device": "dev_1", "token": TOKEN, "routes": [TOKEN] },
            "token": TOKEN, "name": "  Studio\u{202e} Mac\n", "local": "used", "theme": "dark",
        }))
        .unwrap()
    }

    fn no_token_in(dir: &Scratch) {
        for (path, bytes) in dir.files() {
            assert!(!bytes.windows(TOKEN.len()).any(|part| part == TOKEN.as_bytes()), "the token is in {path}");
        }
    }

    #[test]
    fn no_file_is_local_and_one_that_does_not_read_is_choosing() {
        let dir = Scratch::new("load");
        assert_eq!(load(&dir.0), Saved::default());
        assert_eq!(load(&dir.0).mode, Mode::Local);
        let connected = |entry: &str| format!(r#"{{"v":1,"mode":"connected","local":"used","entry":{entry}}}"#);
        for bad in [
            String::new(),
            "{".into(),
            "[]".into(),
            r#"{"v":2,"mode":"local","local":"used"}"#.into(),
            r#"{"v":1,"mode":"hosted","local":"used"}"#.into(),
            r#"{"v":1,"mode":"connected","local":"used"}"#.into(),
            connected(r#"{"url":"javascript:alert(1)"}"#),
            connected(r#"{"url":"wss://a.example/#k=1&t=2"}"#),
            connected(r#"{"url":"wss://me:pw@a.example/"}"#),
            connected(r#"{"url":"https://pill.link/pair/h","mode":"relay","relayUrl":"https://pill.link"}"#),
            " ".repeat(FILE_MOST as usize + 1),
        ] {
            std::fs::write(dir.0.join(FILE), &bad).unwrap();
            assert_eq!(load(&dir.0), Saved::of(Mode::Choosing, Local::Used), "{bad:.80}");
        }
        // A folder in its place.
        std::fs::remove_file(dir.0.join(FILE)).unwrap();
        std::fs::create_dir(dir.0.join(FILE)).unwrap();
        assert_eq!(load(&dir.0).mode, Mode::Choosing);
        std::fs::remove_dir(dir.0.join(FILE)).unwrap();
        for saved in [Saved::of(Mode::Local, Local::Unused), Saved::of(Mode::Choosing, Local::Used)] {
            save(&dir.0, &saved).unwrap();
            assert_eq!(load(&dir.0), saved);
        }
        std::fs::write(dir.0.join(FILE), connected(r#"{"url":"wss://a.example/"}"#)).unwrap();
        assert_eq!(load(&dir.0).mode, Mode::Connected);
    }

    #[test]
    fn connecting_disconnecting_and_coming_back_leave_this_computers_own_pill_as_it_was() {
        let (dir, store) = (Scratch::new("round"), Memory::default());
        let own = dir.own();
        let (saved, port) = connect_with(&dir.0, Some(&store), &Saved::default(), &ask(), || Ok(7640)).unwrap();
        assert_eq!((saved.mode, saved.name.as_deref(), port), (Mode::Connected, Some("Studio Mac"), 7640));
        assert_eq!(load(&dir.0), saved);
        assert_eq!(store.held.borrow().as_deref(), Some(TOKEN));
        assert_eq!(dir.own(), own);
        no_token_in(&dir);
        assert_eq!(signed_in(&dir.0, Some(&store)).unwrap().as_str(), TOKEN);
        let saved = disconnect_with(&dir.0, Some(&store), &saved).unwrap();
        assert_eq!(saved, Saved::of(Mode::Choosing, Local::Used));
        assert_eq!(load(&dir.0), saved);
        assert_eq!(*store.held.borrow(), None);
        assert_eq!(dir.own(), own);
        save(&dir.0, &Saved::of(Mode::Local, saved.local)).unwrap();
        assert_eq!(load(&dir.0).mode, Mode::Local);
        assert_eq!(dir.own(), own);
        no_token_in(&dir);
    }

    #[test]
    fn a_step_that_fails_leaves_local_whole() {
        for (step, want) in [("locked", Why::KeyStore), ("garbles", Why::KeyStore), ("serve", Why::Page), ("save", Why::Page), ("entry", Why::Page), ("token", Why::KeyStore)] {
            let (dir, store) = (Scratch::new(&format!("fails-{step}")), Memory::default());
            store.locked.set(step == "locked");
            store.garbles.set(step == "garbles");
            let mut ask = ask();
            if step == "entry" {
                ask.entry.url = "file:///etc/passwd".into();
            }
            if step == "token" {
                ask.token = Zeroizing::new("not a token".into());
            }
            if step == "save" {
                // A folder where the file goes: it cannot be put in place.
                std::fs::create_dir_all(dir.0.join(FILE).join("x")).unwrap();
            }
            let own = dir.own();
            let served = Cell::new(false);
            let went = connect_with(&dir.0, Some(&store), &Saved::default(), &ask, || {
                served.set(true);
                if step == "serve" { Err("taken".into()) } else { Ok(()) }
            });
            assert_eq!(went.unwrap_err(), want, "{step}");
            assert_eq!(served.get(), matches!(step, "serve" | "save"), "{step}: the token is kept before anything is served");
            store.locked.set(false);
            assert_eq!(*store.held.borrow(), None, "{step}: nothing is left in the store");
            if step == "save" {
                std::fs::remove_dir_all(dir.0.join(FILE)).unwrap();
            }
            assert_eq!(load(&dir.0), Saved::default(), "{step}");
            assert_eq!(dir.own(), own, "{step}");
            no_token_in(&dir);
        }
    }

    /// Only where there is no store at all does the token go to a file, its owner's alone.
    #[test]
    fn with_no_store_the_token_is_in_a_file_of_its_owners_alone() {
        let absent = Memory::default();
        absent.absent.set(true);
        for (name, store) in [("none", None), ("absent", Some(&absent as &dyn TokenStore))] {
            let dir = Scratch::new(&format!("file-{name}"));
            let own = dir.own();
            let (saved, ()) = connect_with(&dir.0, store, &Saved::default(), &ask(), || Ok(())).unwrap();
            let file = dir.0.join("connected-token");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), TOKEN);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
            }
            assert_eq!(signed_in(&dir.0, store).unwrap().as_str(), TOKEN);
            disconnect_with(&dir.0, store, &saved).unwrap();
            assert!(!file.exists());
            assert_eq!(dir.own(), own);
            no_token_in(&dir);
        }
    }

    #[test]
    fn a_locked_store_keeps_the_pairing_and_never_keeps_the_person() {
        let (dir, store) = (Scratch::new("locked-later"), Memory::default());
        let (saved, ()) = connect_with(&dir.0, Some(&store), &Saved::default(), &ask(), || Ok(())).unwrap();
        store.locked.set(true);
        assert_eq!(signed_in(&dir.0, Some(&store)), Err(Fault::KeyStore));
        assert_eq!(load(&dir.0), saved, "still connected");
        // Unlocked: signed in again.
        store.locked.set(false);
        assert!(signed_in(&dir.0, Some(&store)).is_ok());
        // Locked, and let go of all the same.
        store.locked.set(true);
        assert_eq!(disconnect_with(&dir.0, Some(&store), &saved).unwrap().mode, Mode::Choosing);
        // A sign-in that is not there is not read as signed in.
        assert_eq!(signed_in(&dir.0, Some(&Memory::default())), Err(Fault::KeyStore));
    }

    #[test]
    fn whether_the_pill_here_was_used_is_what_its_own_page_said() {
        for (was, says, want) in [
            (Saved::of(Mode::Local, Local::Used), Local::Unused, Local::Unused),
            (Saved::of(Mode::Local, Local::Unused), Local::Used, Local::Used),
            (Saved::of(Mode::Choosing, Local::Used), Local::Unused, Local::Used),
            (Saved::of(Mode::Choosing, Local::Unused), Local::Used, Local::Unused),
        ] {
            let (dir, store) = (Scratch::new("was-used"), Memory::default());
            let (saved, ()) = connect_with(&dir.0, Some(&store), &was, &Connect { local: says, ..ask() }, || Ok(())).unwrap();
            assert_eq!((saved.local, load(&dir.0).local), (want, want), "{was:?}, asked with {says:?}");
        }
    }

    #[test]
    fn a_name_is_kept_only_for_the_device_it_was_heard_of() {
        let entry = |device: &str| Entry { device: Some(device.into()), ..ask().entry };
        let to = |device: &str| Saved { v: VERSION, mode: Mode::Connected, local: Local::Used, name: Some("Studio Mac".into()), entry: Some(entry(device)) };
        assert_eq!(renamed(&to("dev_1"), Some(&entry("dev_1")), "Den"), Some(Saved { name: Some("Den".into()), ..to("dev_1") }));
        assert_eq!(renamed(&to("dev_1"), Some(&entry("dev_1")), "Studio Mac"), None, "as it was");
        // The page that says it is of another pairing, or of none: a change was made meanwhile.
        assert_eq!(renamed(&to("dev_2"), Some(&entry("dev_1")), "Den"), None);
        assert_eq!(renamed(&to("dev_1"), None, "Den"), None);
        assert_eq!(renamed(&Saved::of(Mode::Choosing, Local::Used), Some(&entry("dev_1")), "Den"), None);
        assert_eq!(renamed(&Saved::of(Mode::Local, Local::Used), None, "Den"), None);
    }

    #[test]
    fn a_page_shown_anew_has_not_come_up_yet() {
        let state = State::default();
        let page = || Page { port: 7640, token: None, here: None, facts: Facts::of(&Saved::default(), None), theme: None };
        state.show(page());
        assert!(!state.is_loaded());
        state.has_loaded();
        assert!(state.is_loaded());
        state.show(page());
        assert!(!state.is_loaded());
    }

    /// Notifications answer one page alone (`notify`): the one before is over before its window goes or the next is
    /// known, and the next has its port before it is made. Every page changes in `swap`, or is a launch's first.
    #[test]
    fn a_page_is_over_for_notifications_before_the_next_is_shown() {
        let code = |src: &'static str| &src[..src.find("#[cfg(test)]").unwrap()];
        let body = |src: &'static str, name: &str| {
            let from = &src[src.find(&format!("fn {name}(")).unwrap()..];
            &from[..from.find("\n}\n").unwrap()]
        };
        let in_order = |text: &str, steps: &[&str]| {
            let at: Vec<usize> = steps.iter().map(|step| text.find(step).unwrap_or_else(|| panic!("{step}"))).collect();
            assert!(at.is_sorted(), "{steps:?}: {at:?}");
        };
        let (this, main) = (code(include_str!("workspace.rs")), code(include_str!("main.rs")));
        in_order(body(this, "swap"), &["notify::forget_all(&app)", "tray::page_gone(app)", "windows::close_all(app)", "workspace.show(page)", "main.destroy()", "show_app(app, place)"]);
        assert_eq!((this.matches("tray::page_gone(").count(), this.matches("workspace.show(").count()), (1, 1), "in `swap` alone");
        in_order(body(main, "show_app"), &["let port = page.port;", "notify::allow_ipc(app, port)", ".build()", "downloads::hold(&window, Some(port))", "place.put(&window)"]);
        assert!(!main.contains("page_gone("));
    }

    #[test]
    fn one_change_at_a_time() {
        let busy = Arc::<AtomicBool>::default();
        let first = Turn::take(&busy).unwrap();
        assert!(Turn::take(&busy).is_none());
        drop(first);
        assert!(Turn::take(&busy).is_some());
        assert_eq!(serde_json::to_value(Done::from(Err(Why::Busy))).unwrap(), serde_json::json!({ "ok": false, "why": "busy" }));
        assert_eq!(serde_json::to_value(Done::from(Err(Why::KeyStore))).unwrap(), serde_json::json!({ "ok": false, "why": "key_store" }));
        assert_eq!(serde_json::to_value(Done::from(Ok(()))).unwrap(), serde_json::json!({ "ok": true }));
    }

    #[test]
    fn what_a_page_is_told_has_no_token() {
        let saved = Saved { v: VERSION, mode: Mode::Connected, local: Local::Used, name: Some("Studio Mac".into()), entry: Some(ask().entry) };
        let facts = serde_json::to_value(Facts::of(&saved, Some(Fault::KeyStore))).unwrap();
        assert_eq!(facts["mode"], "connected");
        assert_eq!(facts["fault"], "key_store");
        assert_eq!(facts["entry"], serde_json::json!({ "url": "https://pill.link/pair/hub_1", "mode": "relay", "relayUrl": "https://pill.link", "hubId": "hub_1", "hubKey": "Ab-_9", "device": "dev_1" }));
        assert!(!facts.to_string().contains(TOKEN));
        assert_eq!(clean_theme(Some("dark")).as_deref(), Some("dark"));
        assert_eq!(clean_theme(Some("\"];alert(1)")), None);
    }

    #[test]
    fn the_capability_is_the_main_windows_alone_and_every_command_is_built_and_handled() {
        let cap: serde_json::Value = serde_json::from_str(&capability(7640)).unwrap();
        assert_eq!(cap["windows"], serde_json::json!(["main"]));
        assert_eq!(cap["remote"]["urls"], serde_json::json!(["http://127.0.0.1:7640"]));
        assert_eq!(cap["local"], false);
        assert_eq!(cap["permissions"].as_array().unwrap().len(), COMMANDS.len());
        let manifests: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        let (build, main, this) = (include_str!("../build.rs"), include_str!("main.rs"), include_str!("workspace.rs"));
        for command in COMMANDS {
            let allowed = &manifests["__app-acl__"]["permissions"][format!("allow-{}", command.replace('_', "-"))]["commands"]["allow"];
            assert_eq!(allowed, &serde_json::json!([command]), "{command}");
            assert!(build.contains(&format!("\"{command}\"")) && main.contains(&format!("workspace::{command}")), "{command}");
        }
        // Every one of them checks its caller first: by `change`, or itself.
        let code = &this[..this.find("#[cfg(test)]").unwrap()];
        for body in code.split("#[tauri::command]").skip(1) {
            let body = &body[..body.find("\n}\n").unwrap()];
            assert!(body.contains("    change(window, app,") || body.contains("    check(&window, &shell)?;"), "{body}");
        }
        for (label, url, allowed) in [
            ("main", "http://127.0.0.1:7640/#/x", true),
            ("pop-1", "http://127.0.0.1:7640/", false),
            ("tray", "http://127.0.0.1:7640/", false),
            ("failure", "http://127.0.0.1:7640/", false),
            ("main", "http://127.0.0.1:7420/", false),
            ("main", "http://localhost:7640/", false),
            ("main", "https://127.0.0.1:7640/", false),
            ("main", "http://127.0.0.1:7640/sandbox/frame.html", false),
        ] {
            assert_eq!(crate::host_proof::is_allowed_caller(label, &Url::parse(url).unwrap(), 7640), allowed, "{label} {url}");
        }
    }
}
