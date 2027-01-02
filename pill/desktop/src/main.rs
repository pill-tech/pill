//! Pill for the desktop. On launch it starts this machine's hub (and the
//! hub's own node) on loopback under `pill-watchdog`, waits until the hub is
//! healthy, pairs this machine once, and opens one window on the app the hub
//! serves at `http://127.0.0.1:<port>/`. The app updates with the hub; the
//! shell looks for its own update by the hour and takes it when asked, or at
//! the next quit (see `update`). On quit the hub is stopped
//! cleanly. The first launch of a new shell is on probation: when its hub
//! does not come up, the old shell is put back and started instead.
//!
//! The hub's page gets native notifications (`notify`): it may show them,
//! set the badge and hear when the window is focused or a notification is
//! clicked, and no other page may. It may also tell that it runs on this
//! machine (Ruling 44, `host_proof`): which machine this is, and the host
//! proof of the hub's own node, read afresh on each ask.
//!
//! It may also have a sign-in's return caught on loopback (`oauth_capture`),
//! so no address is copied out of a browser.
//!
//! The Menu Bar companion and the global quick-capture shortcut (`tray`,
//! `hotkey`) are off until the person turns them on; with them off the shell
//! behaves as it always did (closing the window quits).
//!
//! One copy runs at a time (`single_instance`): opening Pill again brings the
//! running copy's window forward, and a copy opened while one quits waits for
//! it and starts in its place.
//!
//! `PILL_DESKTOP_DATA_DIR` names another data folder, whose Pill shares nothing
//! the page stores with this one, but is updated with it when both run from
//! one app (`data_dir`).
//!
//! Nothing the shell shows names a hub, a node or a device: the window is
//! "Pill", and when the hub cannot start the one page says so with a way to
//! try again.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod appimage;
#[cfg(any(windows, test))]
mod console_peers;
mod control;
mod data_dir;
mod device_token;
mod downloads;
mod files_native;
#[cfg(any(target_os = "macos", test))]
mod frames;
mod host_proof;
mod hotkey;
mod hub;
mod i18n;
mod media_proxy;
// The Mac alone has them; made everywhere, so every build checks them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod menu_bar;
mod notify;
mod oauth_capture;
mod offstage;
mod outside;
mod page_server;
mod permissions;
mod port;
mod script;
#[cfg(any(windows, test))]
mod shipped;
mod single_instance;
#[cfg(any(windows, test))]
mod swap_dir;
#[cfg(all(unix, test))]
mod test_programs;
mod tray;
mod update;
mod window_bounds;
mod windows;
mod workspace;
#[cfg(windows)]
mod win_os;
#[cfg(windows)]
mod win_swap;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

struct Shell {
    data: PathBuf,
    /// The app's resource folder: the web app (`app/`) and the built-in
    /// plugins (`plugins/`) the hub is given.
    resources: Option<PathBuf>,
    /// The hub this app runs here: none while Pill is connected to another
    /// device, or choosing (`workspace`).
    hub: Mutex<Option<hub::Running>>,
    /// The hub still starting, which is not in `hub` yet.
    starts: hub::Starts,
    /// Whose Pill the window shows, and what it is told of it.
    workspace: workspace::State,
    /// Whether the hub is being started now, and who waits for that to end.
    boot: Arc<Mutex<BootState>>,
    /// Set on quit: a probation still running is left for the next launch.
    quitting: AtomicBool,
    /// This copy's hold on being the one copy (`single_instance`); `None`
    /// when no lock could be had, or once let go on the way out.
    instance: Mutex<Option<single_instance::Guard>>,
    /// The app's own update: looked for, downloaded and put in (`update`).
    updater: Arc<update::UpdaterService>,
    /// Where the hub this app starts hears of that update and asks for its
    /// restart (`control`): none when no port could be had for it.
    control: Option<control::Access>,
    /// Pill's AppImage in the applications menu: none unless it runs from one (`appimage`).
    #[cfg(target_os = "linux")]
    appimage: Option<Arc<appimage::AppImageService>>,
}

/// A start of the hub under way: `starting` from the moment it is decided
/// until what it opens (the main window, or the page saying Pill could not
/// start) has been shown on the main thread, and who waits for that.
#[derive(Debug, Default)]
struct BootState {
    starting: bool,
    waiters: Vec<tokio::sync::oneshot::Sender<()>>,
}

/// Ends a start of the hub when dropped: `starting` goes back to false and
/// every waiter is woken, however the start ended (shown, failed, quit,
/// or a closure for the main thread that never ran).
#[derive(Debug)]
#[must_use = "the start ends when this is dropped"]
struct FinishBoot {
    boot: Arc<Mutex<BootState>>,
}

impl Drop for FinishBoot {
    fn drop(&mut self) {
        let waiters = {
            let mut boot = self.boot.lock().unwrap_or_else(|e| e.into_inner());
            boot.starting = false;
            std::mem::take(&mut boot.waiters)
        };
        for waiter in waiters {
            let _ = waiter.send(());
        }
    }
}

/// Begins a start of the hub, unless one is under way: `Some` for the caller
/// to run it (and drop the `FinishBoot` once done), `None` when it joins the
/// one running. `waiter`, when given, hears when the start that is running
/// now (its own or the one joined) has ended.
fn try_begin(boot: &Arc<Mutex<BootState>>, waiter: Option<tokio::sync::oneshot::Sender<()>>) -> Option<FinishBoot> {
    let mut state = boot.lock().unwrap_or_else(|e| e.into_inner());
    state.waiters.extend(waiter);
    if state.starting {
        return None;
    }
    state.starting = true;
    Some(FinishBoot { boot: boot.clone() })
}

/// From the page shown when Pill could not start: start the hub again, and
/// answer once that start has ended (the page re-enables its button then).
///
/// The page is hidden, never closed, while the hub starts: it may be the only
/// window, and closing the last one asks the app to exit (`ExitRequested`),
/// which would quit Pill instead of trying again. It is closed once the main
/// window is up (`show_app`), or shown again if the start fails again
/// (`show_failure`).
#[tauri::command]
async fn retry(app: AppHandle) {
    let boot = {
        let shell = app.state::<Shell>();
        if shell.quitting.load(Ordering::SeqCst) {
            return;
        }
        shell.boot.clone()
    };
    let (done, ended) = tokio::sync::oneshot::channel();
    let begun = begin_retry(&boot, done, || {
        if let Some(window) = app.get_webview_window("failure") {
            let _ = window.hide();
        }
    });
    if let Some(finish) = begun {
        boot_in_background(app, finish);
    }
    let _ = ended.await;
}

/// "Try again"'s start of the hub: `try_begin`, then `hide` (the failure
/// page) only when this ask began the start. `starting` is already true when
/// the page hides, so an activation in between (`activation_target`) never
/// brings it back for the start; an ask that joins a start under way leaves
/// the window as it is.
fn begin_retry(boot: &Arc<Mutex<BootState>>, done: tokio::sync::oneshot::Sender<()>, hide: impl FnOnce()) -> Option<FinishBoot> {
    let finish = try_begin(boot, Some(done))?;
    hide();
    Some(finish)
}

/// From the hub's page in the main window (Ruling 44): the host proof the
/// hub's own node holds now, so a step that needs the owner's screen here can
/// show it was taken here. Read afresh on every call (the node mints a new
/// one each time it starts), off the main thread, for the `main` window on
/// the exact origin of the hub, and only while:
/// - the process this app started for it still runs (`Running::alive`: the
///   watchdog, or the hub alone), and
/// - the port still answers as that hub, serving, with this machine's node
///   running under it (`hub::HubSelf::still_with_node`): the same `hpk_`
///   key it said once healthy, and `/healthz`'s `local_node`. Not the
///   watchdog holding the port while the hub starts again, nor another hub,
///   nor a hub whose node a demotion ended or a revoke dropped.
///
/// That second check catches stale state and mistakes, not an impostor:
/// the `hpk_` key is public (`/pill.json`), so a program on the port that
/// replays it and `local_node: true` passes it. What bounds that is the
/// first check (the process this app started still runs, so still holds
/// the port) and the caller's (only the `main` window, on the hub's exact
/// origin). The first check bounds only a hub this app started: for one
/// adopted from another copy of the app there is no child, and
/// `Running::alive` is always true.
///
/// Anything else, or a proof that cannot be read safely, is `None`. The
/// proof is never logged; a hub that could not say which it is at the start
/// is said once (`hub::boot`'s line, and here the first time a page
/// asks), with no value.
#[tauri::command]
async fn host_proof(window: tauri::WebviewWindow, app: AppHandle) -> Option<String> {
    let (port, data, at_start) = {
        let shell = app.state::<Shell>();
        let mut hub = shell.hub.lock().unwrap_or_else(|e| e.into_inner());
        let running = hub.as_mut()?;
        if !running.alive() {
            return None;
        }
        let Some(at_start) = running.at_start.clone() else {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| hub::say(&shell.data, "a page asked for this machine's host proof, but the hub did not say which hub it is at its start; refused until Pill is opened again"));
            return None;
        };
        (running.port, shell.data.clone(), at_start)
    };
    let url = window.url().ok()?;
    if !host_proof::is_allowed_caller(window.label(), &url, port) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let now = hub::hub_self(port)?;
        at_start.still_with_node(&now).then(|| host_proof::read_host_proof(&data)).flatten()
    })
    .await
    .ok()
    .flatten()
}

/// From the hub's page in the main window: where this app's loopback media
/// proxy listens and its token (`media_proxy`), started on the first ask.
/// The page streams a file it reads over the relay through it, so the
/// WebView's player gets `206` ranges from a plain URL. Only for the `main`
/// window or a pop-out (`windows`) on the hub's exact origin.
#[tauri::command]
async fn media_proxy_info(window: tauri::WebviewWindow, app: AppHandle) -> Result<media_proxy::Info, String> {
    let port = app.state::<Shell>().workspace.port()?;
    let url = window.url().map_err(|_| "no page".to_owned())?;
    if !windows::is_allowed_caller(window.label(), &url, port) {
        return Err("not allowed".to_owned());
    }
    media_proxy::shared().await.map_err(|e| format!("the media proxy: {e}"))
}

/// This app, as the hub asks it to restart (`control`).
struct ThisApp(AppHandle);

