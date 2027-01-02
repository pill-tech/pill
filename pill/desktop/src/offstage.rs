//! A web view that is never shown, in which the Library draws files that may take for ever.
//!
//! A drawing or a page someone was sent can be made so that drawing it never ends, and no browser can stop that midway on
//! the thread it is on. In Chromium the app draws such files in a frame with a process to itself (`/sandbox/draw.html`).
//! WebKit gives a frame none: one slow file there holds up all of Pill. So on macOS and Linux the shell keeps a second web
//! view for it, with a process of its own, and ends that process when a file's time is up. On Windows nothing is offered
//! (`script`), and the app's own frame does it.
//!
//! The view is a bare one of the system's (`offstage/macos.rs`, `offstage/linux.rs`), never one of Tauri's: it is in no
//! window, no capability names it, none of Tauri's scripts or Pill's run in it, and nothing it says is a command. Its page
//! is `PAGE`, at `about:blank`: an origin that is nobody's, no storage kept, and no load of anything but `data:` (by the
//! page's policy, and by the view again). What runs there is the app's own script (`offstage.frame.ts`), which the page
//! hands over; the file is only ever text to that. What comes back is read as a few plain fields, and a PNG of the size
//! that was asked for.
//!
//! There is one view for all of Pill's windows, and it does one thing at a time. Every command has a time it must be done
//! in, at most `LONGEST`, kept here and off the main thread: past it the process is ended, whatever it was doing.
//!
//! `Desk` is who has the view and what it is at, the same on both systems and on the main thread alone; `View` is what
//! they differ in.

use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::LocalKey;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};
use tokio::sync::oneshot;

use crate::notify::MAIN;
use crate::windows::POPOUT_GLOB;

#[cfg(target_os = "linux")]
#[path = "offstage/linux.rs"]
pub mod platform;
#[cfg(target_os = "macos")]
#[path = "offstage/macos.rs"]
pub mod platform;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::*;

    thread_local! {
        static DESK: RefCell<Desk<Hidden>> = const { RefCell::new(Desk::new()) };
    }

    /// No such view here: the page is offered none, and one that asks is told so.
    #[derive(Clone)]
    pub struct Hidden;

    impl View for Hidden {
        fn raise(_id: u64, _page: &str) -> Result<Self, Fault> {
            Err(Fault::Unavailable)
        }
        fn run(&self, _js: &str) {}
        fn end(self) {}
        fn desk() -> &'static LocalKey<RefCell<Desk<Self>>> {
            &DESK
        }
    }
}
use platform::Hidden;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
#[path = "offstage/engine.rs"]
mod engine;

/// The commands the hub's page may call, as `build.rs` names them.
pub const COMMANDS: [&str; 3] = ["pill_offstage_open", "pill_offstage_paint", "pill_offstage_close"];

/// The most of the app's script, and of a file's text, in bytes.
const CODE_MOST: usize = 2 * 1024 * 1024;
const TEXT_MOST: usize = 32 * 1024 * 1024;
/// The largest picture: as the app's own bounds (`bounds.ts`).
const SIDE_MOST: u32 = 16_384;
const CANVAS_MOST: u64 = 4_000_000;
/// The largest PNG of that many points: each as it is, and the little a PNG adds.
const PNG_MOST: usize = CANVAS_MOST as usize * 4 + 1024 * 1024;
/// The longest message read: that PNG in base64, and the words around it.
const SAID_MOST: usize = PNG_MOST.div_ceil(3) * 4 + 64 * 1024;
/// The most of a page's title, and of its first words, in characters.
const WORDS_MOST: usize = 4096;
/// How far off the canvas a picture may be put.
const FAR: f64 = 1e7;

/// The time a command has: what the page says, held to these.
const SHORTEST: Duration = Duration::from_millis(100);
const LONGEST: Duration = Duration::from_millis(10_000);
const USUAL_MS: u64 = 5_000;
/// A view nothing was asked of for this long goes, should the page not have said so itself.
const REST: Duration = if cfg!(test) { Duration::from_millis(1_500) } else { Duration::from_millis(10_000) };
/// How long a window that has the view keeps it between two commands, when another asks.
const TURN: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_millis(1_000) };

/// What the page's messages are posted to, in `PAGE` and in each view.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
const HANDLER: &str = "pillOffstage";

/// The page the app's script runs in. Its one way out (`HANDLER`) is given to that script as `offstageNative`, and what it
/// is asked comes by `pillOffstage`, which hears nobody without the token. WebKit keeps `window.webkit` on the window for
/// good, so the way out is no secret: what is posted there without the token is not heard either (`Session::hear`), the
/// token is in the script's own scope alone (`secret`, not written out in `hear`, whose text anyone on the window can
/// read), and the script's element, which has it in its text, is gone before a file is read. No script but this one runs
/// here at all, by the page's policy. Read by the app's own test of the script, which runs it in this very page.
const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-__NONCE__'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'"></head><body><script nonce="__NONCE__">((offstageToken, offstageNative) => {document.currentScript.remove();__CODE__
})("__TOKEN__", ((secret) => {
  const to = window.webkit.messageHandlers.pillOffstage;
  const post = to.postMessage.bind(to);
  let on = null;
  const hear = (token, asked) => { if (token === secret && on) on(asked); };
  Object.defineProperty(window, "pillOffstage", { value: hear, configurable: false, writable: false, enumerable: false });
  return Object.freeze({ say: (said) => post(String(said)), hear: (f) => { on ??= f; } });
})("__TOKEN__"));</script></body></html>"#;

/// Why a command was refused, in the words the page knows (`nativeStage.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Another window has the view, or it is at something.
    Busy,
    /// Past its time: its process was ended.
    Timeout,
    /// Its process went by itself, or the view was ended for what it did.
    Died,
    /// There is no such view any more, or it was not to be had just then: nothing was asked of it.
    Gone,
    /// Past what may be asked.
    Refused,
    /// The file does not draw. The view is as it was.
    Failed,
    /// There is no such view here.
    Unavailable,
}

impl Fault {
    fn word(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Timeout => "timeout",
            Self::Died => "died",
            Self::Gone => "gone",
            Self::Refused => "refused",
            Self::Failed => "failed",
            Self::Unavailable => "unavailable",
        }
    }
}