impl control::Desk for ThisApp {
    fn restart(&self) -> Result<String, control::Refusal> {
        update::restart_desktop(&self.0)
    }

    fn leave(&self) {
        update::leave(&self.0);
    }

    fn download(&self, auto_restart: bool) -> Result<String, control::Refusal> {
        control::begun(self.0.state::<Shell>().updater.download(auto_restart))
    }

    fn schedule_restart(&self, delay_ms: u64, auto: bool) -> Result<String, control::Refusal> {
        control::outcome(self.0.state::<Shell>().updater.schedule_restart(delay_ms, auto))
    }

    fn cancel_restart(&self, auto: bool) -> Result<String, control::Refusal> {
        control::called_off(self.0.state::<Shell>().updater.cancel_restart(auto))
    }
}

/// What is told where the app's update stands, given a state of it.
type Stands = Arc<dyn Fn(&update::UpdaterState) + Send + Sync>;

/// Tells the hub (`board`) and the Menu Bar's menu where the app's update
/// stands. Called with the updater's own lock held (`UpdaterService::on_state`),
/// so nothing it does asks the updater for its state.
fn tell_of_update(app: &AppHandle, updater: &Arc<update::UpdaterService>, board: control::Board) -> Stands {
    let (app, updater) = (app.clone(), Arc::downgrade(updater));
    Arc::new(move |state| {
        let Some(updater) = updater.upgrade() else { return };
        let now = updater.standing(state);
        tray::offer_update(&app, now.restarts_to());
        board.show(now);
    })
}

/// How often what the updater does not tell is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// Looks at where the update stands every [`LOOK_EVERY`]: that this version
/// has proved itself, or that Pill is being moved, is no move of the update's.
/// One that was asked for, and could not go in for either, is then counted down.
fn watch_update(updater: &Arc<update::UpdaterService>, stands: Stands) {
    let updater = Arc::downgrade(updater);
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let Some(updater) = updater.upgrade() else { return };
            updater.ripen();
            updater.see(|state| stands(state));
        }
    });
}

/// Starts the hub, unless a start is under way.
fn start(app: AppHandle) {
    let boot = app.state::<Shell>().boot.clone();
    if let Some(finish) = try_begin(&boot, None) {
        boot_in_background(app, finish);
    }
}

/// Starts the hub off the main thread and shows what came of it. `finish`
/// is dropped once that has been shown on the main thread (or nothing is
/// shown: Pill quits meanwhile), so `starting` holds until then.
fn boot_in_background(app: AppHandle, finish: FinishBoot) {
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        // The first launch of a new shell, the old one kept beside it.
        let probation = update::swap_target().filter(|target| update::on_probation(target).is_some());
        let saved = shell.workspace.saved(&shell.data);
        if saved.mode != workspace::Mode::Local {
            return boot_with_no_hub(app.clone(), finish, &saved, probation);
        }
        let booted = hub::Programs::beside_app().and_then(|programs| hub::boot(&shell.data, &programs.with_resources(shell.resources.as_deref()).with_control(shell.control.clone()), &shell.starts, &shell.quitting));
        let handle = app.clone();
        match booted {
            Ok(running) => {
                shell.workspace.show(workspace::Page::local(&running, &shell.data, &saved));
                {
                    // Decided under `shell.hub`, as the quit's `stop_hub` takes it: either the quit
                    // finds this hub there and stops it, or it is stopped here, never left running.
                    let mut hub = shell.hub.lock().unwrap_or_else(|e| e.into_inner());
                    if shell.quitting.load(Ordering::SeqCst) {
                        // Pill quit while the hub started: no window opens.
                        running.stop();
                        return;
                    }
                    *hub = Some(running);
                }
                let _ = app.run_on_main_thread(move || {
                    show_app(&handle, None);
                    drop(finish);
                });
                match probation {
                    Some(target) => settle_after_probation(app.clone(), target),
                    None => came_up(&shell),
                }
            }
            Err(err) => {
                hub::say(&shell.data, &err);
                if shell.quitting.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(target) = probation {
                    put_back(&app, &target, Some(finish));
                    return;
                }
                shell.updater.boot_failed();
                let _ = app.run_on_main_thread(move || {
                    show_failure(&handle);
                    drop(finish);
                });
            }
        }
    });
}

/// This version has come up, past its probation when it had one: an add to the
/// applications menu is finished first, since from then on the updater swaps
/// the file the menu opens.
fn came_up(shell: &Shell) {
    #[cfg(target_os = "linux")]
    if let Some(appimage) = &shell.appimage {
        appimage.on_boot_healthy();
    }
    shell.updater.start();
}

/// As Pill ends, with its hub stopped: lets the single-instance lock go, and a
/// staged update goes in, and Pill opens again when the quit was for that. Added
/// to the applications menu and not opened from there yet, it opens from there,
/// once the update is in: one restart does both. On Windows the lock goes over
/// to the helper that puts the update in, and is never free between.
fn hand_over(shell: &Shell) {
    #[cfg(windows)]
    {
        let instance = take_instance(shell);
        if let Some(helper) = shell.updater.quitting(true) {
            if let Err(err) = win_swap::lend(helper, instance.as_ref()) {
                hub::say(&shell.data, &format!("shell update: not put in: its helper was not told to go on: {err}"));
                if let Some(target) = update::swap_target().filter(|_| shell.updater.reopens()) {
                    let _ = update::relaunch(&target);
                }
            }
        }
    }
    #[cfg(not(windows))]
    drop(take_instance(shell));
    #[cfg(target_os = "linux")]
    if let Some(appimage) = &shell.appimage {
        let reopens = appimage.reopens(shell.updater.reopens());
        let swap = shell.updater.quitting(!reopens);
        return appimage.quitting(reopens, swap.map(|helper| helper.id()));
    }
    #[cfg(not(windows))]
    drop(shell.updater.quitting(true));
}

/// A launch while this computer is connected to another device, or choosing:
/// no hub is started, and the window opens on the app's own page. A new
/// version has come up once that page has loaded.
fn boot_with_no_hub(app: AppHandle, finish: FinishBoot, saved: &workspace::Saved, probation: Option<PathBuf>) {
    let shell = app.state::<Shell>();
    let handle = app.clone();
    match workspace::boot(&shell, saved) {
        Ok(page) => {
            shell.workspace.show(page);
            let _ = app.run_on_main_thread(move || {
                show_app(&handle, None);
                drop(finish);
            });
            match probation {
                Some(target) => settle_once_loaded(app.clone(), target, true),
                None => came_up(&shell),
            }
        }
        Err(err) => {
            hub::say(&shell.data, &err);
            if shell.quitting.load(Ordering::SeqCst) {
                return;
            }
            if let Some(target) = probation {
                return put_back(&app, &target, Some(finish));
            }
            shell.updater.boot_failed();
            let _ = app.run_on_main_thread(move || {
                show_failure(&handle);
                drop(finish);
            });
        }
    }
}

/// How long the page of a new shell with no hub here may take to load.
const LOADS_IN: std::time::Duration = std::time::Duration::from_secs(120);

/// As `settle_after_probation`, where there is no hub to watch: the old shell
/// is dropped once the window's page has loaded. If it never does, the old
/// one is put back where this version started so (`began`); one that came up
/// here and was then connected to another device is left as it is, and the
/// next launch decides.
fn settle_once_loaded(app: AppHandle, target: PathBuf, began: bool) {
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let until = std::time::Instant::now() + LOADS_IN;
        while !shell.workspace.is_loaded() && !shell.quitting.load(Ordering::SeqCst) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if shell.quitting.load(Ordering::SeqCst) {
            return;
        }
        if !shell.workspace.is_loaded() {
            hub::say(&shell.data, "the page of this new version did not load");
            if began {
                put_back(&app, &target, None);
            }
            return;
        }
        if let Err(err) = update::settle(&target, true) {
            hub::say(&shell.data, &format!("dropping the old app: {err}"));
        }
        came_up(&shell);
    });
}

/// How long a new shell's hub may stay on the watchdog's probation.
const PROBATION_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// What a new version on probation comes to, by how its hub stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probation {
    /// The watchdog has not decided yet.
    Waits,
    /// Its hub stayed up: the old version goes.
    Keep,
    /// Its hub went away: the old version is back.
    PutBack,
    /// No hub is meant to run here any more: its page decides.
    ByItsPage,
}

/// `alive`: the hub here runs, read before `local`, whether Pill still runs
/// on this computer: connecting elsewhere takes the hub away on purpose, and
/// only once the mode is no longer local.
fn probation(alive: bool, local: bool, pending: bool) -> Probation {
    match (local, alive, pending) {
        (false, _, _) => Probation::ByItsPage,
        (true, false, _) => Probation::PutBack,
        (true, true, true) => Probation::Waits,
        (true, true, false) => Probation::Keep,
    }
}

/// Waits for the watchdog to end the hub's probation (its
/// `upgrade/pending.json` gone): the old shell is dropped if the hub is
/// still up then, put back if the hub went away by itself (`probation`).
fn settle_after_probation(app: AppHandle, target: PathBuf) {
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let pending = shell.data.join("hub").join("upgrade").join("pending.json");
        let stands = || {
            let alive = shell.hub.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_some_and(hub::Running::alive);
            probation(alive, shell.workspace.saved(&shell.data).mode == workspace::Mode::Local, pending.exists())
        };
        let until = std::time::Instant::now() + PROBATION_FOR;
        let mut now = stands();
        while now == Probation::Waits && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(500));
            now = stands();
        }
        if shell.quitting.load(Ordering::SeqCst) {
            return;
        }
        match now {
            Probation::Waits => {}
            Probation::ByItsPage => settle_once_loaded(app.clone(), target, false),
            Probation::PutBack => {
                hub::say(&shell.data, "the hub of this new version did not stay up");
                put_back(&app, &target, None);
            }
            Probation::Keep => {
                if let Err(err) = update::settle(&target, true) {
                    hub::say(&shell.data, &format!("dropping the old app: {err}"));
                }
                came_up(&shell);
            }
        }
    });
}