impl From<Fault> for String {
    fn from(fault: Fault) -> Self {
        fault.word().to_owned()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    code: String,
    #[serde(rename = "as")]
    kind: String,
    text: String,
    side: f64,
    timeout_ms: Option<u64>,
    /// The view to open it in, and no other: where that is gone none is started, as that would take its time from the
    /// file's. With none named, one is started where there is none.
    session_id: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    session_id: String,
    drawn: bool,
    title: String,
    blurb: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paint {
    session_id: String,
    across: u32,
    down: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    timeout_ms: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Close {
    session_id: Option<String>,
    kill: bool,
}

/// Opens a file's text in the view named, or in the window's own, raised on the app's script first when there is none or it
/// runs another.
#[tauri::command]
pub async fn pill_offstage_open(window: WebviewWindow, app: AppHandle, req: Open) -> Result<Opened, String> {
    checked_caller(&window, &app)?;
    Ok(open::<Hidden>(&app, window.label(), req).await?)
}

/// Paints what is open, and gives the PNG's bytes as they are.
#[tauri::command]
pub async fn pill_offstage_paint(window: WebviewWindow, app: AppHandle, req: Paint) -> Result<tauri::ipc::Response, String> {
    checked_caller(&window, &app)?;
    Ok(tauri::ipc::Response::new(paint::<Hidden>(&app, window.label(), req).await?))
}

/// Ends the calling window's view: its process has been ended once this answers.
#[tauri::command]
pub async fn pill_offstage_close(window: WebviewWindow, app: AppHandle, req: Close) -> Result<(), String> {
    checked_caller(&window, &app)?;
    close::<Hidden>(&app, window.label(), req).await;
    Ok(())
}

/// Nothing, when the caller is the main window or a pop-out on the hub's page. A window between two pages, or Pill
/// starting its hub, is a moment's: `gone`, which the page asks again after, and not that there is no such view.
fn checked_caller(window: &WebviewWindow, app: &AppHandle) -> Result<(), String> {
    let page = app.state::<crate::Shell>().workspace.page().ok_or(Fault::Gone)?;
    let url = window.url().map_err(|_| Fault::Gone)?;
    crate::windows::is_allowed_caller(window.label(), &url, page.port).then_some(()).ok_or_else(|| "not allowed".to_owned())
}

/// The system's hidden web view: a handle to it, used on the main thread alone. Each is called with nothing of `Desk`
/// held, as a web view may say something while it is being told something.
pub trait View: Clone + 'static {
    /// A new one, its process its own, about to load `page`. What it says goes to `told` with `id`, and its end to `lost`.
    fn raise(id: u64, page: &str) -> Result<Self, Fault>;
    /// Runs a script in its page.
    fn run(&self, js: &str);
    /// Ends its process, whatever that is doing, and lets go of all of it.
    fn end(self);
    /// Who has it, on this thread.
    fn desk() -> &'static LocalKey<RefCell<Desk<Self>>>;
}

/// The main thread, as what is done there is sent to it. False when it is gone.
trait Main: Clone + Send + Sync + 'static {
    fn run(&self, f: impl FnOnce() + Send + 'static) -> bool;
}

impl Main for AppHandle {
    fn run(&self, f: impl FnOnce() + Send + 'static) -> bool {
        self.run_on_main_thread(f).is_ok()
    }
}

/// The one view and who has it.
pub struct Desk<V> {
    session: Option<Session<V>>,
    /// The view being raised, which has no session yet, and what it was lost to meanwhile (`raise`, `lost`).
    raising: Option<(u64, Option<Fault>)>,
}

impl<V> Desk<V> {
    pub const fn new() -> Self {
        Self { session: None, raising: None }
    }
}

struct Session<V> {
    /// What the page calls it.
    id: String,
    /// What the view calls itself.
    view_id: u64,
    /// The window it was raised for.
    owner: String,
    /// The script it runs, and the word its messages bear.
    code: String,
    token: String,
    view: V,
    /// Its page has said it is there.
    up: bool,
    /// Run once it has.
    pending: Option<String>,
    waiting: Option<Waiting>,
    /// The last command it was given, and when it was last at one.
    touched: u64,
    at: Instant,
}

/// A command the view is at. Dropped with the session, whoever asked is told the view is gone.
struct Waiting {
    n: u64,
    want: Want,
    tell: Tell,
}

type Tell = oneshot::Sender<Result<Answer, Fault>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Opened,
    Painted,
}

#[derive(Debug)]
struct Answer {
    session_id: String,
    drawn: bool,
    title: String,
    blurb: String,
    png: String,
}

/// What the page says, read without copying a PNG.
#[derive(Deserialize)]
struct Said<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    token: Cow<'a, str>,
    n: u64,
    #[serde(borrow)]
    t: Cow<'a, str>,
    #[serde(default)]
    drawn: bool,
    #[serde(default, borrow)]
    title: Cow<'a, str>,
    #[serde(default, borrow)]
    blurb: Cow<'a, str>,
    #[serde(default, borrow)]
    png: Cow<'a, str>,
}

/// Numbers the commands and the views, never the same twice while Pill runs.
fn next() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// A word nobody can guess.
fn secret() -> Result<String, Fault> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Fault::Unavailable)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn within(ms: Option<u64>) -> Duration {
    Duration::from_millis(ms.unwrap_or(USUAL_MS)).clamp(SHORTEST, LONGEST)
}

fn checked_open(req: &Open) -> Result<(), Fault> {
    let fits = !req.code.is_empty() && req.code.len() <= CODE_MOST && req.text.len() <= TEXT_MOST;
    let known = matches!(req.kind.as_str(), "drawing" | "slide" | "site");
    (fits && known && (0.0..f64::from(SIDE_MOST)).contains(&req.side) && stays_a_script(&req.code)).then_some(()).ok_or(Fault::Refused)
}

/// Whether `code` is all of it script where it stands in `PAGE`. The app writes it so (`inlineScript`).
fn stays_a_script(code: &str) -> bool {
    let has = |word: &[u8]| code.as_bytes().windows(word.len()).any(|at| at.eq_ignore_ascii_case(word));
    !has(b"</script") && !(has(b"<!--") && has(b"<script"))
}

fn checked_paint(req: &Paint) -> Result<(), Fault> {
    let side = |n: u32| (1..SIDE_MOST).contains(&n);
    let fits = side(req.across) && side(req.down) && u64::from(req.across) * u64::from(req.down) <= CANVAS_MOST;
    (fits && [req.x, req.y, req.w, req.h].iter().all(|n| n.is_finite() && n.abs() <= FAR)).then_some(()).ok_or(Fault::Refused)
}

/// `PAGE` with the app's script and the words of this one view in it, in one pass: the script is never looked in for them.
fn page(code: &str, token: &str, nonce: &str) -> String {
    let (head, tail) = PAGE.split_once("__CODE__").unwrap_or((PAGE, ""));
    let words = |part: &str| part.replace("__NONCE__", nonce).replace("__TOKEN__", token);
    [&words(head), code, &words(tail)].concat()
}

/// The command as the page is given it: JSON, which is script as it stands, and never the file's text by itself.
fn command(token: &str, asked: &str) -> String {
    format!("window.pillOffstage(\"{token}\",{asked});")
}

async fn open<V: View>(main: &impl Main, owner: &str, req: Open) -> Result<Opened, Fault> {
    checked_open(&req)?;
    let n = next();
    let asked = serde_json::json!({ "n": n, "t": "open", "as": req.kind, "text": req.text, "side": req.side }).to_string();
    let (owner, code, known) = (owner.to_owned(), req.code, req.session_id);
    let got = ask::<V>(main, n, within(req.timeout_ms), move |tell| open_here::<V>(n, owner, code, known.as_deref(), &asked, tell)).await?;
    Ok(Opened { session_id: got.session_id, drawn: got.drawn, title: got.title, blurb: got.blurb })
}

async fn paint<V: View>(main: &impl Main, owner: &str, req: Paint) -> Result<Vec<u8>, Fault> {
    checked_paint(&req)?;
    let n = next();
    let (across, down) = (req.across, req.down);
    let asked = serde_json::json!({ "n": n, "t": "paint", "across": across, "down": down, "x": req.x, "y": req.y, "w": req.w, "h": req.h }).to_string();
    let (owner, id) = (owner.to_owned(), req.session_id);
    let got = ask::<V>(main, n, within(req.timeout_ms), move |tell| paint_here::<V>(n, &owner, &id, &asked, tell)).await?;
    // Megabytes of it: not on the main thread, nor on one that others' commands wait for.
    tokio::task::spawn_blocking(move || png_of(&got.png, across, down)).await.ok().flatten().ok_or(Fault::Failed)
}

async fn close<V: View>(main: &impl Main, owner: &str, req: Close) {
    let owner = owner.to_owned();
    drop_when::<V>(main, move |s| s.owner == owner && req.session_id.is_none_or(|id| id == s.id) && (req.kill || s.waiting.is_none())).await;
}

/// Gives the view command `n` by `begin`, on the main thread, and waits for its answer: past `within`, its process is ended.
/// Where the main thread was too busy to come to it in that time, the view was never asked, and that is no word of the file.
async fn ask<V: View>(main: &impl Main, n: u64, within: Duration, begin: impl FnOnce(Tell) + Send + 'static) -> Result<Answer, Fault> {
    let (tell, told) = oneshot::channel();
    let begun = Arc::new(AtomicBool::new(false));
    let begins = begun.clone();
    // Not begun at all when its time was up before the main thread came to it.
    let sent = main.run(move || {
        if !tell.is_closed() {
            begins.store(true, Ordering::Release);
            begin(tell);
        }
    });
    if !sent {
        return Err(Fault::Unavailable);
    }
    match tokio::time::timeout(within, told).await {
        Ok(got) => {
            rest::<V>(main, n);
            got.unwrap_or(Err(Fault::Gone))
        }
        Err(_) => {
            drop_when::<V>(main, move |s| s.waiting.as_ref().is_some_and(|w| w.n == n)).await;
            // Settled by now: the main thread has been past where it would have begun.
            Err(if begun.load(Ordering::Acquire) { Fault::Timeout } else { Fault::Gone })
        }
    }
}

/// Ends the view when command `n` is the last it is given for `REST`.
fn rest<V: View>(main: &impl Main, n: u64) {
    let main = main.clone();
    tokio::spawn(async move {
        tokio::time::sleep(REST).await;
        drop_when::<V>(&main, move |s| s.touched == n && s.waiting.is_none()).await;
    });
}

/// Ends the view if `which` says so of its session, and waits until that is done.
async fn drop_when<V: View>(main: &impl Main, which: impl FnOnce(&Session<V>) -> bool + Send + 'static) {
    let (done, is_done) = oneshot::channel();
    main.run(move || {
        end_if::<V>(which);
        let _ = done.send(());
    });
    let _ = is_done.await;
}

/// `f` with the desk. None where the thread is ending and has none any more.
fn at_desk<V: View, T>(f: impl FnOnce(&mut Option<Session<V>>) -> T) -> Option<T> {
    V::desk().try_with(|desk| f(&mut desk.borrow_mut().session)).ok()
}

fn end_if<V: View>(which: impl FnOnce(&Session<V>) -> bool) {
    if let Some(session) = at_desk::<V, _>(|session| session.take_if(|s| which(s))).flatten() {
        session.view.end();
    }
}

fn open_here<V: View>(n: u64, owner: String, code: String, known: Option<&str>, asked: &str, tell: Tell) {
    enum Next<V> {
        Gone(Tell),
        Busy(Tell),
        Run(V, String),
        Raise(Option<V>, Tell),
    }
    let is_there = |s: &Session<V>, id: &str| s.owner == owner && s.id == id && s.code == code;
    let next_is = at_desk::<V, _>(|session| match session {
        at if known.is_some_and(|id| at.as_ref().is_none_or(|s| !is_there(s, id))) => Next::Gone(tell),
        Some(s) if s.waiting.is_some() || (s.owner != owner && s.at.elapsed() < TURN) => Next::Busy(tell),
        Some(s) if s.owner == owner && s.code == code && s.up => {
            s.start(n, Want::Opened, tell);
            Next::Run(s.view.clone(), command(&s.token, asked))
        }
        _ => Next::Raise(session.take().map(|s| s.view), tell),
    });
    match next_is {
        None => {}
        Some(Next::Gone(tell)) => drop(tell.send(Err(Fault::Gone))),
        Some(Next::Busy(tell)) => drop(tell.send(Err(Fault::Busy))),
        Some(Next::Run(view, js)) => view.run(&js),
        Some(Next::Raise(old, tell)) => {
            if let Some(old) = old {
                old.end();
            }
            match raise::<V>(n, owner, code, asked) {
                Ok(mut session) => {
                    session.start(n, Want::Opened, tell);
                    at_desk::<V, _>(|at| *at = Some(session));
                }
                Err(fault) => drop(tell.send(Err(fault))),
            }
        }
    }
}