/// Puts the old shell back and starts it in place of this one. This copy
/// stops its hub and lets the single-instance lock go first (on Windows to the
/// helper that puts the old one back), so the old shell (whatever its version)
/// starts as the one copy and its own hub.
/// `finish`, from a start that failed, ends that start once the page saying
/// Pill could not start is shown (or this copy exits).
fn put_back(app: &AppHandle, target: &std::path::Path, finish: Option<FinishBoot>) {
    let shell = app.state::<Shell>();
    if shell.quitting.load(Ordering::SeqCst) {
        return;
    }
    // Asked once: the helper that opened this copy could not.
    #[cfg(windows)]
    let asked = if win_swap::gave_up() { Err("it could not be put back a moment ago".to_owned()) } else { update::settle(target, false) };
    #[cfg(not(windows))]
    let asked = update::settle(target, false);
    let relaunched = asked.and_then(|()| {
        // The version before keeps its token with the page, and writes it
        // there only when nothing is: this one's entry has none to give it.
        // Only at the hub's own address: the app's own page is at another.
        if shell.workspace.page().is_some_and(|page| page.facts.mode == workspace::Mode::Local) {
            if let Some(window) = app.get_webview_window(notify::MAIN) {
                let _ = window.eval(script::FORGET_HUB);
            }
        }
        // Opened below: nothing this version staged goes in under it.
        shell.updater.stand_down();
        begin_shutdown(&shell);
        stop_hub(&shell);
        update::reopen(&shell.data, target, take_instance(&shell))
    });
    match relaunched {
        Ok(()) => {
            tray::quitting(app);
            shell.quitting.store(true, Ordering::SeqCst);
            // On Windows it is back once this copy has ended, and its helper says so.
            hub::say(&shell.data, if cfg!(windows) { "the previous version is being put back" } else { "the previous version is back" });
            app.exit(0);
        }
        Err(err) => {
            hub::say(&shell.data, &format!("putting the previous version back: {err}"));
            // The lock was let go before the relaunch: taken again, never with
            // `shell.instance` held while `acquire` waits.
            let need_reacquire = shell.instance.lock().unwrap_or_else(|e| e.into_inner()).is_none();
            if need_reacquire && !shell.quitting.load(Ordering::SeqCst) {
                let handle = app.clone();
                match single_instance::acquire(&shell.data, move || activate_existing(&handle)) {
                    single_instance::Outcome::Primary(guard) => {
                        let mut instance = shell.instance.lock().unwrap_or_else(|e| e.into_inner());
                        if shell.quitting.load(Ordering::SeqCst) || instance.is_some() {
                            drop(instance);
                            guard.release();
                        } else {
                            *instance = Some(guard);
                        }
                    }
                    single_instance::Outcome::Secondary { activated: true } => {
                        // Another copy started meanwhile and was brought forward: it is the one copy now.
                        hub::say(&shell.data, "another copy of Pill started meanwhile; this one ends");
                        tray::quitting(app);
                        shell.quitting.store(true, Ordering::SeqCst);
                        app.exit(0);
                        return;
                    }
                    // `acquire` has logged why; this copy runs on without the lock, to show the failure page.
                    single_instance::Outcome::Secondary { activated: false } => {}
                    single_instance::Outcome::Unavailable => {}
                }
            }
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                show_failure(&handle);
                drop(finish);
            });
        }
    }
}

/// From now on a copy opened is told this one is quitting, and waits for it.
fn begin_shutdown(shell: &Shell) {
    if let Some(guard) = shell.instance.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        guard.begin_shutdown();
    }
}

/// Stops the hub, holding `shell.hub` while it drains (up to `hub::DRAIN_FOR`):
/// a `put_back` and a quit at the same time are serialized here, so neither
/// lets the single-instance lock go (`take_instance`, after this) before
/// the hub has finished draining. One still starting is stopped the same way
/// (`hub::Starts`), and the thread that starts it finds it stopped.
fn stop_hub(shell: &Shell) {
    let mut hub = shell.hub.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(running) = hub.take() {
        running.stop();
    }
    shell.starts.stop();
    drop(hub);
}

/// The single-instance lock, no longer this copy's to hold: once it is dropped
/// `desktop-instance.json` is removed, then the lock let go.
fn take_instance(shell: &Shell) -> Option<single_instance::Guard> {
    shell.instance.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// What another copy of Pill being opened brings forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivationTarget {
    /// The main window.
    ShowMain,
    /// The page saying Pill could not start.
    ShowFailure,
    /// The app alone (on macOS): no main window and no failure page to show.
    /// Usually the hub still starts, and what it opens takes focus when it is
    /// up; but with neither window and no start under way (e.g. the failure
    /// page could not be created) it is this too, and nothing opens.
    AppOnly,
}

/// The main window when there is one; else, once no start is under way, the
/// page saying Pill could not start. While the hub starts (at launch, or again
/// from "Try again" with that page hidden) the page is never brought back.
fn activation_target(has_main: bool, has_failure: bool, starting: bool) -> ActivationTarget {
    if has_main {
        ActivationTarget::ShowMain
    } else if has_failure && !starting {
        ActivationTarget::ShowFailure
    } else {
        ActivationTarget::AppOnly
    }
}

/// Another copy of Pill was opened: this one's window comes forward
/// (`activation_target`). Called on the single-instance listener's thread:
/// the work is the main thread's.
fn activate_existing(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        // Before `setup` there is no shell yet: as good as starting.
        let starting = handle.try_state::<Shell>().is_none_or(|shell| shell.boot.lock().unwrap_or_else(|e| e.into_inner()).starting);
        // A pop-out keeping the app running with `main` closed (`windows`) counts as `main`: `tray::show_main` opens
        // it again.
        let has_main = handle.get_webview_window(notify::MAIN).is_some() || windows::has_popouts(&handle);
        let has_failure = handle.get_webview_window("failure").is_some();
        match activation_target(has_main, has_failure, starting) {
            ActivationTarget::ShowMain => tray::show_main(&handle, None),
            ActivationTarget::ShowFailure => show_failure(&handle),
            ActivationTarget::AppOnly => {
                #[cfg(target_os = "macos")]
                let _ = handle.show();
            }
        }
    });
}

/// The page saying Pill could not start, closed once the main window is up
/// (the main window keeps the app from being asked to exit as it closes).
fn close_failure(app: &AppHandle) {
    if let Some(failure) = app.get_webview_window("failure") {
        let _ = failure.close();
    }
}

/// Where a window stood, and how large: the one made in its place is the same.
#[derive(Clone, Copy, Debug)]
struct Placed {
    /// The monitor it was on.
    on: Option<window_bounds::Screen>,
    at: Option<tauri::PhysicalPosition<i32>>,
    size: Option<tauri::PhysicalSize<u32>>,
    maximized: bool,
    fullscreen: bool,
}

impl Placed {
    fn of(window: &tauri::WebviewWindow) -> Option<Placed> {
        let (maximized, fullscreen) = (window.is_maximized().unwrap_or(false), window.is_fullscreen().unwrap_or(false));
        Some(Placed { on: window_bounds::Screen::of(window), at: window.outer_position().ok(), size: window.inner_size().ok(), maximized, fullscreen })
    }

    /// A maximized or full window's own size is the screen's: made so again, at the size it opens at otherwise.
    fn put(self, window: &tauri::WebviewWindow) {
        window_bounds::settle(window, window_bounds::MAIN, self.on, self.at, self.size.filter(|_| !(self.maximized || self.fullscreen)));
        if self.fullscreen {
            let _ = window.set_fullscreen(true);
        } else if self.maximized {
            let _ = window.maximize();
        }
    }
}

/// Whether the main window's page is offered the applications menu
/// (`appimage`): in Pill's own AppImage alone, once it may ask.
fn offer_appimage(app: &AppHandle, shell: &Shell, port: u16) -> bool {
    #[cfg(target_os = "linux")]
    if shell.appimage.is_some() {
        return match appimage::allow_ipc(app, port) {
            Ok(()) => true,
            Err(err) => {
                // The app still runs; it is not added to the menu from here.
                hub::say(&shell.data, &err);
                false
            }
        };
    }
    let _ = (app, shell, port);
    false
}

/// The main window on the page there is now (`workspace::Page`): brought
/// forward, or made, in the place of the one before it when given one.
fn show_app(app: &AppHandle, place: Option<Placed>) {
    if let Some(window) = app.get_webview_window(notify::MAIN) {
        let _ = window.show();
        let _ = window.set_focus();
        close_failure(app);
        return;
    }
    let shell = app.state::<Shell>();
    let Some(page) = shell.workspace.page() else {
        show_failure(app);
        return;
    };
    let port = page.port;
    let origin = script::origin(port);
    // Opened again from a pop-out (`windows`): on the route it asked for.
    let Ok(url) = Url::parse(&format!("{origin}/{}", windows::take_main_hash(app))) else {
        show_failure(app);
        return;
    };
    if let Err(err) = notify::allow_ipc(app, port) {
        // The app still runs; it shows no native notifications.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = media_proxy::allow_ipc(app, port) {
        // The app still runs; media over the relay is read whole instead.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = files_native::allow_ipc(app, port) {
        // The app still runs; files are shown through the hub and not dragged out.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = windows::allow_ipc(app, port) {
        // The app still runs; nothing opens in a window of its own.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = outside::allow_ipc(app, port) {
        // The app still runs; its links are the web view's to ask for, as a framed site's are.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = offstage::allow_ipc(app, port) {
        // The app still runs; the Library draws its files as it does where there is no view for them.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = oauth_capture::allow_ipc(app, port) {
        // The app still runs; a sign-in's address is pasted instead.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = workspace::allow_ipc(app, port) {
        // The app still runs; it cannot be connected to another device, or to this computer again.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = update::allow_ipc(app, port) {
        // The app still runs, and updates at the next quit; its page cannot say how that goes.
        hub::say(&shell.data, &err);
    }
    if let Err(err) = i18n::allow_ipc(app, port) {
        // The app still runs; the Menu Bar and the menus stay in the language they are in.
        hub::say(&shell.data, &err);
    }
    let in_appimage = offer_appimage(app, &shell, port);
    // The proof's IPC only when the page is offered the hooks that use it.
    // The Menu Bar popover's page and the companion's settings (never the host proof).
    tray::page_ready(app, &page);
    let here_machine = page.here.as_deref().filter(|_| match host_proof::allow_ipc(app, port) {
        Ok(()) => true,
        Err(err) => {
            // The app still runs; steps that need this machine's screen say so.
            hub::say(&shell.data, &err);
            false
        }
    });
    let (size, smallest) = window_bounds::opening(window_bounds::Screen::first(app), window_bounds::MAIN);
    // Opened again while Pill runs: its title bar as the page last had it, before the page has loaded.
    let chrome = windows::chrome(app);
    let builder = script::freeze_main_frame(WebviewWindowBuilder::new(app, notify::MAIN, WebviewUrl::External(url)))
        .title("Pill")
        .inner_size(size.0, size.1)
        .min_inner_size(smallest.0, smallest.1)
        // The page's own drag and drop (references, putting rows in order): on Windows the webview would take every
        // drop for itself otherwise.
        .disable_drag_drop_handler()
        // Shown once it is fitted to its monitor.
        .visible(place.is_none() && !window_bounds::MEASURED)
        .theme(chrome.theme)
        .initialization_script(script::init_script_main(&page, here_machine, in_appimage))
        .on_page_load(|window, load| {
            if matches!(load.event(), tauri::webview::PageLoadEvent::Finished) {
                window.app_handle().state::<Shell>().workspace.has_loaded();
            }
            oauth_capture::on_page_load(window.app_handle(), load.event())
        });
    let builder = data_dir::attach(builder, app);
    let builder = windows::plain_title_bar(builder);
    let builder = attach_navigation(builder, port);
    let builder = permissions::attach(builder, port);
    match downloads::attach(builder, port).build() {
        Ok(window) => {
            windows::dress(&window, chrome.ground);
            downloads::hold(&window, Some(port));
            if let Some(place) = place {
                place.put(&window);
                let _ = window.show();
                let _ = window.set_focus();
            } else {
                window_bounds::settle(&window, window_bounds::MAIN, None, None, None);
                let _ = window.show();
            }
            window_bounds::follow(&window, window_bounds::MAIN);
            notify::watch_focus(&window);
            tray::watch_main_close(&window);
            oauth_capture::watch_main_gone(&window);
            close_failure(app);
        }
        Err(err) => {
            hub::say(&shell.data, &format!("the window: {err}"));
            show_failure(app);
        }
    }
}