/// A view of `owner`'s on `code`, given `asked` once its page is there. One that is lost before the system has handed it over
/// (WebKit may say at once that it will not have the rules, `macos.rs`) is none, and whoever asked hears why now: there is
/// no session yet for `lost` to find, and that view would be waited for until its time was up.
fn raise<V: View>(n: u64, owner: String, code: String, asked: &str) -> Result<Session<V>, Fault> {
    let (id, token, nonce, view_id) = (secret()?, secret()?, secret()?, next());
    let raising = |now| V::desk().try_with(|desk| std::mem::replace(&mut desk.borrow_mut().raising, now)).ok().flatten();
    raising(Some((view_id, None)));
    let view = V::raise(view_id, &page(&code, &token, &nonce));
    let lost = raising(None).and_then(|(_, fault)| fault);
    let view = view?;
    if let Some(fault) = lost {
        view.end();
        return Err(fault);
    }
    let pending = Some(command(&token, asked));
    Ok(Session { id, view_id, owner, code, token, view, up: false, pending, waiting: None, touched: n, at: Instant::now() })
}

fn paint_here<V: View>(n: u64, owner: &str, id: &str, asked: &str, tell: Tell) {
    let run = at_desk::<V, _>(|session| match session {
        Some(s) if s.owner == owner && s.id == id && s.up => {
            if s.waiting.is_some() {
                return Err((Fault::Busy, tell));
            }
            s.start(n, Want::Painted, tell);
            Ok((s.view.clone(), command(&s.token, asked)))
        }
        _ => Err((Fault::Gone, tell)),
    });
    match run {
        None => {}
        Some(Ok((view, js))) => view.run(&js),
        Some(Err((fault, tell))) => drop(tell.send(Err(fault))),
    }
}

impl<V: Clone> Session<V> {
    fn start(&mut self, n: u64, want: Want, tell: Tell) {
        (self.touched, self.at) = (n, Instant::now());
        self.waiting = Some(Waiting { n, want, tell });
    }

    /// What its page says: the script to run now that it is there, if any. Anything out of turn is nothing.
    fn hear(&mut self, said: &str) -> Option<(V, String)> {
        if said.len() > SAID_MOST {
            return None;
        }
        let said: Said = serde_json::from_str(said).ok()?;
        if said.kind != "pill-offstage-native" || said.token != self.token {
            return None;
        }
        if said.n == 0 {
            if said.t != "ready" || self.up {
                return None;
            }
            self.up = true;
            return Some((self.view.clone(), self.pending.take()?));
        }
        let Waiting { want, tell, .. } = self.waiting.take_if(|w| w.n == said.n)?;
        self.at = Instant::now();
        let words = |text: &str| text.chars().take(WORDS_MOST).collect::<String>();
        let answer = match (&*said.t, want) {
            ("opened", Want::Opened) | ("painted", Want::Painted) => {
                Ok(Answer { session_id: self.id.clone(), drawn: said.drawn, title: words(&said.title), blurb: words(&said.blurb), png: said.png.into_owned() })
            }
            _ => Err(Fault::Failed),
        };
        let _ = tell.send(answer);
        None
    }
}

/// What view `id`'s page posted.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub fn told<V: View>(id: u64, said: &str) {
    if let Some((view, js)) = at_desk::<V, _>(|session| session.as_mut().filter(|s| s.view_id == id)?.hear(said)).flatten() {
        view.run(&js);
    }
}

/// View `id` is no good any more: its process went, it did what it may not, or it never started.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub fn lost<V: View>(id: u64, fault: Fault) {
    let session = V::desk().try_with(|desk| {
        let desk = &mut *desk.borrow_mut();
        // Still being raised: `raise` ends it, and says so.
        if let Some((_, why)) = desk.raising.as_mut().filter(|(raising, _)| *raising == id) {
            why.get_or_insert(fault);
        }
        desk.session.take_if(|s| s.view_id == id)
    });
    if let Some(session) = session.ok().flatten() {
        session.view.end();
        if let Some(waiting) = session.waiting {
            let _ = waiting.tell.send(Err(fault));
        }
    }
}

/// A window has closed: its view goes with it.
pub fn window_closed(label: &str) {
    end_if::<Hidden>(|s| s.owner == label);
}

/// Pill quits: no process of a view's is left behind.
pub fn quitting() {
    end_if::<Hidden>(|_| true);
}

/// The PNG's bytes, when it is one and says it is `across` by `down`.
fn png_of(text: &str, across: u32, down: u32) -> Option<Vec<u8>> {
    let bytes = crate::files_native::decode_b64(text, PNG_MOST).ok()?;
    let side = |at: usize| bytes.get(at..at + 4)?.try_into().ok().map(u32::from_be_bytes);
    (bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") && side(16) == Some(across) && side(20) == Some(down)).then_some(bytes)
}

/// The IPC the hub's page in the main window and its pop-outs gets for this, and nothing else, for exactly
/// `http://127.0.0.1:<port>`.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub fn capability(port: u16) -> String {
    serde_json::json!({
        "identifier": format!("pill-offstage-{port}"),
        "description": "The hub's own page may have a file drawn in a web view that is never shown.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [MAIN, POPOUT_GLOB],
        "permissions": COMMANDS.map(|command| format!("allow-{}", command.replace('_', "-"))),
    })
    .to_string()
}