/// What the window does with a navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavAction {
    /// The hub's own page.
    Allow,
    /// A `blob:` the hub's page made: saved, never shown. Linux alone is asked here before an `<a download>` saves
    /// (`downloads::hold`); where nothing can save it from here, it goes nowhere.
    Download,
    /// A link off the hub's origin: the person's own browser.
    OpenOutside,
    /// Anything else (`file:`, `data:`, `javascript:`, another origin's `blob:`, `blob:null`): nowhere.
    Block,
}

/// Whether an address is on the hub's own origin: `http://127.0.0.1:<port>`, no user or password.
fn is_hub_page(url: &Url, port: u16) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == Some(port) && url.username().is_empty() && url.password().is_none()
}

/// Where a navigation in the window may go: the hub's origin (`http://127.0.0.1:<port>`, no user or password) stays;
/// `http`, `https` and `mailto` elsewhere open outside; nothing else goes anywhere.
///
/// A `blob:` the hub's origin made is never a page here, on any system: an HTML or SVG file in one would run as the
/// hub's page. WebKitGTK asks before an `<a download>` of one saves, so there it becomes a download and nothing else
/// (`downloads::hold`). On macOS 11.3+ wry hands such a link to WKWebView's download (`shouldPerformDownload`) without
/// asking `on_navigation`; macOS 11.0–11.2 has no such download, and Windows' WebView2 downloads apart from navigation:
/// one asked about there goes nowhere. What a download may save, and where, is `downloads`' to say.
fn allow_navigation(url: &Url, port: u16) -> NavAction {
    match url.scheme() {
        _ if is_hub_page(url, port) => NavAction::Allow,
        // `blob:<origin>/<uuid>`: the origin that made it is its path, parsed as an address of its own.
        "blob" => match Url::parse(url.path()) {
            Ok(inner) if is_hub_page(&inner, port) => NavAction::Download,
            _ => NavAction::Block,
        },
        "http" | "https" | "mailto" => NavAction::OpenOutside,
        _ => NavAction::Block,
    }
}

/// `allow_navigation`, with what goes outside handed to `open`: the one place a navigation opens anything.
fn follow(url: &Url, port: u16, open: impl FnOnce(&str)) -> NavAction {
    let action = allow_navigation(url, port);
    if action == NavAction::OpenOutside {
        open(url.as_str());
    }
    action
}

/// Whether a frame inside the hub's page loads this in place (a live view, a document): an `https` page, the hub's own,
/// or the empty and the written-out page a frame's own page makes. Never another's `http`: every site the hub's page
/// frames is `https`, and a framed site has no business with what else listens on this computer or its network. Which
/// sites the hub's page may frame is its policy's to say (`front.rs`, `frame-src`), and WebKit holds a frame to that
/// before it asks here; what a framed page frames in turn, this alone holds. Anything else a frame goes to is held to
/// `allow_navigation`, as the window is, and opens nothing outside unless the person pressed for it.
///
/// wry asks `on_navigation` of a frame too on macOS and Linux, never saying it is one, so a live view would open in the
/// browser and leave its frame empty: `frames` (macOS) and `downloads::hold` (Linux) answer for frames instead.
/// Windows' WebView2 asks of the window alone.
#[cfg_attr(windows, allow(dead_code))]
fn loads_in_frame(url: &Url, port: u16) -> bool {
    match url.scheme() {
        "https" => true,
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        _ => is_hub_page(url, port),
    }
}

/// What the window does with a page's ask for a window of its own (`window.open`, `<a target="_blank">`). Neither
/// opens one here: it would have none of the handlers Pill's own windows have (`windows::pill_window_open`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewWindowAction {
    /// A link off the hub's origin: the person's own browser.
    OpenOutside,
    /// The hub's own page, any `blob:` (on Linux too), anything else: nowhere.
    Block,
}

/// Where an ask for a new window goes: what `allow_navigation` sends outside goes there, nothing else anywhere.
fn allow_new_window(url: &Url, port: u16) -> NewWindowAction {
    match allow_navigation(url, port) {
        NavAction::OpenOutside => NewWindowAction::OpenOutside,
        NavAction::Allow | NavAction::Download | NavAction::Block => NewWindowAction::Block,
    }
}

/// The answer to one ask for a new window: always no, once `open` has had an address that goes outside.
fn answer_new_window<R: Runtime>(url: &Url, port: u16, open: impl FnOnce(&str)) -> NewWindowResponse<R> {
    match allow_new_window(url, port) {
        NewWindowAction::OpenOutside => open(url.as_str()),
        NewWindowAction::Block => {}
    }
    NewWindowResponse::Deny
}

/// Holds where a window on the hub's page may go, and the new windows it asks for, to the rules above. With no
/// new-window handler wry drops every ask, and the link with it.
///
/// The page's own links do not come this way (`outside`): what does is a framed site's, or the page's with no script or
/// no command to take it. A link opens outside once, whichever handler hears of it. `window.open` reaches the
/// new-window handler alone, on every system. So does a click on `<a target="_blank">`, but on macOS: WKWebView asks
/// `on_navigation` first, and asks for the window only when that said yes (the hub's own page, refused here). On Linux
/// `downloads::hold` answers navigations in place of this handler once the window is made, by the same `follow`; a load
/// it let go on and refused later opens outside from there, and one it had answered already does not again. What a
/// frame inside the page goes to is `loads_in_frame`'s to say first.
fn attach_navigation<'a, R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'a, R, M>, port: u16) -> WebviewWindowBuilder<'a, R, M> {
    builder
        .on_navigation(move |url| follow(url, port, open_outside) == NavAction::Allow)
        .on_new_window(move |url, _| answer_new_window(&url, port, open_outside))
}

/// Lets a window that shows no page of the hub's open no other, here or outside.
fn refuse_new_windows<'a, R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'a, R, M>) -> WebviewWindowBuilder<'a, R, M> {
    builder.on_new_window(|_, _| NewWindowResponse::Deny)
}

/// The page saying Pill could not start, opened, or brought back (hidden
/// while "Try again" started the hub, or minimized) and focused.
fn show_failure(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("failure") {
        #[cfg(target_os = "macos")]
        let _ = app.show();
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let failure = script::freeze_main_frame(WebviewWindowBuilder::new(app, "failure", WebviewUrl::App("index.html".into()))).title("Pill").inner_size(480.0, 320.0).resizable(false);
    let failure = match script::failure_words(i18n::current()) {
        Some(words) => failure.initialization_script(words),
        None => failure,
    };
    let failure = data_dir::attach(failure, app);
    let failure = refuse_new_windows(failure);
    let failure = permissions::refuse_all(failure);
    match downloads::refuse_all(failure).build() {
        Ok(window) => downloads::hold(&window, None),
        Err(err) => hub::say(&app.state::<Shell>().data, &format!("the window: {err}")),
    }
}

/// How many links the hub's page, and how many the web views, may open outside at once; and how long until each may one
/// more.
const PAGE_OPENS_AT_ONCE: u32 = 10;
const VIEW_OPENS_AT_ONCE: u32 = 3;
const OPEN_EVERY: Duration = Duration::from_secs(1);

/// The links that may still open outside. The sites framed in the hub's page ask the web view for windows of their own.
/// On macOS and Linux it takes a press, which is good for more than one, and on Windows none: a page that never stops
/// asking gets no browser tab for each. What the hub's page asks for itself (`outside`) is counted apart, so a framed
/// site that has used up the web views' leaves the person's own links as they were.
struct Opens {
    /// The most at once.
    most: u32,
    left: u32,
    /// Since when the next one is on its way back; None before the first.
    since: Option<Instant>,
    /// That one was not opened has been said, and none has opened since.
    said: bool,
}

static PAGE_OPENS: Mutex<Opens> = Mutex::new(Opens::new(PAGE_OPENS_AT_ONCE));
static VIEW_OPENS: Mutex<Opens> = Mutex::new(Opens::new(VIEW_OPENS_AT_ONCE));

impl Opens {
    const fn new(most: u32) -> Opens {
        Opens { most, left: most, since: None, said: false }
    }

    /// Whether one more may open at `now`, which then counts.
    fn take(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        let back = u32::try_from(now.saturating_duration_since(since).as_secs() / OPEN_EVERY.as_secs()).unwrap_or(u32::MAX);
        if self.left.saturating_add(back) >= self.most {
            (self.left, self.since) = (self.most, Some(now));
        } else {
            (self.left, self.since) = (self.left + back, Some(since + OPEN_EVERY * back));
        }
        let may = self.left > 0;
        self.left = self.left.saturating_sub(1);
        may
    }
}

/// A link a web view was asked for opens in the person's own browser, unless too many just have (`Opens`).
fn open_outside(url: &str) {
    if may_open(&VIEW_OPENS) {
        launch_outside(url);
    }
}

/// As `open_outside`, for the hub's page's own ask (`outside`).
fn open_for_page(url: &str) {
    if may_open(&PAGE_OPENS) {
        launch_outside(url);
    }
}

fn may_open(opens: &Mutex<Opens>) -> bool {
    let mut opens = opens.lock().unwrap_or_else(|e| e.into_inner());
    let may = opens.take(Instant::now());
    if !std::mem::replace(&mut opens.said, !may) && !may {
        eprintln!("pill-desktop: too many links at once: some were not opened");
    }
    may
}

/// Hands an address (`http`, `https` or `mailto`) to the system.
fn launch_outside(url: &str) {
    #[cfg(all(unix, not(target_os = "macos")))]
    files_native::open_address(url);
    #[cfg(any(target_os = "macos", windows))]
    {
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("/usr/bin/open");
            c.arg("--");
            c
        } else {
            let mut c = std::process::Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        };
        // Waited for on a thread of its own: one nobody waits for stays in the process table until Pill quits.
        if let Ok(mut child) = cmd.arg(url).spawn() {
            std::thread::spawn(move || child.wait());
        }
    }
}