/// Gives the hub's page these commands, once per port. None on Windows, where there is no such view.
pub fn allow_ipc<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        static ALLOWED: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());
        let mut allowed = ALLOWED.lock().unwrap_or_else(|e| e.into_inner());
        if !allowed.contains(&port) {
            app.add_capability(capability(port)).map_err(|e| format!("the offstage capability: {e}"))?;
            allowed.push(port);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = (app, port);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 7420;
    const CODE: &str = "the app's script";

    /// Where what is done on the main thread is done in these: here, as all of a test is on one thread.
    #[derive(Clone)]
    struct Here;
    impl Main for Here {
        fn run(&self, f: impl FnOnce() + Send + 'static) -> bool {
            f();
            true
        }
    }

    thread_local! {
        static DESK: RefCell<Desk<Fake>> = const { RefCell::new(Desk::new()) };
        static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
    }

    /// What was asked of the views there have been.
    #[derive(Default)]
    struct Seen {
        raised: Vec<(u64, String)>,
        ended: Vec<u64>,
        /// Each script run, and the view it was run in.
        ran: Vec<(u64, String)>,
        none: bool,
        /// A view is lost to this before it is handed over.
        lost_at_once: Option<Fault>,
    }

    #[derive(Clone)]
    struct Fake(u64);
    impl View for Fake {
        fn raise(id: u64, page: &str) -> Result<Self, Fault> {
            let lost_at_once = SEEN.with_borrow_mut(|seen| {
                if seen.none {
                    return Err(Fault::Unavailable);
                }
                seen.raised.push((id, page.to_owned()));
                Ok(seen.lost_at_once)
            })?;
            if let Some(fault) = lost_at_once {
                lost::<Self>(id + 1_000, Fault::Died);
                lost::<Self>(id, fault);
            }
            Ok(Self(id))
        }
        fn run(&self, js: &str) {
            SEEN.with_borrow_mut(|seen| seen.ran.push((self.0, js.to_owned())));
        }
        fn end(self) {
            SEEN.with_borrow_mut(|seen| seen.ended.push(self.0));
        }
        fn desk() -> &'static LocalKey<RefCell<Desk<Self>>> {
            &DESK
        }
    }

    fn with_time(f: impl std::future::Future<Output = ()>) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(tokio::task::LocalSet::new().run_until(f));
    }

    fn opening(text: &str) -> Open {
        Open { code: CODE.into(), kind: "site".into(), text: text.into(), side: 760.0, timeout_ms: Some(400), session_id: None }
    }
    fn painting(id: &str) -> Paint {
        Paint { session_id: id.into(), across: 2, down: 1, x: 0.0, y: 0.0, w: 2.0, h: 1.0, timeout_ms: Some(400) }
    }

    type Asked<T> = tokio::task::JoinHandle<Result<T, Fault>>;
    /// Begins a command and lets it get as far as the view.
    async fn begun<T: 'static>(f: impl std::future::Future<Output = Result<T, Fault>> + 'static) -> Asked<T> {
        let asked = tokio::task::spawn_local(f);
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        asked
    }
    async fn opens(owner: &'static str, text: &str) -> Asked<Opened> {
        let req = opening(text);
        begun(async move { open::<Fake>(&Here, owner, req).await }).await
    }
    async fn paints(owner: &'static str, id: &str) -> Asked<Vec<u8>> {
        let req = painting(id);
        begun(async move { paint::<Fake>(&Here, owner, req).await }).await
    }

    fn raised() -> usize {
        SEEN.with_borrow(|seen| seen.raised.len())
    }
    fn ended() -> Vec<u64> {
        SEEN.with_borrow(|seen| seen.ended.clone())
    }
    fn ran() -> usize {
        SEEN.with_borrow(|seen| seen.ran.len())
    }
    /// The last view raised, and the word its page was given.
    fn last() -> (u64, String) {
        SEEN.with_borrow(|seen| {
            let (id, page) = seen.raised.last().unwrap();
            let at = page.find("})(\"").unwrap() + 4;
            (*id, page[at..at + 32].to_owned())
        })
    }
    /// What the last script run asks.
    fn asked() -> serde_json::Value {
        SEEN.with_borrow(|seen| {
            let js = &seen.ran.last().unwrap().1;
            serde_json::from_str(js.strip_prefix(&format!("window.pillOffstage(\"{}\",", last().1)).unwrap().strip_suffix(");").unwrap()).unwrap()
        })
    }
    /// The last view's page says this.
    fn says(mut said: serde_json::Value) {
        let (id, token) = last();
        said["type"] = "pill-offstage-native".into();
        said["token"] = token.into();
        told::<Fake>(id, &said.to_string());
    }
    fn is_ready() {
        says(serde_json::json!({ "n": 0, "t": "ready" }));
    }
    fn answers(with: serde_json::Value) {
        let mut said = with;
        said["n"] = asked()["n"].clone();
        says(said);
    }
    /// Opens a file in a window's view, its page answering as it should.
    async fn opened(owner: &'static str) -> Opened {
        let (was, asks) = (raised(), opens(owner, "<p>").await);
        if raised() > was {
            is_ready();
        }
        answers(serde_json::json!({ "t": "opened", "drawn": true, "title": "T", "blurb": "B" }));
        asks.await.unwrap().unwrap()
    }

    /// A PNG's first bytes, `across` by `down`, in base64.
    fn png(across: u32, down: u32) -> (Vec<u8>, String) {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(across.to_be_bytes());
        bytes.extend(down.to_be_bytes());
        bytes.push(8);
        let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let text = bytes.chunks(3).map(|c| {
            let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
            (0..4).map(|i| if i <= c.len() { letters[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }).collect::<String>()
        });
        let text = text.collect();
        (bytes, text)
    }

    #[test]
    fn only_what_fits_is_opened() {
        let with = |change: &dyn Fn(&mut Open)| {
            let mut req = opening("<p>");
            change(&mut req);
            checked_open(&req)
        };
        assert_eq!(with(&|_| {}), Ok(()));
        for kind in ["drawing", "slide", "site"] {
            assert_eq!(with(&|r| r.kind = kind.into()), Ok(()), "{kind}");
        }
        assert_eq!(with(&|r| r.code = "x".repeat(CODE_MOST)), Ok(()));
        assert_eq!(with(&|r| r.text = "x".repeat(TEXT_MOST)), Ok(()));
        assert_eq!(with(&|r| r.text.clear()), Ok(()));
        let no: [&dyn Fn(&mut Open); 11] = [
            &|r| r.code = "x".repeat(CODE_MOST + 1),
            &|r| r.code.clear(),
            &|r| r.code = "a</ScRiPt >".into(),
            &|r| r.code = "<!-- <script".into(),
            &|r| r.text = "x".repeat(TEXT_MOST + 1),
            &|r| r.kind = "video".into(),
            &|r| r.kind.clear(),
            &|r| r.side = -1.0,
            &|r| r.side = 16_384.0,
            &|r| r.side = f64::NAN,
            &|r| r.side = f64::INFINITY,
        ];
        for (i, change) in no.iter().enumerate() {
            assert_eq!(with(change), Err(Fault::Refused), "{i}");
        }
        assert!(stays_a_script("a < b; // <!-- alone") && stays_a_script("'<script>'"));
    }

    #[test]
    fn only_a_picture_of_a_size_the_app_uses_is_painted() {
        let of = |across, down| checked_paint(&Paint { across, down, ..painting("s") });
        for (across, down) in [(1, 1), (2_000, 2_000), (16_383, 244), (244, 16_383)] {
            assert_eq!(of(across, down), Ok(()), "{across} x {down}");
        }
        for (across, down) in [(0, 1), (1, 0), (16_384, 1), (1, 16_384), (2_001, 2_000), (u32::MAX, u32::MAX)] {
            assert_eq!(of(across, down), Err(Fault::Refused), "{across} x {down}");
        }
        for far in [f64::NAN, f64::INFINITY, 1e8, -1e8] {
            for req in [Paint { x: far, ..painting("s") }, Paint { y: far, ..painting("s") }, Paint { w: far, ..painting("s") }, Paint { h: far, ..painting("s") }] {
                assert_eq!(checked_paint(&req), Err(Fault::Refused), "{far}");
            }
        }
    }

    #[test]
    fn a_command_has_its_time_and_never_more_than_ten_seconds() {
        for (asked, ms) in [(None, 5_000), (Some(0), 100), (Some(99), 100), (Some(4_000), 4_000), (Some(10_001), 10_000), (Some(u64::MAX), 10_000)] {
            assert_eq!(within(asked), Duration::from_millis(ms), "{asked:?}");
        }
    }

    #[test]
    fn what_the_page_sends_is_read_and_what_is_wrong_is_said_in_one_word() {
        let open: Open = serde_json::from_value(serde_json::json!({ "code": "1", "as": "slide", "text": "", "side": 1, "timeoutMs": 7 })).unwrap();
        assert_eq!((open.kind.as_str(), open.timeout_ms, open.session_id), ("slide", Some(7), None));
        let open: Open = serde_json::from_value(serde_json::json!({ "sessionId": "s", "code": "1", "as": "slide", "text": "", "side": 1 })).unwrap();
        assert_eq!(open.session_id.as_deref(), Some("s"));
        let close: Close = serde_json::from_value(serde_json::json!({ "sessionId": null, "kill": true })).unwrap();
        assert!(close.kill && close.session_id.is_none());
        assert!(!serde_json::from_str::<Close>("{}").unwrap().kill);
        assert!(serde_json::from_value::<Paint>(serde_json::json!({ "sessionId": "s", "across": -1, "down": 1, "x": 0, "y": 0, "w": 1, "h": 1 })).is_err());
        let said = serde_json::to_value(Opened { session_id: "s".into(), drawn: true, title: "T".into(), blurb: "B".into() }).unwrap();
        assert_eq!(said, serde_json::json!({ "sessionId": "s", "drawn": true, "title": "T", "blurb": "B" }));
        // The words the page knows them by.
        let words = [Fault::Busy, Fault::Timeout, Fault::Died, Fault::Gone, Fault::Refused, Fault::Failed, Fault::Unavailable].map(String::from);
        assert_eq!(words, ["busy", "timeout", "died", "gone", "refused", "failed", "unavailable"]);
        let client = include_str!("../../client/app/src/platform/native.ts");
        for word in words {
            assert!(client.contains(&format!("`{word}`")), "{word}");
        }
    }

    #[test]
    fn the_page_holds_the_script_as_it_is_and_lets_nothing_else_in() {
        let code = "const a = \"__TOKEN__ __NONCE__ __CODE__ $&\";";
        let page = page(code, "tok", "non");
        assert_eq!(page.matches(code).count(), 1);
        assert_eq!(page.replace(code, "").matches("__").count(), 0, "every blank is filled: {page}");
        assert!(page.contains("default-src 'none'; script-src 'nonce-non'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'"));
        assert_eq!(page.matches("nonce=\"non\"").count(), 1);
        assert!(page.contains("})(\"tok\", ((secret) => {") && page.contains("})(\"tok\"));</script>") && page.contains(&format!("window.webkit.messageHandlers.{HANDLER};")));
        // Anyone on the window can read `hear`'s text: the token is not in it.
        assert_eq!(page.matches("tok\"").count(), 2, "{page}");
        assert!(page.lines().filter(|l| l.contains("const hear")).all(|l| l.contains("token === secret") && !l.contains("tok\"")));
        // The file's text is JSON in a script that is run, and ends nothing.
        let js = command("tok", &serde_json::json!({ "text": "</script>\"\n\u{2028}" }).to_string());
        assert!(js.starts_with("window.pillOffstage(\"tok\",{") && js.ends_with("});") && !js.contains('\n'));
        assert_ne!(secret().unwrap(), secret().unwrap());
        assert_eq!(secret().unwrap().len(), 32);
    }

    #[test]
    fn a_picture_is_a_png_of_the_size_asked_for() {
        let (bytes, text) = png(200, 100);
        assert_eq!(png_of(&text, 200, 100), Some(bytes));
        assert_eq!(png_of(&text, 100, 200), None);
        for no in ["", "AAAA", "not base64!", "data:image/png;base64,AAAA"] {
            assert_eq!(png_of(no, 200, 100), None, "{no}");
        }
    }

    #[test]
    fn the_commands_are_built_handled_and_granted_to_pills_own_windows_alone() {
        let main = include_str!("main.rs");
        let handler = &main[main.find("generate_handler![").unwrap()..];
        let handler = &handler[..handler.find(']').unwrap()];
        let manifests: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        for command in COMMANDS {
            assert!(include_str!("../build.rs").contains(&format!("\"{command}\"")), "{command}");
            assert!(handler.contains(&format!("offstage::{command},")), "{command}");
            let allow = format!("allow-{}", command.replace('_', "-"));
            assert_eq!(manifests["__app-acl__"]["permissions"][&allow]["commands"]["allow"], serde_json::json!([command]));
        }
        for call in ["offstage::allow_ipc(app, port)", "offstage::window_closed(&label)", "offstage::quitting()"] {
            assert!(main.contains(call), "{call}");
        }
        let cap: serde_json::Value = serde_json::from_str(&capability(PORT)).unwrap();
        assert_eq!((&cap["local"], &cap["remote"]["urls"]), (&serde_json::json!(false), &serde_json::json!(["http://127.0.0.1:7420"])));
        assert_eq!(cap["windows"], serde_json::json!([MAIN, POPOUT_GLOB]));
        assert!(cap.get("webviews").is_none());
        assert_eq!(cap["permissions"], serde_json::json!(["allow-pill-offstage-open", "allow-pill-offstage-paint", "allow-pill-offstage-close"]));
        let url = tauri::Url::parse("http://127.0.0.1:7420/").unwrap();
        assert!(crate::windows::is_allowed_caller(MAIN, &url, PORT) && crate::windows::is_allowed_caller("pop-1", &url, PORT));
        assert!(!crate::windows::is_allowed_caller(crate::tray::TRAY, &url, PORT));
        // None of Tauri's web views, in which its scripts and its IPC would be.
        for (name, src) in [("linux.rs", include_str!("offstage/linux.rs")), ("macos.rs", include_str!("offstage/macos.rs"))] {
            assert!(!src.contains("tauri::") && !src.contains("WebviewWindow"), "{name}");
        }
    }

    #[test]
    fn a_file_is_opened_and_painted_and_the_next_is_drawn_in_the_same_view() {
        with_time(async {
            let asks = opens(MAIN, "<p>").await;
            assert_eq!((raised(), ran()), (1, 0), "nothing is asked of a page that is not there yet");
            is_ready();
            let ask = asked();
            assert_eq!((&ask["t"], &ask["as"], &ask["text"], &ask["side"]), (&"open".into(), &"site".into(), &"<p>".into(), &760.0.into()));
            is_ready();
            assert_eq!(ran(), 1, "ready is said once");
            answers(serde_json::json!({ "t": "opened", "drawn": true, "title": "T".repeat(WORDS_MOST + 9), "blurb": "B" }));
            let first = asks.await.unwrap().unwrap();
            assert_eq!((first.drawn, first.title.len(), first.blurb.as_str()), (true, WORDS_MOST, "B"));

            let (bytes, text) = png(2, 1);
            let asks = paints(MAIN, &first.session_id).await;
            assert_eq!((&asked()["t"], &asked()["across"], &asked()["down"]), (&"paint".into(), &2.into(), &1.into()));
            answers(serde_json::json!({ "t": "painted", "png": text }));
            assert_eq!(asks.await.unwrap(), Ok(bytes));
            // A picture of another size is none.
            let asks = paints(MAIN, &first.session_id).await;
            answers(serde_json::json!({ "t": "painted", "png": png(1, 2).1 }));
            assert_eq!(asks.await.unwrap(), Err(Fault::Failed));
            // A file that does not draw, and an answer to something else: the view is as it was.
            for t in ["failed", "opened", "?"] {
                let asks = paints(MAIN, &first.session_id).await;
                answers(serde_json::json!({ "t": t }));
                assert_eq!(asks.await.unwrap(), Err(Fault::Failed), "{t}");
            }
            assert_eq!(opened(MAIN).await.session_id, first.session_id);
            assert_eq!((raised(), ended()), (1, vec![]));
            // Another script has a view of its own, and the old is ended.
            let other = Open { code: "another".into(), ..opening("<p>") };
            let asks = begun(async move { open::<Fake>(&Here, MAIN, other).await }).await;
            assert_eq!((raised(), ended().len()), (2, 1));
            is_ready();
            answers(serde_json::json!({ "t": "opened", "drawn": false }));
            let second = asks.await.unwrap().unwrap();
            assert!(!second.drawn && second.session_id != first.session_id);
            assert_eq!(paints(MAIN, &first.session_id).await.await.unwrap(), Err(Fault::Gone));
        });
    }

    #[test]
    fn past_its_time_the_view_is_ended_and_the_next_has_another() {
        with_time(async {
            let id = opened(MAIN).await.session_id;
            let from = Instant::now();
            assert_eq!(paints(MAIN, &id).await.await.unwrap(), Err(Fault::Timeout));
            assert!((400..1_000).contains(&from.elapsed().as_millis()), "{:?}", from.elapsed());
            assert_eq!(ended(), [last().0], "ended once the answer is there");
            // Too late for anyone.
            answers(serde_json::json!({ "t": "painted", "png": png(2, 1).1 }));
            assert_eq!(paints(MAIN, &id).await.await.unwrap(), Err(Fault::Gone));
            opened(MAIN).await;
            assert_eq!(raised(), 2);
            // As is one whose page never comes up.
            window_closed_of(MAIN);
            assert_eq!(opens(MAIN, "<p>").await.await.unwrap(), Err(Fault::Timeout));
            assert_eq!((raised(), ended().len(), ran()), (3, 3, 3));
        });
    }

    /// As `window_closed`, for the view of these tests.
    fn window_closed_of(label: &str) {
        end_if::<Fake>(|s| s.owner == label);
    }

    #[test]
    fn what_bears_no_word_of_the_views_is_not_heard() {
        with_time(async {
            let id = opened(MAIN).await.session_id;
            let asks = paints(MAIN, &id).await;
            let ((view, token), n) = (last(), asked()["n"].as_u64().unwrap());
            let said = |kind: &str, token: &str, n: u64| serde_json::json!({ "type": kind, "token": token, "n": n, "t": "painted", "png": png(2, 1).1 }).to_string();
            told::<Fake>(view, &said("pill-offstage-native", "a guess", n));
            told::<Fake>(view, &said("another", &token, n));
            told::<Fake>(view, &said("pill-offstage-native", &token, n + 1));
            told::<Fake>(view + 1_000, &said("pill-offstage-native", &token, n));
            told::<Fake>(view, "not JSON");
            told::<Fake>(view, &format!("{}{}", " ".repeat(SAID_MOST), said("pill-offstage-native", &token, n)));
            lost::<Fake>(view + 1_000, Fault::Died);
            tokio::task::yield_now().await;
            assert!(!asks.is_finished() && ended().is_empty());
            told::<Fake>(view, &said("pill-offstage-native", &token, n));
            assert!(asks.await.unwrap().is_ok());
        });
    }

    #[test]
    fn one_window_has_the_view_at_a_time_and_one_command() {
        with_time(async {
            let id = opened(MAIN).await.session_id;
            let asks = paints(MAIN, &id).await;
            assert_eq!(paints(MAIN, &id).await.await.unwrap(), Err(Fault::Busy));
            assert_eq!(opens(MAIN, "<p>").await.await.unwrap(), Err(Fault::Busy));
            assert_eq!(opens("pop-1", "<p>").await.await.unwrap(), Err(Fault::Busy));
            answers(serde_json::json!({ "t": "painted", "png": png(2, 1).1 }));
            assert!(asks.await.unwrap().is_ok());
            // Its turn is over a moment after its last command.
            assert_eq!(opens("pop-1", "<p>").await.await.unwrap(), Err(Fault::Busy));
            assert_eq!(paints("pop-1", &id).await.await.unwrap(), Err(Fault::Gone), "nor is its view another's to paint");
            tokio::time::sleep(TURN + Duration::from_millis(50)).await;
            let theirs = opened("pop-1").await.session_id;
            assert_eq!((raised(), ended().len()), (2, 1));
            assert_ne!(theirs, id);
            assert_eq!(paints(MAIN, &id).await.await.unwrap(), Err(Fault::Gone));
            // Closed by another window, it stays; by its own, or with it, it goes.
            close::<Fake>(&Here, MAIN, Close { session_id: None, kill: true }).await;
            close::<Fake>(&Here, "pop-1", Close { session_id: Some(id), kill: true }).await;
            window_closed_of(MAIN);
            assert_eq!(ended().len(), 1);
            window_closed_of("pop-1");
            assert_eq!(ended().len(), 2);
        });
    }

    #[test]
    fn a_file_for_a_view_that_is_gone_starts_no_other() {
        with_time(async {
            let into = |id: &str| Open { session_id: Some(id.into()), ..opening("<p>") };
            let asks = |owner: &'static str, req: Open| begun(async move { open::<Fake>(&Here, owner, req).await });
            assert_eq!(asks(MAIN, into("s")).await.await.unwrap(), Err(Fault::Gone), "there never was one");
            let id = opened(MAIN).await.session_id;
            let same = asks(MAIN, into(&id)).await;
            answers(serde_json::json!({ "t": "opened", "drawn": true }));
            assert_eq!(same.await.unwrap().unwrap().session_id, id);
            // Another's, one of another name, and one on another script.
            for (owner, req) in [("pop-1", into(&id)), (MAIN, into("another")), (MAIN, Open { code: "another".into(), ..into(&id) })] {
                assert_eq!(asks(owner, req).await.await.unwrap(), Err(Fault::Gone));
            }
            assert_eq!((raised(), ended()), (1, vec![]), "and the view is as it was");
            lost::<Fake>(last().0, Fault::Died);
            assert_eq!(asks(MAIN, into(&id)).await.await.unwrap(), Err(Fault::Gone));
            assert_eq!(raised(), 1);
            assert_ne!(opened(MAIN).await.session_id, id);
        });
    }

    type Left = Box<dyn FnOnce() + Send>;
    /// A main thread that is at something else until `comes_to_it`.
    #[derive(Clone, Default)]
    struct Away(Arc<std::sync::Mutex<Vec<Left>>>);
    impl Main for Away {
        fn run(&self, f: impl FnOnce() + Send + 'static) -> bool {
            self.0.lock().unwrap().push(Box::new(f));
            true
        }
    }
    impl Away {
        fn comes_to_it(&self) {
            let left = std::mem::take(&mut *self.0.lock().unwrap());
            left.into_iter().for_each(|f| f());
        }
    }

    #[test]
    fn a_command_the_main_thread_never_came_to_says_nothing_of_the_file() {
        with_time(async {
            let (away, req) = (Away::default(), opening("<p>"));
            let main = away.clone();
            let asks = begun(async move { open::<Fake>(&main, MAIN, req).await }).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            away.comes_to_it();
            assert_eq!(asks.await.unwrap(), Err(Fault::Gone));
            assert_eq!(raised(), 0, "it is not begun after its time");
            // One it came to, and that had its time, is the file's.
            let main = away.clone();
            let asks = begun(async move { open::<Fake>(&main, MAIN, opening("<p>")).await }).await;
            away.comes_to_it();
            tokio::time::sleep(Duration::from_millis(500)).await;
            away.comes_to_it();
            assert_eq!(asks.await.unwrap(), Err(Fault::Timeout));
            assert_eq!((raised(), ended().len()), (1, 1));
        });
    }

    #[test]
    fn on_macos_only_what_the_page_holds_and_the_page_itself_are_let_load() {
        let src = include_str!("offstage/macos.rs");
        let rules = src.split_once("const RULES: &str = r#\"").unwrap().1.split_once("\"#;").unwrap().0;
        let rules: serde_json::Value = serde_json::from_str(rules).unwrap();
        let rule = |filter: &str, does: &str| serde_json::json!({ "trigger": { "url-filter": filter, "url-filter-is-case-sensitive": true }, "action": { "type": does } });
        let all = serde_json::json!({ "trigger": { "url-filter": ".*" }, "action": { "type": "block" } });
        assert_eq!(rules, serde_json::json!([all, rule("^data:", "ignore-previous-rules"), rule("^about:blank$", "ignore-previous-rules")]));
    }

    #[test]
    fn closing_it_ends_what_it_is_at_when_told_to_and_only_then() {
        with_time(async {
            let id = opened(MAIN).await.session_id;
            let asks = paints(MAIN, &id).await;
            close::<Fake>(&Here, MAIN, Close { session_id: Some(id.clone()), kill: false }).await;
            assert!(ended().is_empty() && !asks.is_finished());
            close::<Fake>(&Here, MAIN, Close { session_id: Some(id), kill: true }).await;
            assert_eq!(ended().len(), 1);
            assert_eq!(asks.await.unwrap(), Err(Fault::Gone));
            opened(MAIN).await;
            close::<Fake>(&Here, MAIN, Close::default()).await;
            assert_eq!(ended().len(), 2);
            // With none there, nothing.
            close::<Fake>(&Here, MAIN, Close { session_id: None, kill: true }).await;
            assert_eq!(ended().len(), 2);
        });
    }

    #[test]
    fn a_view_that_dies_or_never_was_is_said_to_have() {
        with_time(async {
            let id = opened(MAIN).await.session_id;
            let asks = paints(MAIN, &id).await;
            lost::<Fake>(last().0, Fault::Died);
            assert_eq!(asks.await.unwrap(), Err(Fault::Died));
            assert_eq!(ended().len(), 1);
            SEEN.with_borrow_mut(|seen| seen.none = true);
            assert_eq!(opens(MAIN, "<p>").await.await.unwrap(), Err(Fault::Unavailable));
            SEEN.with_borrow_mut(|seen| seen.none = false);
            opened(MAIN).await;
        });
    }

    #[test]
    fn a_view_lost_before_it_is_handed_over_is_said_to_be_at_once() {
        with_time(async {
            SEEN.with_borrow_mut(|seen| seen.lost_at_once = Some(Fault::Unavailable));
            for raised_by_now in 1..=2 {
                let from = Instant::now();
                assert_eq!(opens(MAIN, "<p>").await.await.unwrap(), Err(Fault::Unavailable));
                assert!(from.elapsed() < Duration::from_millis(200), "not once its time is up: {:?}", from.elapsed());
                assert_eq!((raised(), ended().len(), ran()), (raised_by_now, raised_by_now, 0), "it is ended, and was asked nothing");
                assert_eq!(ended().last(), Some(&last().0));
            }
            DESK.with_borrow(|desk| assert!(desk.session.is_none() && desk.raising.is_none()));
            SEEN.with_borrow_mut(|seen| seen.lost_at_once = None);
            opened(MAIN).await;
            assert_eq!(raised(), 3);
        });
    }

    #[test]
    fn a_view_nobody_asks_anything_of_goes() {
        with_time(async {
            opened(MAIN).await;
            tokio::time::sleep(REST / 2).await;
            opened(MAIN).await;
            tokio::time::sleep(REST * 3 / 4).await;
            assert!(ended().is_empty(), "asked since");
            tokio::time::sleep(REST / 2).await;
            assert_eq!(ended().len(), 1);
        });
    }
}