/// Whether an `ExitRequested` begins the shutdown (R2-N1): only when the exit
/// was not prevented.
fn should_begin_shutdown_on_exit_requested(prevented: bool) -> bool {
    !prevented
}

fn main() {
    // The copy of this program that puts an update in: no app, no lock, no hub.
    #[cfg(windows)]
    if let Some(code) = win_swap::run_helper() {
        std::process::exit(code);
    }
    // Told of a folder it cannot use, Pill does not start, rather than on the person's own.
    let web_store = match data_dir::WebStore::for_launch() {
        Ok(store) => store,
        Err(err) => {
            eprintln!("pill-desktop: {err}");
            std::process::exit(2);
        }
    };
    // Filled once the single-instance lock is taken, between `build` and
    // `run`: Tauri runs `setup` inside `run` (on the event loop's `Ready`).
    let instance: Arc<Mutex<Option<single_instance::Guard>>> = Arc::default();
    let for_setup = instance.clone();
    let app = tauri::Builder::default()
        .manage(web_store)
        .invoke_handler(tauri::generate_handler![
            retry,
            host_proof,
            media_proxy_info,
            notify::pill_notify_permission,
            notify::pill_notify_request_permission,
            notify::pill_notify_show,
            notify::pill_notify_dismiss,
            notify::pill_notify_set_badge,
            notify::pill_window_is_focused,
            notify::pill_notify_quick_replies,
            notify::pill_notify_quick_replies_done,
            files_native::pill_files_reveal,
            files_native::pill_files_open_default,
            files_native::pill_files_stage_drag,
            files_native::pill_files_start_drag,
            tray::pill_companion_get_state,
            tray::pill_companion_set_tray,
            tray::pill_companion_set_close_to_tray,
            tray::pill_companion_set_hotkey,
            tray::pill_hotkey_set_recording,
            tray::pill_hotkey_open_permissions,
            tray::pill_tray_set_status,
            tray::pill_tray_open_main,
            tray::pill_tray_hide,
            tray::pill_app_quit,
            windows::pill_window_open,
            windows::pill_window_focus_main,
            windows::pill_window_close,
            windows::pill_window_set_theme,
            windows::pill_window_list,
            outside::pill_open_outside,
            offstage::pill_offstage_open,
            offstage::pill_offstage_paint,
            offstage::pill_offstage_close,
            oauth_capture::oauth_capture_start,
            oauth_capture::oauth_capture_cancel,
            workspace::pill_workspace_connect,
            workspace::pill_workspace_disconnect,
            workspace::pill_workspace_use_this_computer,
            workspace::pill_workspace_retry,
            workspace::pill_workspace_rename,
            update::pill_updater_get_state,
            update::pill_updater_check,
            update::pill_updater_download,
            update::pill_updater_cancel,
            update::pill_updater_restart,
            update::pill_updater_cancel_restart,
            update::pill_updater_set_channel,
            i18n::set_app_locale,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_get_state,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_add,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_restart,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_remove,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_undo_remove,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_dismiss,
            #[cfg(target_os = "linux")]
            appimage::pill_appimage_ack_notice,
        ])
        // The Menu Bar's menu, heard once here (a tray built again would add its handler again).
        .on_menu_event(tray::on_menu_event)
        .setup(move |app| {
            notify::init(app.handle());
            files_native::init();
            let data = data_dir::of(app)?;
            std::fs::create_dir_all(&data)?;
            let resources = app.path().resource_dir().ok();
            // Off by default: the tray goes up and the shortcut in only when the person turned them on. The language
            // the app was left in is taken up here too.
            tray::init(app.handle(), &data);
            let instance = for_setup.lock().unwrap_or_else(|e| e.into_inner()).take();
            let updater = update::UpdaterService::new(&data);
            // Its port is taken before the hub is started, which is told it.
            let bound = control::bind().map_err(|err| hub::say(&data, &format!("the hub is not told of the app's own update: {err}"))).ok();
            let control = bound.as_ref().map(control::Bound::access);
            let board = control::Board::new(updater.standing(&updater.state()));
            let stands = tell_of_update(app.handle(), &updater, board.clone());
            let to_page = app.handle().clone();
            let told = stands.clone();
            updater.on_state(move |state| {
                let _ = to_page.emit_to(notify::MAIN, update::STATE_EVENT, state);
                told(state);
            });
            // The countdown's end quits Pill whether or not a window is open.
            let to_leave = app.handle().clone();
            updater.on_due(move || update::leave(&to_leave));
            if let Some(bound) = bound {
                tauri::async_runtime::spawn(bound.serve(board, Arc::new(ThisApp(app.handle().clone()))));
            }
            watch_update(&updater, stands);
            #[cfg(target_os = "linux")]
            let appimage = appimage::AppImageService::new(&data, &updater);
            #[cfg(target_os = "linux")]
            if let Some(appimage) = &appimage {
                let to_page = app.handle().clone();
                appimage.on_state(move |state| {
                    let _ = to_page.emit_to(notify::MAIN, appimage::STATE_EVENT, state);
                });
            }
            app.manage(Shell {
                data,
                resources,
                hub: Mutex::new(None),
                starts: hub::Starts::default(),
                workspace: workspace::State::default(),
                boot: Arc::default(),
                quitting: AtomicBool::new(false),
                instance: Mutex::new(instance),
                updater,
                control,
                #[cfg(target_os = "linux")]
                appimage,
            });
            app.manage(windows::PopoutState::new(app.handle()));
            app.manage(oauth_capture::for_app(app.handle()));
            start(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app");
    // One copy at a time, decided before anything starts (no tray, shortcut,
    // notifications or hub): another copy already running is brought
    // forward and this one ends, its event loop never run.
    let data = data_dir::of(&app);
    let outcome = match &data {
        Ok(data) => match std::fs::create_dir_all(data) {
            Ok(()) => {
                let handle = app.handle().clone();
                single_instance::acquire(data, move || activate_existing(&handle))
            }
            // Stderr alone, here and below: with no data folder there is no log to keep it in.
            Err(err) => {
                eprintln!("pill-desktop: {}: {err}", data.display());
                single_instance::Outcome::Unavailable
            }
        },
        Err(err) => {
            eprintln!("pill-desktop: the app's data folder: {err}");
            single_instance::Outcome::Unavailable
        }
    };
    match outcome {
        single_instance::Outcome::Secondary { activated } => {
            if let (true, Ok(data)) = (activated, &data) {
                hub::say(data, "Pill is already running; its window was brought forward");
            }
            return;
        }
        single_instance::Outcome::Primary(guard) => {
            // An update that was cut short is undone before anything of this copy starts, by a helper that opens Pill again.
            #[cfg(windows)]
            let guard = match &data {
                Ok(data) => match win_swap::at_start(data, guard) {
                    Some(guard) => guard,
                    None => return,
                },
                Err(_) => guard,
            };
            *instance.lock().unwrap_or_else(|e| e.into_inner()) = Some(guard);
        }
        single_instance::Outcome::Unavailable => {}
    }
    app.run(move |app, event| match event {
        // The main window made again for another mode (`workspace`): the last one closing is no quit.
        RunEvent::ExitRequested { code: None, ref api, .. } if app.try_state::<Shell>().is_some_and(|shell| shell.workspace.holds_exit()) => api.prevent_exit(),
        RunEvent::ExitRequested { .. } => {
            // R2-N1: the Menu Bar is told Pill quits and the single-instance guard says `EXITING` only when the
            // exit goes ahead. The one `api.prevent_exit()` is decided first (`windows`): the last pop-out closing
            // with `main` gone opens `main` again instead, so closing `main` may still hide it to the Menu Bar and a
            // copy opened next still brings this one forward. ("Try again" never gets here: it hides the page rather
            // than closing the last window.)
            let prevented = windows::on_run_event(app, &event);
            if should_begin_shutdown_on_exit_requested(prevented) {
                tray::quitting(app);
                // A copy opened from now on waits rather than bringing this one forward.
                if let Some(shell) = app.try_state::<Shell>() {
                    begin_shutdown(&shell);
                }
            }
        }
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } => {
            downloads::window_closed(&label);
            offstage::window_closed(&label);
        }
        // The Dock icon with the window hidden to the Menu Bar: the window comes back.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { has_visible_windows: false, .. } => tray::show_main(app, None),
        RunEvent::Exit => {
            tray::quitting(app);
            if let Some(captures) = app.try_state::<oauth_capture::Captures>() {
                captures.shutdown();
            }
            downloads::quitting();
            offstage::quitting();
            if let Some(shell) = app.try_state::<Shell>() {
                shell.quitting.store(true, Ordering::SeqCst);
                // A copy opened while the hub drains waits for this one rather than bringing it forward.
                begin_shutdown(&shell);
                stop_hub(&shell);
                // What came on disk while the hub drained.
                downloads::finish_quitting();
                hand_over(&shell);
            }
            // Setup never ran: the lock taken before it is let go here.
            drop(instance.lock().unwrap_or_else(|e| e.into_inner()).take());
            files_native::cleanup_on_exit();
        }
        _ => {}
    });
}

#[cfg(test)]
mod boot_tests {
    use super::{activation_target, begin_retry, probation, should_begin_shutdown_on_exit_requested, try_begin, ActivationTarget, BootState, Probation};
    #[cfg(unix)]
    use super::{stop_hub, Shell};
    #[cfg(unix)]
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::sync::oneshot::{self, error::TryRecvError};

    fn starting(boot: &Arc<Mutex<BootState>>) -> bool {
        boot.lock().unwrap().starting
    }

    fn waiters(boot: &Arc<Mutex<BootState>>) -> usize {
        boot.lock().unwrap().waiters.len()
    }

    #[test]
    fn a_hub_taken_away_to_connect_elsewhere_never_puts_the_old_version_back() {
        for pending in [true, false] {
            // Connected elsewhere, or choosing: the hub is gone, or still draining, and the page decides.
            assert_eq!(probation(false, false, pending), Probation::ByItsPage);
            assert_eq!(probation(true, false, pending), Probation::ByItsPage);
            // Pill runs here, and its hub went away by itself.
            assert_eq!(probation(false, true, pending), Probation::PutBack);
        }
        assert_eq!(probation(true, true, true), Probation::Waits);
        assert_eq!(probation(true, true, false), Probation::Keep);
    }

    #[test]
    fn a_start_begins_once_and_later_asks_join_it() {
        let boot = Arc::<Mutex<BootState>>::default();
        assert!(!starting(&boot));
        let finish = try_begin(&boot, None).expect("the first ask starts the hub");
        assert!(starting(&boot));
        let (one, mut heard_one) = oneshot::channel();
        let (two, mut heard_two) = oneshot::channel();
        assert!(try_begin(&boot, Some(one)).is_none(), "a second ask never starts a second hub");
        assert!(try_begin(&boot, Some(two)).is_none());
        assert!(try_begin(&boot, None).is_none());
        assert_eq!(waiters(&boot), 2);
        assert_eq!(heard_one.try_recv(), Err(TryRecvError::Empty), "nobody hears before the start ends");
        drop(finish);
        assert!(!starting(&boot));
        assert_eq!(heard_one.try_recv(), Ok(()));
        assert_eq!(heard_two.try_recv(), Ok(()));
        assert_eq!(waiters(&boot), 0);
    }

    #[test]
    fn a_start_that_ends_at_once_still_wakes_its_own_waiter() {
        let boot = Arc::<Mutex<BootState>>::default();
        let (done, mut heard) = oneshot::channel();
        let finish = try_begin(&boot, Some(done)).expect("starts");
        drop(finish);
        assert!(!starting(&boot));
        assert_eq!(heard.try_recv(), Ok(()));
    }

    #[test]
    fn try_again_works_again_and_again() {
        let boot = Arc::<Mutex<BootState>>::default();
        for round in 0..5 {
            let (mine, mut heard_mine) = oneshot::channel();
            let finish = try_begin(&boot, Some(mine)).unwrap_or_else(|| panic!("round {round}: the last start ended, so this one starts"));
            let (joined, mut heard_joined) = oneshot::channel();
            assert!(try_begin(&boot, Some(joined)).is_none(), "round {round}");
            assert_eq!(heard_mine.try_recv(), Err(TryRecvError::Empty), "round {round}");
            drop(finish);
            assert_eq!(heard_mine.try_recv(), Ok(()), "round {round}");
            assert_eq!(heard_joined.try_recv(), Ok(()), "round {round}");
            assert!(!starting(&boot), "round {round}");
        }
    }

    #[test]
    fn a_waiter_that_went_away_keeps_no_one_else_waiting() {
        let boot = Arc::<Mutex<BootState>>::default();
        let finish = try_begin(&boot, None).expect("starts");
        let (gone, heard_gone) = oneshot::channel();
        let (kept, mut heard_kept) = oneshot::channel();
        assert!(try_begin(&boot, Some(gone)).is_none());
        assert!(try_begin(&boot, Some(kept)).is_none());
        drop(heard_gone);
        drop(finish);
        assert_eq!(heard_kept.try_recv(), Ok(()));
        assert!(!starting(&boot));
    }

    /// As the closure handed to the main thread: the start holds until it has run there, wherever it is dropped.
    #[test]
    fn the_start_holds_until_dropped_on_another_thread() {
        let boot = Arc::<Mutex<BootState>>::default();
        let (done, heard) = oneshot::channel();
        let finish = try_begin(&boot, Some(done)).expect("starts");
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let main = std::thread::spawn(move || {
            wait.recv().unwrap();
            drop(finish);
        });
        assert!(starting(&boot), "still starting until the main thread has shown what came of it");
        go.send(()).unwrap();
        assert_eq!(heard.blocking_recv(), Ok(()));
        main.join().unwrap();
        assert!(!starting(&boot));
    }

    #[test]
    fn the_main_window_always_comes_forward_first() {
        for (has_failure, starting) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(activation_target(true, has_failure, starting), ActivationTarget::ShowMain, "{has_failure} {starting}");
        }
    }

    #[test]
    fn the_hidden_failure_page_stays_hidden_while_try_again_starts_the_hub() {
        assert_eq!(activation_target(false, true, true), ActivationTarget::AppOnly);
    }

    #[test]
    fn the_failure_page_comes_forward_once_the_start_failed() {
        assert_eq!(activation_target(false, true, false), ActivationTarget::ShowFailure);
    }

    #[test]
    fn with_no_window_yet_the_app_alone_comes_forward() {
        assert_eq!(activation_target(false, false, true), ActivationTarget::AppOnly);
        assert_eq!(activation_target(false, false, false), ActivationTarget::AppOnly);
    }

    /// M1 (#46158): "Try again" hides the failure page only once its own start has begun, so an activation in
    /// between sees `starting` and never brings the page back; a retry that joins a start never hides it.
    #[test]
    fn try_again_hides_the_page_only_after_its_start_began() {
        let boot = Arc::<Mutex<BootState>>::default();
        let (done, mut heard) = oneshot::channel();
        let mut seen = None;
        let finish = begin_retry(&boot, done, || {
            seen = Some(boot.lock().unwrap().starting);
            assert_eq!(activation_target(false, true, boot.lock().unwrap().starting), ActivationTarget::AppOnly);
        })
        .expect("no start under way: this retry starts the hub");
        assert_eq!(seen, Some(true), "the page hides with `starting` already true");

        let (joined, mut heard_joined) = oneshot::channel();
        let mut hid = false;
        assert!(begin_retry(&boot, joined, || hid = true).is_none(), "a second retry joins the start");
        assert!(!hid, "a retry that joins never hides the window");

        drop(finish);
        assert_eq!(heard.try_recv(), Ok(()));
        assert_eq!(heard_joined.try_recv(), Ok(()));
        assert!(!starting(&boot));
    }

    /// R2-N1: a prevented exit never tells the single-instance guard Pill is quitting.
    #[test]
    fn only_an_exit_that_goes_ahead_begins_the_shutdown() {
        assert!(should_begin_shutdown_on_exit_requested(false));
        assert!(!should_begin_shutdown_on_exit_requested(true));
    }

    /// Pill quits while its hub is not up yet: `stop_hub` finds none in `hub`,
    /// and stops the one still starting. Not told of the quit (`quitting`),
    /// so nothing but `stop_hub` can be what ended it.
    #[cfg(unix)]
    #[test]
    fn stopping_the_hub_stops_one_still_starting() {
        let (dir, programs) = crate::test_programs::slow_hub("stop-hub", "0");
        let data = dir.join("data");
        let shell = Shell {
            resources: None,
            hub: Mutex::new(None),
            starts: Default::default(),
            workspace: Default::default(),
            boot: Arc::default(),
            quitting: AtomicBool::new(false),
            instance: Mutex::new(None),
            updater: crate::update::UpdaterService::new(&data),
            control: None,
            #[cfg(target_os = "linux")]
            appimage: None,
            data,
        };
        std::thread::scope(|scope| {
            let booting = scope.spawn(|| crate::hub::boot(&shell.data, &programs, &shell.starts, &shell.quitting).err());
            let _quits = crate::test_programs::QuitsOnDrop(&shell.quitting);
            crate::test_programs::wait_for(&dir.join("run"));
            assert!(shell.hub.lock().unwrap().is_none(), "not up yet");
            stop_hub(&shell);
            let drained = dir.join("drained").exists();
            // Were it not stopped, the start would go on: this ends it.
            shell.quitting.store(true, Ordering::SeqCst);
            let gave_up = booting.join().unwrap();
            assert!(drained, "asked, and waited for, by the time stop_hub answers");
            assert!(gave_up.is_some_and(|why| why.contains("told to stop")));
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod bundled_page_tests {
    /// Tauri's own policy covers the pages it bundles alone, the one saying Pill could not start (`ui/`): it needs its
    /// script, its style and the shell's IPC. No loopback address, on any port (the hub's port is not known as the app is
    /// built, and any program may listen on another), no frame and nowhere to send a form. The hub's page is served
    /// under the hub's own policy (`front.rs`).
    #[test]
    fn the_bundled_page_reaches_the_shell_and_no_address() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = conf["app"]["security"]["csp"].as_object().unwrap();
        for (directive, sources) in csp {
            for source in sources.as_str().unwrap().split(' ') {
                let known = matches!(source, "'self'" | "'none'") || (directive == "connect-src" && matches!(source, "ipc:" | "http://ipc.localhost")) || (directive == "style-src" && source == "'unsafe-inline'") || (matches!(directive.as_str(), "img-src" | "font-src") && source == "data:");
                assert!(known, "{directive} {source}");
            }
        }
        for none in ["object-src", "frame-src", "base-uri", "form-action", "frame-ancestors"] {
            assert_eq!(csp[none], "'none'", "{none}");
        }
        assert_eq!(csp["default-src"], "'self'");
        // The only page of the app's own a window opens at.
        let opened = [include_str!("main.rs"), include_str!("windows.rs"), include_str!("tray.rs")].iter().map(|src| src.matches(concat!("WebviewUrl::", "App(")).count()).sum::<usize>();
        assert_eq!(opened, 1);
        let page = include_str!("../ui/index.html");
        assert!(!page.contains("http://") && !page.contains("https://") && page.matches("<script").count() == 1);
    }
}

#[cfg(test)]
mod tests {
    use super::{allow_navigation, allow_new_window, answer_new_window, loads_in_frame, NavAction, NewWindowAction, Opens, OPEN_EVERY, PAGE_OPENS_AT_ONCE, VIEW_OPENS_AT_ONCE};
    use std::time::{Duration, Instant};
    use tauri::webview::NewWindowResponse;
    use tauri::Url;

    const PORT: u16 = 47821;
    const OWN_BLOB: &str = "blob:http://127.0.0.1:47821/0f6a1c2e-1111-4a3b-9c2d-123456789abc";

    /// The same on every system.
    fn go(url: &str) -> NavAction {
        allow_navigation(&Url::parse(url).expect(url), PORT)
    }

    #[test]
    fn the_hubs_own_page_stays() {
        assert_eq!(go("http://127.0.0.1:47821/"), NavAction::Allow);
        assert_eq!(go("http://127.0.0.1:47821/p/x?y=1#z"), NavAction::Allow);
    }

    #[test]
    fn a_blob_the_hubs_page_made_is_only_ever_saved() {
        assert_eq!(go(OWN_BLOB), NavAction::Download);
        // What cannot save it from a navigation (wry's handler) says no to it: only `Allow` is a yes there.
        assert!(include_str!("main.rs").contains(concat!(".on_", "navigation(move |url| follow(url, port, open_outside) == NavAction::Allow)")));
    }

    #[test]
    fn a_blob_from_anywhere_else_goes_nowhere() {
        for url in [
            "blob:https://evil.example/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:null/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:http://127.0.0.1:47822/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:https://127.0.0.1:47821/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:http://localhost:47821/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:http://127.0.0.1/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:http://user@127.0.0.1:47821/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:http://user:pw@127.0.0.1:47821/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:file:///tmp/x",
        ] {
            assert_eq!(go(url), NavAction::Block, "{url}");
        }
    }

    #[test]
    fn the_hub_with_a_user_or_password_is_not_the_hubs_page() {
        assert_eq!(go("http://user@127.0.0.1:47821/"), NavAction::OpenOutside);
        assert_eq!(go("http://user:pw@127.0.0.1:47821/"), NavAction::OpenOutside);
        assert_eq!(go("http://:pw@127.0.0.1:47821/"), NavAction::OpenOutside);
    }

    #[test]
    fn the_hub_on_another_port_or_host_opens_outside() {
        assert_eq!(go("http://127.0.0.1:47822/"), NavAction::OpenOutside);
        assert_eq!(go("https://127.0.0.1:47821/"), NavAction::OpenOutside);
        assert_eq!(go("http://localhost:47821/"), NavAction::OpenOutside);
    }

    #[test]
    fn links_off_the_hub_open_outside() {
        assert_eq!(go("https://pill.dev/docs"), NavAction::OpenOutside);
        assert_eq!(go("http://example.com/"), NavAction::OpenOutside);
        assert_eq!(go("mailto:someone@example.com"), NavAction::OpenOutside);
    }

    /// On Linux a link goes the way a file does (`files_native::open_address`, tested there): `main.rs` starts no
    /// `xdg-open` of its own, by a bare name and with the AppImage's variables.
    #[test]
    fn a_link_is_opened_by_no_bare_xdg_open() {
        let this = include_str!("main.rs");
        let code = &this[..this.find("#[cfg(test)]\nmod boot_tests").unwrap()];
        let body = &code[code.find("fn launch_outside(").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("files_native::open_address(url);"));
        assert!(!code.contains("Command::new(\"xdg-open\")"));
        // Nor on macOS by a bare name, an address read as an option, or a process nobody waits for.
        assert!(body.contains("Command::new(\"/usr/bin/open\");\n            c.arg(\"--\");") && body.contains("child.wait()"));
        assert!(!code.contains("Command::new(\"open\")"));
    }

    #[test]
    fn everything_else_goes_nowhere() {
        for url in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,<p>x</p>", "about:blank", "ftp://example.com/x"] {
            assert_eq!(go(url), NavAction::Block, "{url}");
        }
    }

    /// Asks for a new window at `url`: never given one, and what was opened outside.
    fn new_window(url: &str) -> Vec<String> {
        let parsed = Url::parse(url).expect(url);
        let mut opened = Vec::new();
        let answer: NewWindowResponse<tauri::Wry> = answer_new_window(&parsed, PORT, |url| opened.push(url.to_owned()));
        assert!(matches!(answer, NewWindowResponse::Deny), "{url}");
        let action = if opened.is_empty() { NewWindowAction::Block } else { NewWindowAction::OpenOutside };
        assert_eq!(allow_new_window(&parsed, PORT), action, "{url}");
        opened
    }

    #[test]
    fn a_new_window_off_the_hub_opens_outside_once() {
        for url in [
            "https://accounts.example.com/o/oauth2/auth?client_id=a&redirect_uri=http%3A%2F%2F127.0.0.1%3A47821%2Fcb&state=x#frag",
            "https://pill.dev/docs",
            "http://example.com/",
            "mailto:someone@example.com",
            // Not the hub's page, as `allow_navigation` reads it: a user or password, another scheme, host or port.
            "http://user@127.0.0.1:47821/",
            "http://user:pw@127.0.0.1:47821/",
            "https://127.0.0.1:47821/",
            "http://localhost:47821/",
            "http://127.0.0.1:47822/",
        ] {
            assert_eq!(new_window(url), [url]);
        }
    }

    #[test]
    fn any_other_new_window_opens_nowhere() {
        for url in [
            "http://127.0.0.1:47821/",
            "http://127.0.0.1:47821/?popout=1#/thread/a",
            "http://127.0.0.1:47821/files/x.html",
            // A `blob:` too, the hub's own: saved by its link alone.
            OWN_BLOB,
            "blob:https://evil.example/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "blob:null/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<p>x</p>",
            "about:blank",
            "ftp://example.com/x",
            "tauri://localhost/index.html",
            "ssh://example.com",
            "tel:+15550100",
            "ms-msdt:/id",
            "search-ms:query=x",
        ] {
            assert!(new_window(url).is_empty(), "{url}");
        }
    }

    #[test]
    fn a_frame_loads_a_web_page_and_nothing_else_in_place() {
        for url in ["https://live.browser-use.com/?wss=x", "https://docs.google.com/document/d/a/edit", "http://127.0.0.1:47821/sandbox/frame.html", "about:blank", "about:srcdoc"] {
            assert!(loads_in_frame(&Url::parse(url).unwrap(), PORT), "{url}");
        }
        // Held to the window's own rules: a `blob:` is never a page, a `mailto:` opens outside, the rest goes nowhere.
        // So is another's `http`: no framed site reaches what else listens here.
        for url in ["http://example.com/", "http://127.0.0.1:47822/", "http://localhost:47821/", "http://192.168.1.1/", "http://user@127.0.0.1:47821/", OWN_BLOB, "blob:null/0f6a1c2e-1111-4a3b-9c2d-123456789abc", "mailto:someone@example.com", "about:config", "javascript:alert(1)", "data:text/html,<p>x</p>", "file:///etc/passwd", "ssh://example.com"] {
            assert!(!loads_in_frame(&Url::parse(url).unwrap(), PORT), "{url}");
        }
    }

    #[test]
    fn a_page_that_never_stops_asking_opens_few_links() {
        let start = Instant::now();
        let opened = |opens: &mut Opens, at: Duration, asked: u32| (0..asked).filter(|_| opens.take(start + at)).count() as u32;
        for most in [PAGE_OPENS_AT_ONCE, VIEW_OPENS_AT_ONCE] {
            let mut opens = Opens::new(most);
            assert_eq!(opened(&mut opens, Duration::ZERO, 500), most);
            assert_eq!(opened(&mut opens, OPEN_EVERY / 2, 500), 0);
            assert_eq!(opened(&mut opens, OPEN_EVERY, 500), 1, "one more each time");
            assert_eq!(opened(&mut opens, OPEN_EVERY * 7 / 2, 500), 2, "whole ones alone");
            assert_eq!(opened(&mut opens, OPEN_EVERY * 4, 500), 1, "and the half is not lost");
            assert_eq!(opened(&mut opens, OPEN_EVERY * 4000, 500), most, "never more at once, however long it was");
            // A person's own pace is never held up.
            let mut opens = Opens::new(most);
            assert!((0..100).all(|n| opens.take(start + OPEN_EVERY * n)));
        }
    }

    /// What the web views are asked for (a framed site's asks among them) and what the hub's page asks for itself are
    /// counted apart, each where it is said to be.
    #[test]
    fn a_framed_site_cannot_use_up_the_pages_own_links() {
        let this = include_str!("main.rs");
        let body = |name: &str| {
            let from = &this[this.find(name).unwrap()..];
            &from[..from.find("\n}\n").unwrap()]
        };
        assert!(body(concat!("fn open_", "outside(")).contains("may_open(&VIEW_OPENS)"));
        assert!(body(concat!("fn open_for_", "page(")).contains("may_open(&PAGE_OPENS)"));
        assert!(include_str!("outside.rs").contains("crate::open_for_page("));
        for src in [include_str!("downloads.rs"), include_str!("downloads/linux.rs"), include_str!("frames.rs")] {
            assert!(!src.contains(concat!("open_for_", "page")));
        }
    }

    /// Every file that makes a window, and how many: what `every_window_has_…` here, in `permissions` and in
    /// `downloads` read. One made anywhere else fails here until those read it too.
    #[test]
    fn no_other_file_makes_a_window() {
        /// The code alone: each `#[cfg(test)] mod` written out in the file is left out, wherever it stands, up to the
        /// first `}` at a line's start. (One in a test's own text ends it early, and what follows is read as code.)
        fn code_of(text: &str) -> String {
            let (mut code, mut rest) = (String::new(), text);
            while let Some(at) = rest.match_indices("\n#[cfg(test)]\nmod ").find(|(at, what)| rest[at + what.len()..].lines().next().is_some_and(|line| line.ends_with('{'))).map(|(at, _)| at) {
                code.push_str(&rest[..at]);
                rest = rest[at..].find("\n}\n").map_or("", |end| &rest[at + end + 2..]);
            }
            code + rest
        }
        /// `Window::builder(` is `WebviewWindow`'s too, and `WindowBuilder::` `WebviewWindowBuilder`'s.
        fn makes(code: &str) -> usize {
            [concat!("WindowBuilder", "::"), concat!("WebviewBuilder", "::"), concat!("Window", "::builder("), concat!("Webview", "::builder(")].iter().map(|what| code.matches(what).count()).sum()
        }
        fn read(dir: &std::path::Path, under: &str, made: &mut Vec<(String, usize)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let (path, name) = (entry.path(), format!("{under}{}", entry.file_name().to_string_lossy()));
                if path.is_dir() {
                    read(&path, &format!("{name}/"), made);
                } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                    let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
                    let count = makes(&code_of(&text));
                    if count > 0 {
                        made.push((name, count));
                    }
                }
            }
        }
        for made in [concat!("WebviewWindow", "Builder::new("), concat!("Window", "Builder::new("), concat!("Webview", "Builder::new("), concat!("WebviewWindow", "::builder("), concat!("Window", "::builder("), concat!("Webview", "::builder(")] {
            assert_eq!(makes(made), 1, "{made}");
            let text = format!("a\n#[cfg(test)]\nmod tests {{\n    {made}\n}}\n\nfn late() {{\n    {made}\n}}\n#[cfg(test)]\nmod more {{\n    {made}\n}}\n");
            assert_eq!(makes(&code_of(&text)), 1, "{made}: after a file's tests too, and never in them");
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // A test binary run on another machine has no source beside it.
        if !src.is_dir() {
            return;
        }
        let mut made = Vec::new();
        read(&src, "", &mut made);
        made.sort();
        assert_eq!(made, [("main.rs".to_owned(), 2), ("tray.rs".to_owned(), 1), ("windows.rs".to_owned(), 1)]);
    }

    /// The needles are put together here: other modules' tests count some of them in this whole file.
    #[test]
    fn every_window_has_a_navigation_and_new_window_handler() {
        let count = |src: &str, what: &str| src.matches(what).count();
        let main = include_str!("main.rs");
        for (name, src, attached, refused) in [("main.rs", main, 1, 1), ("windows.rs", include_str!("windows.rs"), 1, 0), ("tray.rs", include_str!("tray.rs"), 1, 0)] {
            assert_eq!(count(src, concat!("= attach_", "navigation(builder, port);")) + count(src, concat!("= crate::attach_", "navigation(builder, port);")), attached, "{name}");
            assert_eq!(count(src, concat!("= refuse_", "new_windows(failure);")), refused, "{name}");
            assert_eq!(count(src, concat!("WebviewWindow", "Builder::new(")), attached + refused, "{name}: a window with no handler");
            // In the two shared functions alone, so no window has rules of its own.
            assert_eq!(count(src, concat!(".on_", "navigation(")), attached * usize::from(name == "main.rs"), "{name}");
            assert_eq!(count(src, concat!(".on_", "new_window(")), 2 * usize::from(name == "main.rs"), "{name}");
            for given in [concat!("NewWindowResponse::", "Allow"), concat!("NewWindowResponse::", "Create")] {
                assert_eq!(count(src, given), 0, "{name}: {given}");
            }
        }
    }
}

/// The private Windows bundle (`tauri.windows.conf.json`), read as data on
/// every OS: what it carries, and what it never does.
#[cfg(test)]
mod windows_bundle_tests {
    use serde_json::Value;

    fn read(text: &str) -> Value {
        serde_json::from_str(text).expect("valid JSON")
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().expect("an array").iter().map(|v| v.as_str().expect("a string").to_owned()).collect()
    }

    /// tauri-build stops a check for a Mac on any `lib/` file that is not there: the placeholders script, run as for a
    /// cross-check in a folder of its own, makes each one and leaves one already there as it is.
    #[cfg(unix)]
    #[test]
    fn the_placeholders_for_a_mac_hold_every_lib_file_its_bundle_names() {
        let mac = &read(include_str!("../tauri.macos.conf.json"))["bundle"]["macOS"];
        let mut want = strings(&mac["frameworks"]);
        want.extend(mac["files"].as_object().expect("files").values().map(|v| v.as_str().expect("a source").to_owned()));
        want.retain(|f| f.starts_with("lib/"));
        assert!(want.iter().any(|f| f == "lib/libkrun.1.dylib") && want.len() == 4, "{want:?}");
        for triple in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            let dir = std::env::temp_dir().join(format!("pill-placeholders-{triple}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("scripts")).unwrap();
            std::fs::create_dir_all(dir.join("lib")).unwrap();
            std::fs::write(dir.join("scripts/placeholders.sh"), include_str!("../scripts/placeholders.sh")).unwrap();
            std::fs::write(dir.join("lib/NOTICE-libkrun"), b"real").unwrap();
            let done = std::process::Command::new("bash").arg(dir.join("scripts/placeholders.sh")).args(["--target", triple]).status().expect("bash");
            assert!(done.success(), "{triple}");
            for file in &want {
                assert!(dir.join(file).is_file(), "{triple}: no placeholder for {file}");
            }
            assert_eq!(std::fs::read(dir.join("lib/NOTICE-libkrun")).unwrap(), b"real", "never written over");
            assert!(!dir.join("lib/krun.dll").exists(), "Windows' alone");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Read as Tauri's build reads them: Windows' configuration turns Tauri's own freeze off, which would reach every
    /// frame there (`script::freeze_main_frame` takes its place), and changes nothing else of the app's. The other
    /// systems keep it.
    #[test]
    fn windows_alone_leaves_the_prototype_to_the_shell_and_keeps_the_rest_of_the_app() {
        use tauri::utils::{config::{parse::read_from, Config}, platform::Target};
        let dir = std::env::temp_dir().join(format!("pill-conf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in [
            ("tauri.conf.json", include_str!("../tauri.conf.json")),
            ("tauri.windows.conf.json", include_str!("../tauri.windows.conf.json")),
            ("tauri.macos.conf.json", include_str!("../tauri.macos.conf.json")),
            ("tauri.linux.conf.json", include_str!("../tauri.linux.conf.json")),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let base = read(include_str!("../tauri.conf.json"));
        assert_eq!(base["app"]["security"]["freezePrototype"], true);
        for (target, frozen) in [(Target::Windows, false), (Target::MacOS, true), (Target::Linux, true)] {
            let (mut merged, files) = read_from(target, &dir).expect("a configuration");
            assert_eq!(files.len(), 2, "{target}: the base and its own");
            let config: Config = serde_json::from_value(merged.clone()).expect("one Tauri takes");
            assert_eq!(config.app.security.freeze_prototype, frozen, "{target}");
            assert!(config.app.security.csp.is_some() && !config.app.with_global_tauri && config.app.windows.is_empty(), "{target}");
            merged["app"]["security"]["freezePrototype"] = true.into();
            assert_eq!(merged["app"], base["app"], "{target}: nothing else of the app's is changed");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_windows_bundle_is_private_whole_and_installs_per_user() {
        let text = include_str!("../tauri.windows.conf.json");
        let (base, win) = (read(include_str!("../tauri.conf.json")), read(text));
        assert!(!text.contains("updater") && !text.contains("releases.pill.dev") && !text.contains("pubkey"), "no updater, no public feed");
        assert_eq!(strings(&win["bundle"]["targets"]), ["nsis", "msi"]);
        // Installed and run as Pill.exe on Windows alone: the base, macOS
        // and Linux configs keep the crate's own name (pill-desktop).
        assert_eq!(win["mainBinaryName"], "Pill");
        for other in [&base, &read(include_str!("../tauri.macos.conf.json")), &read(include_str!("../tauri.linux.conf.json"))] {
            assert!(other.get("mainBinaryName").is_none(), "mainBinaryName is Windows' alone");
        }
        assert_eq!(win["bundle"]["windows"]["nsis"]["installMode"], "currentUser");
        assert_eq!(win["bundle"]["windows"]["webviewInstallMode"]["type"], "downloadBootstrapper");
        // Every program the base bundle carries (the sidecars and Cua
        // Driver), and the Isolated VM's two.
        let mut want = strings(&base["bundle"]["externalBin"]);
        want.extend(["binaries/pill-vm-krun".to_owned(), "binaries/pill-vm-net".to_owned()]);
        let mut have = strings(&win["bundle"]["externalBin"]);
        want.sort();
        have.sort();
        assert_eq!(have, want);
        // The placeholders script makes each one for a Windows triple.
        let script = include_str!("../scripts/placeholders.sh");
        for bin in &have {
            assert!(script.contains(bin.trim_start_matches("binaries/")), "{bin}: no placeholder");
        }
        let resources = win["bundle"]["resources"].as_object().expect("resources");
        for (from, to) in [("resources/app/", "app/"), ("resources/plugins/", "plugins/"), ("lib/krun.dll", "krun.dll"), ("lib/libkrunfw.dll", "libkrunfw.dll")] {
            assert_eq!(resources[from], to, "{from}");
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (from, to) in resources {
            let to = to.as_str().expect("a target");
            if !["resources/app/", "resources/plugins/", "lib/krun.dll", "lib/libkrunfw.dll"].contains(&from.as_str()) {
                assert!(to.starts_with("notices/"), "{from} -> {to}: a notice goes under notices/");
            }
            // What the repository holds is there; lib/ and resources/ are
            // staged (placeholders.sh, the release workflow). Checked where
            // the tests were built (a test binary run on another machine,
            // as on a Windows test host, has no source tree beside it).
            if dir.is_dir() && !from.starts_with("lib/") && !from.starts_with("resources/") {
                assert!(dir.join(from).is_file(), "{from} is missing");
            }
        }
    }
}

