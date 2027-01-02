//! First-party computer use on this node: the bundled `cua-driver`, run as
//! an embedded daemon ([`supervisor`]), offered to every thread's harness
//! as Pill's own tool server [`CUA_SERVER`] (`pill_cua`).
//!
//! The server a harness starts is the node's own tool relay
//! ([`crate::tools::relay`]) marked for computer use: its calls reach this
//! node under the key of the thread it was started for, so the node always
//! knows which thread calls, whatever the harness says. For each call the
//! node
//! 1. refuses it when computer use is off, the thread's turn has ended, or
//!    the member stopped the thread's computer use;
//! 2. waits for the desktop lease ([`lease`]): one thread drives the
//!    desktop at a time, the others queue, first come first served;
//! 3. says the action in that thread's list, and only there
//!    ([`EntryBody::CuaAction`]);
//! 4. passes it to the embedded driver as it is (the driver's own packed
//!    tools, `apps`, `computer` and `browser`, listed as the driver lists
//!    them, so a newer driver's tools need no change here), with no approval
//!    of the driver's or the harness's: the tools are Pill's own and approved
//!    like `mcp__pill`;
//! 5. takes a live frame of the desktop afterwards, for the screens that
//!    have that thread open ([`CuaPipFrameEvent`]).
//!
//! Turned off in the settings, no harness is given the server, the
//! threads holding or waiting for the desktop let go, and the daemon stops:
//! a harness's own computer use (Codex's, say) then meets nothing of
//! Pill's.

pub mod actions;
pub mod discover;
pub mod host;
pub mod lease;
pub mod mcp;
pub mod os_permissions;
pub mod remote;
pub mod secret_fill;
pub mod supervisor;
mod takeover;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use pill_proto::cua::{
    ComputerUseSettings, ComputerUseStatus, CuaActionEvent, CuaActionKind, CuaActionStatus, CuaControl, CuaErrorKind, CuaLeaseEvent, CuaLeaseState, CuaPipFrameEvent, CuaTargetKind, CUA_SERVER, LEASE_IDLE_MS, PIP_MAX_EDGE,
    given_steps, packed_tool,
};
use pill_proto::transcript::EntryBody;
use pill_proto::ThreadId;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, broadcast, mpsc, watch};
use tokio::time::Instant;

use crate::node::now_ms;
use lease::{CuaLeaseManager, LeaseChange};
use mcp::McpError;
use os_permissions::{Asked, DriverNow, OsPermissionProbe, PermissionCenter, ShapeContext};
use supervisor::{CuaSupervisor, DriverConfig, Hold};

/// What the node's relay says in its first line for a computer-use server.
pub const RELAY_SERVER: &str = "cua";

/// What `initialize` tells an agent of computer use.
pub const INSTRUCTIONS: &str = "\
Native computer use is built in: the pill_cua tools drive this machine's desktop and are \
pre-approved, so don't ask permission just to use them (still follow any rule that says to ask \
before an action). Start with apps: {} lists the open apps, then select one by its pid, or launch \
one by name. computer then looks at that app's window ({}) and runs a batch of actions in it, each \
on the view it last gave you: prefer its numbered rows and names over points, put a known sequence \
in one call, and check the view that comes back. Pass stop: true when you are done with the app \
(this also frees the desktop for other threads unless you opened a browser session). \
For web pages use browser, which runs steps (navigate, click, type, scroll, eval) in order: \
profile \"isolated\" (or \"isolated:<name>\", kept for next time) is a clean browser of its own, \
\"existing\" the person's running one. The app and page you picked last until your turn ends or \
you leave the desktop idle: then pick them again. One thread drives the desktop at a time: a call \
may wait while another thread finishes. If computer \
use is turned off, lacks an OS permission, or needs a restart on a machine, don't give up or tell \
the person how to fix it: call ask_raise with a part { \"kind\": \"computer_use\", \"what\": \
\"<what you mean to do>\", \"permissions\": [<the missing ones, e.g. \"screen_recording\">] } \
(plus \"node\" for another machine) so they get a one-click setup card in Inbox and in this \
thread, then wait for that ask to be answered before you try again.";

/// The driver's tools no agent is given, and whose calls are refused:
/// installing a driver extension downloads code pill.dev does not ship
/// (the Perception extension's detector is AGPL-3.0-only, outside its
/// notices); `install_ffmpeg` runs a package manager; `check_for_update`
/// calls out to GitHub; `set_config` writes the driver's configuration,
/// which lives in the person's home and their own CuaDriver shares
/// (pill.dev sets the cursor itself); `list_sessions` would show one
/// thread the others' sessions. None is done from inside a thread.
pub const WITHHELD_TOOLS: [&str; 5] = ["install_extension", "install_ffmpeg", "check_for_update", "set_config", "list_sessions"];

/// How long one look at the OS permissions is waited on
/// ([`CuaRuntime::refresh_permissions`]).
pub const LOOK_WAIT: std::time::Duration = std::time::Duration::from_secs(12);

/// What a look at the OS permissions is held under ([`crate::fs_probe`]):
/// one at a time, however many ask.
const LOOK_KEY: &str = "cua-os-permissions";

/// Whether the driver's tool `name` is withheld, however it is spelled.
pub fn withheld(name: &str) -> bool {
    WITHHELD_TOOLS.contains(&name.trim().to_ascii_lowercase().as_str())
}

/// The driver session a thread's calls run in during its `hold`-th hold of
/// the desktop: its own, so one thread's capture scale, element tokens,
/// cursor and recordings never reach another's; and a new one each hold,
/// since a session ended when the thread let go (`end_session`) is refused
/// by the driver for the rest of its life. A session the agent names is
/// kept apart under the hold's.
pub fn session_for(thread: &ThreadId, hold: u64, asked: Option<&str>) -> String {
    let own = format!("pill-{}-{hold}", thread.as_str().trim_start_matches("thr_").to_ascii_lowercase());
    let asked: String = asked.unwrap_or_default().trim().to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(24).collect();
    let asked = asked.trim_matches('-');
    if asked.is_empty() { own } else { format!("{own}-{asked}") }
}

/// The most drags one `parallel_mouse_drag` may run: each is a pointer
/// device of its own in the driver (X servers allow few), and each session
/// costs a round trip while the thread holds the desktop.
pub const MAX_PARALLEL_DRAGS: usize = 16;

/// The most of an agent's session label said back in a refusal: the label
/// is the agent's own text, of any length.
const ECHOED_LABEL_MOST: usize = 40;

/// An agent's session `label` as a refusal says it back: on one line, at
/// most [`ECHOED_LABEL_MOST`] characters, with `…` where it was cut.
fn echoed_label(label: &str) -> String {
    let one_line = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut: String = one_line.chars().take(ECHOED_LABEL_MOST).collect();
    if one_line.chars().count() > ECHOED_LABEL_MOST {
        cut.push('…');
    }
    cut
}

/// Puts a call's driver sessions under the thread's hold ([`session_for`]),
/// in place, and returns each one it now names, the call's own first, once
/// each. `parallel_mouse_drag` runs each of its `drags` in a session of its
/// own (`drags[].session`, one pointer each): each is put under the hold's
/// too. Two drags that would share one (a label missing, or labels that
/// differ only in case, punctuation, letters outside ASCII or past the
/// first 24 characters) would move one pointer as one garbled gesture, so
/// the call is refused (`Err`, why) before anything is changed.
///
/// A packed tool's ([`packed_tool`]) names none and is left as it is: it
/// refuses an argument it does not know, and its session is the hold's own
/// connection ([`CuaSupervisor::agent_for`]).
pub fn rewrite_sessions(tool: &str, thread: &ThreadId, hold: u64, arguments: &mut Value) -> Result<Vec<String>, String> {
    if packed_tool(tool) {
        return Ok(Vec::new());
    }
    let own = session_for(thread, hold, arguments.get("session").and_then(Value::as_str));
    let mut drag_sessions = Vec::new();
    if tool.trim().eq_ignore_ascii_case("parallel_mouse_drag")
        && let Some(drags) = arguments.get("drags").and_then(Value::as_array)
    {
        if drags.len() > MAX_PARALLEL_DRAGS {
            return Err(format!("parallel_mouse_drag supports at most {MAX_PARALLEL_DRAGS} drags per call"));
        }
        let bare = session_for(thread, hold, None);
        let mut seen = std::collections::HashSet::new();
        for drag in drags.iter().filter_map(Value::as_object) {
            let Some(label) = drag.get("session").and_then(Value::as_str).map(str::trim).filter(|label| !label.is_empty()) else {
                return Err("each drag in parallel_mouse_drag requires a non-empty session label".to_owned());
            };
            let session = session_for(thread, hold, Some(label));
            if session == bare || !seen.insert(session.clone()) {
                return Err(format!(
                    "each drag in parallel_mouse_drag needs its own session label in ASCII letters and digits, distinct beyond case, punctuation and the first 24 characters: \"{}\" is empty or another drag's",
                    echoed_label(label)
                ));
            }
            drag_sessions.push(session);
        }
    }
    let Some(fields) = arguments.as_object_mut() else { return Ok(vec![own]) };
    fields.insert("session".to_owned(), json!(own));
    if let Some(drags) = fields.get_mut("drags").and_then(Value::as_array_mut) {
        for (drag, session) in drags.iter_mut().filter_map(Value::as_object_mut).zip(&drag_sessions) {
            drag.insert("session".to_owned(), json!(session));
        }
    }
    let mut sessions = vec![own.clone()];
    sessions.extend(drag_sessions.into_iter().filter(|session| *session != own));
    Ok(sessions)
}

/// The versions of the tool protocol answered in.
const VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];
/// The most one call of the driver's may take, whatever it asks for: a
/// little over the 600 s the driver itself allows at most (a
/// `browser_download`'s), so its own answer that the time is up comes first.
/// The hub (610 s), and a place driving this machine from elsewhere, wait a
/// little longer still, so this node always gives up before them.
const CALL_WAIT: Duration = Duration::from_secs(605);
/// How long a call that only reads ([`SNAPSHOT_TOOLS`]) may take.
const SNAPSHOT_CALL_WAIT: Duration = Duration::from_secs(30);
/// How long a single step may take, and a tool this node doesn't know.
const ACTION_CALL_WAIT: Duration = Duration::from_secs(60);
/// How long a batch, a wait, a page load or a download ([`LONG_TOOLS`]), or
/// a call the person may have to answer first ([`prompts_user`]), may take:
/// less than the 300 s Claude Code waits for a tool, so the agent
/// reads why it ended instead of its own harness giving up.
const LONG_CALL_WAIT: Duration = Duration::from_secs(240);
/// What a call that says its own `timeout_ms` gets on top of it: the
/// driver's own answer that the time is up comes first.
const TIMEOUT_MARGIN: Duration = Duration::from_secs(15);
/// How long a driver that says it is busy is asked again before anything is
/// done about it: a cancelled call may still be letting go of a button or
/// the focus, and the node's own short calls (a look at the permissions, a
/// session's end) are soon over.
const BUSY_GRACE: Duration = Duration::from_secs(2);
/// How many times a busy driver is asked again within [`BUSY_GRACE`].
const BUSY_ASKS: u32 = 8;

/// The driver's tools that only read: a call of one may be sent again,
/// unless it asks the person something ([`only_reads`]).
const SNAPSHOT_TOOLS: [&str; 18] = [
    "list_windows",
    "list_apps",
    "get_window_state",
    "get_accessibility_tree",
    "get_screen_size",
    "get_desktop_state",
    "get_cursor_position",
    "clipboard_read",
    "get_browser_state",
    "health_report",
    "check_permissions",
    "get_config",
    "get_session",
    "get_recording_state",
    "get_agent_cursor_state",
    "get_guide",
    "zoom",
    "page",
];

/// The driver's tools that take long by nature. `computer` and `browser` do
/// even when they only look: the first look at an app starts its capture and
/// may wake its accessibility, and a browser may be attached to first.
const LONG_TOOLS: [&str; 11] = [
    "run_steps",
    "run_script",
    "replay_trajectory",
    "verify_state",
    "wait",
    "browser_prepare",
    "browser_navigate",
    "browser_download",
    "parse_visual_regions",
    "computer",
    "browser",
];

/// Whether a call of `tool` with `arguments` may have the OS ask the person
/// for consent (macOS's Automation or Screen Recording), which it then waits
/// on: ending the driver meanwhile ends the question too.
fn prompts_user(tool: &str, arguments: &Value) -> bool {
    match tool.trim().to_ascii_lowercase().as_str() {
        "check_permissions" => arguments.get("prompt").and_then(Value::as_bool).unwrap_or(false),
        "invoke_menu" | "start_recording" => true,
        _ => false,
    }
}

/// Whether a call of the driver's tool `tool` with `arguments` only reads,
/// however the tool is spelled. One that asks the person something doesn't:
/// sent again, it would ask twice. A packed tool only reads when it was
/// given nothing to do: no app to pick, launch or bring forward, no action
/// or step, no browser, profile or tab to turn to.
fn only_reads(tool: &str, arguments: &Value) -> bool {
    let tool = tool.trim().to_ascii_lowercase();
    let none = |keys: &[&str]| keys.iter().all(|key| arguments.get(*key).is_none_or(Value::is_null));
    match tool.as_str() {
        "apps" => none(&["select", "launch"]) && arguments.get("focus") != Some(&Value::Bool(true)),
        "computer" => !actions::stops(arguments) && !given_steps(arguments, "actions"),
        "browser" => !given_steps(arguments, "steps") && none(&["profile", "pid", "app", "window_id", "tab"]),
        _ => SNAPSHOT_TOOLS.contains(&tool.as_str()) && !prompts_user(&tool, arguments),
    }
}

/// How long each kind of call is waited on.
#[derive(Clone, Copy, Debug)]
struct CallWaits {
    snapshot: Duration,
    action: Duration,
    long: Duration,
    most: Duration,
    /// How long a busy driver has to be free again.
    grace: Duration,
}

impl Default for CallWaits {
    fn default() -> Self {
        Self { snapshot: SNAPSHOT_CALL_WAIT, action: ACTION_CALL_WAIT, long: LONG_CALL_WAIT, most: CALL_WAIT, grace: BUSY_GRACE }
    }
}

impl CallWaits {
    /// How long a call of `tool` with `arguments` is waited on: its kind's
    /// time, or longer when it says so itself (`timeout_ms`, or the sum of
    /// its steps' for `run_steps`), up to the most any call may take.
    fn call_wait_for(&self, tool: &str, arguments: &Value) -> Duration {
        let tool = tool.trim().to_ascii_lowercase();
        // A launch waits for the app's first window.
        let launches = tool == "apps" && arguments.get("launch").is_some_and(|name| !name.is_null());
        let base = if LONG_TOOLS.contains(&tool.as_str()) || launches || prompts_user(&tool, arguments) {
            self.long
        } else if only_reads(&tool, arguments) {
            self.snapshot
        } else {
            self.action
        };
        let asked = |of: &Value| of.get("timeout_ms").and_then(|ms| ms.as_u64().or_else(|| ms.as_f64().map(|ms| ms as u64))).unwrap_or(0);
        let mut ms = asked(arguments);
        if tool == "run_steps" {
            let steps = arguments.get("steps").and_then(Value::as_array).into_iter().flatten().map(asked).fold(0, u64::saturating_add);
            ms = ms.max(steps);
        }
        if ms == 0 {
            return base;
        }
        Duration::from_millis(ms).saturating_add(TIMEOUT_MARGIN).max(base).min(self.most)
    }
}
/// How long the driver has to list its tools.
const LIST_WAIT: Duration = Duration::from_secs(30);
/// How long a live frame may take.
const FRAME_WAIT: Duration = Duration::from_secs(5);
/// How long finding whose window the agent is in may take: a step's answer
/// waits for it.
const OWNER_WAIT: Duration = Duration::from_secs(2);
/// Live frames keep coming this long after the last call, between calls.
const PIP_ACTIVE: Duration = Duration::from_secs(10);
/// How often the holder's turn and idle time are looked at.
const SWEEP: Duration = Duration::from_secs(2);
/// How often the OS permissions are looked at by themselves, whether or
/// not computer use is on (a change is told to the hub at once): often
/// before the first look, while a new grant waits for the driver's restart,
/// or for a while after the member asked (Refresh, a press); seldom
/// otherwise, a required permission not granted too, since on macOS each
/// look starts a process. A Mac that never grants is looked at once a
/// minute, not every 10 s for ever; while the Permissions screen is open,
/// its own refresh asks for looks (spec §6.5), and each of those keeps the
/// watch at its often pace.
const PERMISSIONS_WATCH_SOON: Duration = Duration::from_secs(10);
const PERMISSIONS_WATCH_CALM: Duration = Duration::from_secs(60);
/// How long a member's look or press keeps the watch at its often pace.
const PERMISSIONS_ASKED_FOR: Duration = Duration::from_secs(60);
/// How long a press for the system's own question is waited for before it
/// is answered as asked (macOS Automation waits for the person).
const REQUEST_WAIT: Duration = Duration::from_secs(2);

/// [`CuaRuntime::next_look`]'s pace: [`PERMISSIONS_WATCH_SOON`] only just
/// after the member asked (`asked_lately`), before the first look, or while
/// a required grant waits for the driver's restart; [`PERMISSIONS_WATCH_CALM`]
/// otherwise, a required permission not granted too.
fn look_pace(asked_lately: bool, permissions: &pill_proto::cua::CuaPermissions) -> Duration {
    if asked_lately || permissions.checked_at.is_none() || permissions.restart_required() { PERMISSIONS_WATCH_SOON } else { PERMISSIONS_WATCH_CALM }
}

/// What the node does for computer use: where its events go.
pub trait CuaHost: Send + Sync + 'static {
    /// An entry of `thread`'s list, said under `key` (said again in place).
    fn entry(&self, thread: &ThreadId, key: &str, open: bool, entry: EntryBody);
    /// A live frame, for the screens that have its thread open.
    fn pip(&self, frame: CuaPipFrameEvent);
    /// How computer use stands, for the hub.
    fn status(&self, status: ComputerUseStatus);
    /// `thread` has a turn running now.
    fn turn_running(&self, thread: &ThreadId) -> bool;
    /// `thread`'s turn is being stopped.
    fn stopping(&self, thread: &ThreadId) -> bool;
    /// Which turn `thread` runs now (when it began), if any.
    fn turn_mark(&self, thread: &ThreadId) -> Option<i64>;
    /// Why `thread` may not use this machine's desktop at all, if it may
    /// not: it runs in an Isolated VM, in a cloud sandbox, or only reads.
    fn desktop_refused(&self, thread: &ThreadId) -> Option<String>;
    /// Why `thread` may drive no desktop at all, another machine's through
    /// the hub neither, if it may not: it runs in an Isolated VM or under a
    /// thread that does, or only reads. Never that it runs in a cloud
    /// sandbox: such a thread drives another machine's
    /// ([`CuaHost::desktop_refused`] refuses it the sandbox's own alone).
    fn remote_desktop_refused(&self, thread: &ThreadId) -> Option<String>;
    /// Sends a frame to the hub: remote computer use's ([`remote`]).
    /// Whether it went.
    fn send_frame(&self, _frame: pill_proto::wire::NodeFrame) -> bool {
        false
    }
}

/// Where a thread's agent works, as its calls say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Works {
    /// Nowhere it has said, or the desktop as a whole: its frames are the
    /// desktop's when no window is named.
    #[default]
    Desktop,
    /// In an app or a browser of its own choosing, by its process once that is
    /// known: its frames are that app's window or none, never the person's
    /// desktop, which the agent is not at.
    App(Option<u32>),
}

/// Where a thread's agent is, as far as is known: [`ThreadPip`]'s `works`,
/// `selected` and `browser`.
type Known = (Works, Option<(u32, Option<String>)>, Option<String>);

/// What one thread's live frames carry.
#[derive(Default)]
struct ThreadPip {
    seq: u64,
    active_until: Option<Instant>,
    label: Option<String>,
    app: Option<String>,
    /// The window the agent works in (`pid`, `window_id`), as its calls
    /// last said: its frames are that window's, captured by the OS even
    /// behind others. None: as `works` has it.
    target: Option<(u32, u32)>,
    works: Works,
    /// The browser the agent's last `browser` call was in, as that named it
    /// ([`actions::browser_named`]; empty: the driver's choice): the next one
    /// in it keeps the window found. None once the agent works elsewhere, or
    /// where that call left it is not known.
    browser: Option<String>,
    /// The window whose owner was last asked after ([`CuaRuntime::owner_of`])
    /// and has no name: not asked after at every look.
    asked: Option<(u32, u32)>,
    /// The app selected for `computer` (by `apps`, or by a `browser` call that
    /// names its browser), whose calls name a window of it but neither its
    /// process nor its name. None, or no name: found by the window.
    selected: Option<(u32, Option<String>)>,
    /// The driver's generation that answered the last call: what is known of
    /// `selected` and `browser` is that one's. 0 while a call is not
    /// answered: given up on, it has the driver let go of both.
    driver: u64,
    /// The last hold a `browser` call was made in (0: none): its browser
    /// session, and the tabs in it, last only as long as that hold.
    browser_hold: u64,
}

impl ThreadPip {
    /// The agent works in the app of process `pid`, in its window `window`:
    /// either none while it is not known.
    fn enter(&mut self, pid: Option<u32>, window: Option<u32>, app: Option<String>) {
        self.works = Works::App(pid);
        self.target = pid.zip(window);
        self.app = app;
    }

    /// Which app and browser the driver has the agent in is no longer known:
    /// the next call asks again.
    fn forget_driver(&mut self) {
        self.selected = None;
        self.browser = None;
        self.asked = None;
    }

    /// Where the agent is, as far as is known.
    fn known(&self) -> Known {
        (self.works, self.selected.clone(), self.browser.clone())
    }

    /// Whether a `browser` call that names no browser stays in the one of the
    /// call before: the driver keeps only one of its own (`isolated`), and
    /// that while it is the app selected. Any other time it chooses again.
    fn stays_in_browser(&self) -> bool {
        let selected = self.selected.as_ref().map(|(pid, _)| *pid);
        self.browser.as_deref().is_some_and(actions::own_browser) && selected.is_some() && self.works == Works::App(selected)
    }
}

/// What is asked of the driver after a call whose answer does not say where it
/// left the agent ([`CuaRuntime::look_where`]).
struct WhereLook {
    /// What was known as it was asked: an answer to a thread that went
    /// elsewhere since is dropped.
    before: Known,
    /// The call selects an app for `computer`: that one is where it works.
    /// Else it is the browser attached.
    selects: bool,
    /// The window the call named.
    window: Option<u32>,
    /// With no app selected, the agent is in none.
    or_nowhere: bool,
    /// The call did something: its frame is due once this is known.
    wakes: bool,
}

#[derive(Default)]
struct Pip {
    threads: HashMap<ThreadId, ThreadPip>,
    last_frame: Option<Instant>,
}

pub struct CuaRuntime {
    supervisor: CuaSupervisor,
    lease: CuaLeaseManager,
    settings: RwLock<ComputerUseSettings>,
    /// The hub of the present connection speaks computer use.
    hub_speaks: AtomicBool,
    host: OnceLock<Arc<dyn CuaHost>>,
    /// Bumped for a thread when the member stops its computer use.
    stops: Mutex<HashMap<ThreadId, watch::Sender<u64>>>,
    /// Threads whose computer use the member stopped, by the turn it was
    /// stopped in: that turn uses it no more; the next one may.
    stopped_turns: Mutex<HashMap<ThreadId, Option<i64>>>,
    /// Each thread's step for its calls refused while computer use is off,
    /// by the turn it was said in.
    refused_steps: Mutex<HashMap<ThreadId, (Option<i64>, String)>>,
    /// The entry each thread's present hold is said under.
    lease_keys: Mutex<HashMap<ThreadId, String>>,
    pip: Mutex<Pip>,
    pip_wake: Notify,
    /// The threads a screen has open now, as the hub last said: only those
    /// get live frames.
    watched: Mutex<std::collections::HashSet<ThreadId>>,
    /// Each thread's present hold of the desktop, numbered from one count
    /// for the node: a hold's sessions are never a later hold's.
    holds: Mutex<HashMap<ThreadId, u64>>,
    next_hold: AtomicU64,
    /// The driver sessions each thread has used, by the daemon's generation
    /// they were in: ended when it lets go.
    sessions: Mutex<HashMap<ThreadId, std::collections::BTreeSet<(u64, String)>>>,
    /// Sessions whose cursor setting was applied, by generation.
    cursor_set: Mutex<std::collections::HashSet<(u64, String)>>,
    /// Sessions to end, by the generation they were of.
    to_end: Mutex<Vec<(u64, String)>>,
    /// Holds that ended, whose connection to the driver is to be ended.
    retired: Mutex<Vec<Hold>>,
    /// Woken as a hold ends, to end what it kept in the driver at once.
    tidy: Notify,
    /// The driver's tools: by generation, and kept on disk by the driver's
    /// file, so a harness's start never starts the daemon after the first.
    tools: Mutex<Option<(u64, Vec<Value>)>>,
    tools_file: PathBuf,
    /// What harnesses are offered changed: their lists are said again.
    changed: broadcast::Sender<()>,
    last_status: Mutex<Option<ComputerUseStatus>>,
    ids: AtomicU64,
    /// The node's own look at the OS permissions.
    permissions: PermissionCenter,
    /// The app the OS lists the node under (`Pill`, `Pill Node`), read once.
    host_app_name: OnceLock<Option<String>>,
    /// The generation last restarted by itself for a grant: never twice
    /// for the same one.
    auto_restarted: AtomicU64,
    /// Looks at the OS permissions one at a time.
    looking: tokio::sync::Mutex<()>,
    /// When the member last asked for a look or pressed for a permission.
    asked_at: Mutex<Option<Instant>>,
    /// Held while the node asks the driver where it has the agent, on the
    /// agent's own connection ([`Self::look_where`]). That takes one call at a
    /// time, so the agent's next one waits for it.
    where_look: Arc<tokio::sync::Mutex<()>>,
    /// The permissions whose system question is being asked now: a second
    /// press waits for the first answer, never another blocked thread.
    requesting: Mutex<std::collections::HashSet<String>>,
    /// Held (shared) by every call that has the desktop, from before it
    /// asks for the driver until the driver answered; taken whole by a
    /// restart or a reset the node makes by itself, which is given up
    /// rather than wait. So neither ends the driver under a step, and a
    /// step never starts on a driver going away. A call still queued for
    /// the desktop holds nothing: it never keeps a stuck driver from being
    /// reset ([`Self::claim_reset`]).
    driver_gate: tokio::sync::RwLock<()>,
    /// How long each kind of call is waited on.
    call_waits: CallWaits,
    /// The generation a call was last given up on before it answered (0:
    /// none): the driver may still be at it, and refuse every other call
    /// as busy.
    abandoned_generation: AtomicU64,
    /// Remote computer use through the hub, as the calling place and as
    /// the machine driven ([`remote`]).
    remote: remote::RemoteCua,
    /// The vaulted logins' fields being typed here ([`secret_fill`]).
    secret_fills: secret_fill::SecretFills,
    /// The person who drives the desktop in place of its holder's agent
    /// ([`takeover`]).
    takeovers: takeover::Takeovers,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A tool's result that failed, in the harness's words.
fn tool_error(text: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }], "isError": true })
}

/// Which machine a refusal is about, as the agent that called reads it:
/// its own (`Here`), or this one driven from another place (`Away`, with
/// how the hub said this machine is known), so the ask it raises names
/// this machine and not the caller's.
#[derive(Clone, Debug)]
pub(crate) enum Machine {
    Here,
    Away(Option<pill_proto::remote_cua::CuaTargetInfo>),
}

impl Machine {
    /// "this machine", or "that machine (Studio Mac)".
    fn words(&self) -> String {
        match self {
            Machine::Here => "this machine".to_owned(),
            Machine::Away(Some(this)) if !this.name.trim().is_empty() => format!("that machine ({})", this.name.trim()),
            Machine::Away(Some(this)) => format!("that machine ({})", this.node),
            Machine::Away(None) => "that machine".to_owned(),
        }
    }

    /// Its node id, for an ask's `node`: none for the caller's own.
    fn node(&self) -> Option<&pill_proto::NodeId> {
        match self {
            Machine::Away(Some(this)) => Some(&this.node),
            _ => None,
        }
    }
}

/// `text` as one sentence: one full stop at its end, never two.
fn sentence(text: &str) -> String {
    format!("{}.", text.trim_end().trim_end_matches('.'))
}

/// What an agent is told to do when computer use cannot run on a machine:
/// raise a `computer_use` ask (the one-click card in Inbox and in the
/// thread), never stop at telling the person what to press, and try again
/// once it is answered. `permissions` are the canonical names it lacks
/// ([`pill_proto::cua::permission`]). Follows a whole sentence. The hub's
/// own refusals say the same words ([`pill_proto::cua::ask_guidance`]).
pub(crate) fn ask_guidance(permissions: &[String], machine: &Machine) -> String {
    pill_proto::cua::ask_guidance(permissions, machine.node(), matches!(machine, Machine::Away(None)))
}

/// A permission this machine reports that it can't use now, and that an
/// ask can name: known by its canonical name, not granted, and not only
/// waiting for the driver's restart.
fn not_usable(item: &pill_proto::cua::CuaPermission) -> bool {
    pill_proto::cua::permission::known(&item.name) && !item.state.usable() && item.state != pill_proto::cua::CuaPermissionState::RestartRequired
}

/// The canonical names of the OS permissions a step lacks: the required
/// ones the machine reports not granted, then those the driver's own words
/// name, each only when the machine reports it not usable (a name in an
/// error, "…in the accessibility tree", is no grant missing).
pub(crate) fn lacking_permissions(permissions: &pill_proto::cua::CuaPermissions, said: &str) -> Vec<String> {
    use pill_proto::cua::permission;
    let mut lacking = permissions.lacking();
    let said = said.to_ascii_lowercase();
    for name in permission::ALL {
        let named = said.contains(name)
            || said.contains(&name.replace('_', " "))
            || (name == permission::AUTOMATION && said.contains("apple events"))
            || (name == permission::SCREEN_RECORDING && said.contains("screen capture"));
        if named && permissions.get(name).is_some_and(not_usable) && !lacking.iter().any(|have| have == name) {
            lacking.push(name.to_owned());
        }
    }
    lacking.truncate(pill_proto::ask::CUA_PERMISSIONS_MOST);
    lacking
}

/// What an agent is told after a step failed for want of OS access on
/// `machine`: the permissions missing, or that a grant waits for a
/// restart, or those it may be missing, with the ask to raise. None when
/// the machine reports every permission usable: an ask would be answered
/// at once and the step fail again, so the driver's words stand alone.
pub(crate) fn access_guidance(permissions: &pill_proto::cua::CuaPermissions, said: &str, machine: &Machine) -> Option<String> {
    let lacking = lacking_permissions(permissions, said);
    let words = machine.words();
    if !lacking.is_empty() {
        return Some(format!("Computer use on {words} is missing {}. {}", lacking.join(", "), ask_guidance(&lacking, machine)));
    }
    if permissions.restart_required() {
        return Some(format!(
            "A permission was granted, but computer use on {words} must restart to use it (it restarts by itself once no thread is using the desktop). If the next try fails the same way, ask for it. {}",
            ask_guidance(&[], machine)
        ));
    }
    let maybe: Vec<String> = permissions.items.iter().filter(|item| not_usable(item)).map(|item| item.name.clone()).take(pill_proto::ask::CUA_PERMISSIONS_MOST).collect();
    if maybe.is_empty() {
        return None;
    }
    Some(format!(
        "Computer use on {words} may be missing one of these, which it reports not granted: {}. Keep in `permissions` only the one this step needs. {}",
        maybe.join(", "),
        ask_guidance(&maybe, machine)
    ))
}

/// A failed tool result with `guidance` added for the agent, after what
/// the driver said; whatever else it carries (`structuredContent`,
/// `_meta`) is kept.
fn with_guidance(mut result: Value, guidance: String) -> Value {
    let Some(fields) = result.as_object_mut() else { return tool_error(guidance) };
    let said = json!({ "type": "text", "text": guidance });
    match fields.get_mut("content").and_then(Value::as_array_mut) {
        Some(content) => content.push(said),
        None => {
            fields.insert("content".into(), json!([said]));
        }
    }
    result
}

/// Computer use is off on `machine`: what its step says, and what the
/// agent is told, with the ask to raise.
fn off_refusal(machine: &Machine) -> (String, String) {
    let step = format!("Computer use is turned off on {}.", machine.words());
    let said = format!("{step} {}", ask_guidance(&[], machine));
    (step, said)
}

/// Whether a driver's error is about an OS permission: one of the phrases
/// the driver and the systems use for it, or `tcc` as a word of its own
/// (never inside another, as in `tcc_widget`).
fn about_access(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    const PHRASES: [&str; 12] = [
        "accessibility permission",
        "accessibility access",
        "screen recording",
        "screen_recording",
        "screen capture permission",
        "not trusted",
        "permission denied",
        "permission is not granted",
        "permission not granted",
        "not authorized to send apple events",
        "missing permission",
        "portal denied",
    ];
    PHRASES.iter().any(|phrase| said.contains(phrase)) || said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).any(|word| word == "tcc")
}

/// Whether a driver's refusal says a window is no longer there as it was
/// named: closed, or now another process's. macOS's gives a code for it;
/// Linux's and Windows's say it in words alone.
fn window_gone(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    const PHRASES: [&str; 6] = [
        "window_id_not_found",
        "window_owner_pid_mismatch",
        "window not found",
        "no such window",
        // Linux: the process ended, or the window is not its own.
        "is stale or no longer running",
        // Windows: no such window.
        "no window with window_id",
    ];
    // Windows: `window_id 7 belongs to pid 12, not pid 4.`
    PHRASES.iter().any(|phrase| said.contains(phrase)) || said.split_once(" belongs to pid ").is_some_and(|(_, owner)| owner.contains(", not pid "))
}

/// The first text of a result.
fn text_of(result: &Value) -> Option<String> {
    result.get("content")?.as_array()?.iter().find_map(|part| part.get("text").and_then(Value::as_str)).map(cut)
}

/// A failure's words as a step keeps them.
fn cut(said: &str) -> String {
    said.chars().take(300).collect()
}

/// Why the driver refused a call, having run none of it: it takes one at a
/// time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    /// It is at another call.
    InProgress,
    /// A call that was cancelled has not ended yet.
    Stopping,
}

/// The code of the driver's own refusals.
const BUSY_CODE: i64 = -32000;

/// Whether `answer` is the driver's refusal of a call while it is at
/// another: the JSON-RPC error it gives before it runs anything, and that
/// alone, for the call is sent again on its word. A tool's failed result is
/// never one, whatever it says: the tool ran, and its text may be a script's
/// or the screen's.
fn busy_refusal(answer: &Result<Value, McpError>) -> Option<Busy> {
    let Err(McpError::Server { code: BUSY_CODE, message }) = answer else { return None };
    let said = message.trim().to_ascii_lowercase();
    if said.starts_with("previous call still stopping") {
        Some(Busy::Stopping)
    } else if said.starts_with("a call is in progress") || said.starts_with("a turn is in progress") {
        Some(Busy::InProgress)
    } else {
        None
    }
}

/// What an agent is told after a reset: what it read before is gone.
const RESET_SAID: &str = "The driver was reset so the desktop isn't left blocked: element tokens and browser targets and refs from before no longer work, and any recording has stopped.";

/// What an agent is told of a call the driver gave no answer to within
/// `wait`: whether the driver was `reset`, and what to do next.
fn timed_out(tool: &str, arguments: &Value, wait: Duration, reset: bool, machine: &Machine) -> String {
    let after = if reset { RESET_SAID } else { "The driver wasn't reset: another call is still using it." };
    let next = if !only_reads(tool, arguments) {
        "It may have taken effect: check the screen before you try again."
    } else if actions::app_of(arguments).is_some() && arguments.get("pid").is_none() {
        "The app may still be starting: wait a moment and try again, or target it by `pid`."
    } else {
        "Wait a moment and try again."
    };
    format!("{} gave no answer within {} seconds on {}. {after} {next}", tool.trim(), wait.as_secs().max(1), machine.words())
}

/// A picture taken for the person who drives, in their session (`human`), is
/// one their points may be on: the driver keeps its scale.
fn actions_on(arguments: &mut Value, human: Option<&str>) {
    if let Some(session) = human {
        arguments["display_only"] = json!(false);
        arguments["session"] = json!(session);
    }
}

/// Ends when `stop` is bumped (or its sender goes).
async fn stopped(mut stop: watch::Receiver<u64>) {
    let _ = stop.changed().await;
}

impl CuaRuntime {
    /// Computer use with no look of its own at the OS: the driver's report
    /// is all there is.
    pub fn new(config: DriverConfig) -> Arc<Self> {
        Self::with_probe(config, Arc::new(os_permissions::NoProbe))
    }

    /// Computer use that looks at the OS permissions with `probe`.
    pub fn with_probe(config: DriverConfig, probe: Arc<dyn OsPermissionProbe>) -> Arc<Self> {
        Self::with_waits(config, probe, CallWaits::default())
    }

    fn with_waits(config: DriverConfig, probe: Arc<dyn OsPermissionProbe>, call_waits: CallWaits) -> Arc<Self> {
        let tools_file = config.run_dir.join("cua-tools.json");
        Arc::new(Self {
            supervisor: CuaSupervisor::new(config),
            lease: CuaLeaseManager::new(Duration::from_millis(LEASE_IDLE_MS)),
            settings: RwLock::new(ComputerUseSettings::default()),
            hub_speaks: AtomicBool::new(false),
            host: OnceLock::new(),
            stops: Mutex::default(),
            stopped_turns: Mutex::default(),
            refused_steps: Mutex::default(),
            lease_keys: Mutex::default(),
            pip: Mutex::default(),
            pip_wake: Notify::new(),
            watched: Mutex::default(),
            holds: Mutex::default(),
            next_hold: AtomicU64::new(1),
            sessions: Mutex::default(),
            cursor_set: Mutex::default(),
            to_end: Mutex::default(),
            retired: Mutex::default(),
            tidy: Notify::new(),
            tools: Mutex::new(None),
            tools_file,
            changed: broadcast::channel(16).0,
            last_status: Mutex::new(None),
            ids: AtomicU64::new(1),
            permissions: PermissionCenter::new(probe),
            host_app_name: OnceLock::new(),
            auto_restarted: AtomicU64::new(0),
            looking: tokio::sync::Mutex::new(()),
            asked_at: Mutex::new(None),
            where_look: Arc::default(),
            requesting: Mutex::default(),
            driver_gate: tokio::sync::RwLock::new(()),
            call_waits,
            abandoned_generation: AtomicU64::new(0),
            remote: remote::RemoteCua::default(),
            secret_fills: secret_fill::SecretFills::default(),
            takeovers: takeover::Takeovers::default(),
        })
    }

    /// The node's computer use: the bundled driver found where Pill puts
    /// it, its socket in the node's own folder.
    pub fn for_node(data: &Path) -> Arc<Self> {
        let run_dir = data.join("run");
        let socket = discover::socket_path(data).unwrap_or_else(|err| {
            tracing::warn!(error = %err, "the computer-use driver's private folder could not be made");
            run_dir.join("cua-driver.sock")
        });
        let exe = std::env::current_exe().ok();
        let binary = discover::find_driver();
        let host_bundle_id = discover::host_bundle_id(&|name| std::env::var(name).ok(), exe.as_deref());
        match &binary {
            Some(binary) => tracing::info!(driver = %binary.display(), host = host_bundle_id.as_deref().unwrap_or(""), "computer use: the bundled driver"),
            None => tracing::info!("computer use: no bundled cua-driver beside the node"),
        }
        Self::with_probe(DriverConfig { binary, socket, run_dir, host_bundle_id, home: data.join("cua-home") }, os_permissions::platform_probe_for(data))
    }

    /// Where events go; the first one set stays.
    pub fn set_host(self: &Arc<Self>, host: Arc<dyn CuaHost>) {
        let _ = self.host.set(host);
        // A wait dropped in the queue is said in its thread too.
        let weak = Arc::downgrade(self);
        self.lease.set_sink(Box::new(move |changes| {
            if let Some(runtime) = weak.upgrade() {
                runtime.say_changes(changes);
            }
        }));
    }

    /// Whether a daemon may start now: computer use is on and the hub
    /// speaks it. Said to the supervisor before anything is stopped.
    fn sync_allowed(&self) {
        self.supervisor.set_allowed(self.hub_speaks.load(Ordering::Acquire) && self.settings().enabled);
    }

    /// The node's threads a screen has open now, as the hub says them.
    pub fn set_watched(&self, threads: impl IntoIterator<Item = ThreadId>) {
        let now: std::collections::HashSet<ThreadId> = threads.into_iter().collect();
        let newly = {
            let mut watched = locked(&self.watched);
            let newly = self.lease.holder().is_some_and(|holder| now.contains(&holder) && !watched.contains(&holder));
            *watched = now;
            newly
        };
        // A screen just opened the driving thread: it is shown the desktop.
        if newly {
            self.pip_wake.notify_one();
        }
    }

    /// Whether a screen has `thread` open now.
    pub fn watched(&self, thread: &ThreadId) -> bool {
        locked(&self.watched).contains(thread)
    }

    fn host(&self) -> Option<&Arc<dyn CuaHost>> {
        self.host.get()
    }

    pub fn settings(&self) -> ComputerUseSettings {
        *self.settings.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether harnesses on this node are given the `pill_cua` server: this
    /// machine's own desktop is offered, or another machine may be driven
    /// from here through the hub ([`remote`]).
    pub fn offered(&self) -> bool {
        self.local_offered() || self.remote_offered()
    }

    /// Whether this machine's own desktop is offered: the hub speaks
    /// computer use, it is on, and the driver is here.
    pub fn local_offered(&self) -> bool {
        self.hub_speaks.load(Ordering::Acquire) && self.settings().enabled && self.supervisor.available()
    }

    /// Whether another machine may be driven from here through the hub.
    pub fn remote_offered(&self) -> bool {
        self.hub_speaks.load(Ordering::Acquire) && self.remote.has_targets()
    }

    /// Whether `thread`'s calls run on this machine's own desktop, with no
    /// hop: it is offered here, and the thread may drive it.
    fn local_for(&self, thread: &ThreadId) -> bool {
        self.local_offered() && self.host().is_some_and(|host| host.desktop_refused(thread).is_none())
    }

    /// Whether `thread` has a turn running here, or drives this machine
    /// from elsewhere in a turn the hub said.
    fn turn_running(&self, thread: &ThreadId) -> bool {
        self.remote.turn_mark(thread).is_some() || self.host().is_some_and(|host| host.turn_running(thread))
    }

    /// Which turn `thread` runs now: the hub's mark for one driving from
    /// elsewhere, else its turn here.
    fn turn_mark(&self, thread: &ThreadId) -> Option<i64> {
        self.remote.turn_mark(thread).or_else(|| self.host().and_then(|host| host.turn_mark(thread)))
    }

    // --- remote computer use ----------------------------------------------

    /// The machines this node's threads may drive from here, as the hub
    /// says them: harnesses are told their tools changed.
    pub fn set_remote_targets(&self, targets: pill_proto::remote_cua::CuaTargets) {
        if self.remote.set_targets(targets) {
            let _ = self.changed.send(());
        }
    }

    /// The hub's answer to a remote call of this node's.
    pub fn remote_answered(&self, reply: pill_proto::remote_cua::CuaRpcReply) {
        self.remote.answered(reply);
    }

    /// The hub no longer waits for a call this machine runs for another
    /// place: it stops.
    pub fn remote_cancelled(&self, req_id: &str) {
        self.remote.cancel(req_id);
    }

    /// A thread that drove this machine from elsewhere ended its turn: it
    /// lets go of the desktop, or its place in the queue.
    pub fn remote_turn_ended(&self, thread: &ThreadId) {
        if self.remote.turn_mark(thread).is_some() {
            // Said to the hub while it still counts as driving.
            self.turn_ended(thread);
            self.remote.end(thread);
        }
        // What is said of it from now on is its own place's, never the hub's.
        self.remote.forget(thread);
    }

    /// A call of another place's thread, which the hub checked and marked
    /// with that thread's turn: run here as this machine's own threads'
    /// calls are, and answered to the hub. Cancelled by the hub, it stops.
    pub fn take_remote(self: &Arc<Self>, req: pill_proto::remote_cua::CuaRpcReq) {
        let (go, start) = tokio::sync::oneshot::channel::<()>();
        let runtime = self.clone();
        let req_id = req.req_id.clone();
        let task = tokio::spawn(async move {
            let _ = start.await;
            let id = req.req_id.clone();
            let reply = runtime.serve_remote(req).await.bounded();
            runtime.remote.untrack(&id);
            if let Some(host) = runtime.host() {
                host.send_frame(pill_proto::wire::NodeFrame::CuaRpcReply(reply));
            }
        });
        self.remote.track(req_id, task.abort_handle());
        let _ = go.send(());
    }

    async fn serve_remote(self: &Arc<Self>, req: pill_proto::remote_cua::CuaRpcReq) -> pill_proto::remote_cua::CuaRpcReply {
        use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReply};
        let settings = self.settings();
        if !settings.enabled && !settings.remote_enabled {
            // An ask would turn it on, never on for other places too: the
            // member's two switches, as the hub says it (`target_refusal`).
            return CuaRpcReply::failed(
                req.req_id,
                format!(
                    "Computer use is off on {}, and it doesn't take computer use from other places: turn on computer use and \u{201c}Allow from other places\u{201d} in Places \u{2192} Computer use.",
                    self.machine_for(true).words()
                ),
            );
        }
        if !settings.enabled || !self.hub_speaks.load(Ordering::Acquire) {
            let away = self.machine_for(true);
            return CuaRpcReply::failed(req.req_id, format!("Computer use is turned off on {}. {}", away.words(), ask_guidance(&[], &away)));
        }
        if !settings.remote_enabled {
            return CuaRpcReply::failed(req.req_id, "That machine doesn't take computer use from other places.");
        }
        if !self.supervisor.available() {
            let away = self.machine_for(true);
            return CuaRpcReply::failed(req.req_id, format!("Computer use isn't available on {}: its driver wasn't found. {}", away.words(), ask_guidance(&[], &away)));
        }
        match req.op {
            CuaRpcOp::ListTools => match self.list_tools().await {
                Ok(tools) => CuaRpcReply::done(req.req_id, json!({ "tools": tools })),
                Err(why) => CuaRpcReply::failed(req.req_id, format!("the machine's tools could not be listed: {why}")),
            },
            CuaRpcOp::Call { name, arguments } => {
                let Some(mark) = req.turn_mark else {
                    return CuaRpcReply::failed(req.req_id, "this thread's turn has ended: it can call nothing until its next turn");
                };
                // A new turn of the thread's: what was stopped before holds
                // no more (`stopped_this_turn`).
                self.remote.begin(&req.thread, mark);
                let result = self.run_call(&req.thread, json!({ "name": name, "arguments": arguments }), true).await;
                CuaRpcReply::done(req.req_id, result)
            }
        }
    }

    /// The tools listed to `thread`'s harness: this machine's driver's, or
    /// one it may drive from here, each able to name the machine to drive
    /// when any other may be.
    async fn listed_tools(&self, thread: &ThreadId) -> Result<Vec<Value>, String> {
        let tools = if self.local_for(thread) {
            self.list_tools().await?
        } else if self.remote_offered() {
            let Some(host) = self.host().cloned() else { return Ok(Vec::new()) };
            // None of them its to use: the hub is not asked either.
            if host.remote_desktop_refused(thread).is_some() {
                return Ok(Vec::new());
            }
            match self.remote.cached_tools() {
                Some(tools) => tools,
                None => {
                    // Any machine the hub finds this thread may reach lists
                    // them: they all run the same driver.
                    let listed = self.remote.rpc(host.as_ref(), thread, None, pill_proto::remote_cua::CuaRpcOp::ListTools, LIST_WAIT + Duration::from_secs(10)).await?;
                    let tools: Vec<Value> = listed["tools"].as_array().cloned().unwrap_or_default().into_iter().filter(|tool| !tool["name"].as_str().is_some_and(withheld)).collect();
                    self.remote.keep_tools(&tools);
                    tools
                }
            }
        } else {
            Vec::new()
        };
        Ok(if self.remote_offered() { remote::with_machine_arg(tools) } else { tools })
    }

    /// One call of `thread`'s agent: on this machine's own desktop, with no
    /// hop, when it may and names no other machine; else through the hub on
    /// the machine named, or the one it may drive from here.
    async fn route_call(self: &Arc<Self>, thread: &ThreadId, mut params: Value) -> Value {
        let machine = match remote::take_machine(&mut params) {
            Ok(machine) => machine,
            Err(why) => return tool_error(why),
        };
        // Off here, or no driver, for a thread that may drive this desktop:
        // with no other machine to go to (or this one named), it is refused
        // here, with the ask to raise and its step, not by the hub.
        let off_here = (!self.settings().enabled || !self.supervisor.available()) && self.host().is_some_and(|host| host.desktop_refused(thread).is_none());
        let here = match &machine {
            None => self.local_for(thread) || !self.remote.told() || (off_here && !self.remote.has_targets()),
            // A machine named runs here only when it is this one by name and
            // no machine the hub said shares that name; never by default.
            Some(asked) => (self.local_for(thread) || off_here) && self.remote.is_this(asked) && !self.remote.names_another(asked),
        };
        if here {
            return self.call(thread, params).await;
        }
        if machine.is_some() && !self.remote.told() {
            return tool_error("No other machine can be reached from here: this place's hub takes no computer use from one place to another.");
        }
        let Some(host) = self.host().cloned() else { return tool_error("the node is not ready") };
        // Refused here, whatever the hub would say of it.
        if let Some(why) = host.remote_desktop_refused(thread) {
            return tool_error(why);
        }
        if host.stopping(thread) {
            return tool_error(crate::tools::CANCELLED_BY_STOP);
        }
        let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        if withheld(&name) {
            return tool_error(format!("{} isn't offered here: it installs or checks for software, which the person does, not a thread.", name.trim()));
        }
        let arguments = params.get("arguments").filter(|args| !args.is_null()).cloned().unwrap_or_else(|| json!({}));
        let op = pill_proto::remote_cua::CuaRpcOp::Call { name, arguments };
        match self.remote.rpc(host.as_ref(), thread, machine, op, CALL_WAIT + Duration::from_secs(20)).await {
            Ok(result) => result,
            Err(why) => tool_error(why),
        }
    }

    /// Whether the hub of the present connection speaks computer use.
    pub async fn set_hub_speaks(&self, speaks: bool) {
        let was = self.hub_speaks.swap(speaks, Ordering::AcqRel);
        self.sync_allowed();
        // A new connection: the hub says again what is watched, and which
        // machines may be driven from here; calls waited on through the
        // last one fail, and threads that drove this machine from
        // elsewhere let go (the hub forgot them with the last connection).
        locked(&self.watched).clear();
        let had_remote = self.remote.reset();
        for thread in self.remote.take_turns() {
            self.turn_ended(&thread);
        }
        if had_remote {
            let _ = self.changed.send(());
        }
        if was != speaks {
            let _ = self.changed.send(());
            if !speaks {
                self.let_everyone_go().await;
            }
        }
        if speaks {
            // Said again on every connection: the hub may have lost it.
            *locked(&self.last_status) = None;
            self.publish();
        }
    }

    /// The member's settings as the node kept them, at its start: before
    /// [`Self::run`] and before any hub or thread speaks to it. No driver is
    /// up to stop or restart, nobody holds the desktop and no hub is there to
    /// tell, so there is nothing more of [`Self::apply_settings`] to do, and
    /// a sandbox's first hub waits on none of it. In force when this returns:
    /// left to a task, it could undo newer ones the hub sends meanwhile, or
    /// let a call in that the member turned off.
    pub fn start_with(&self, settings: ComputerUseSettings) {
        *self.settings.write().unwrap_or_else(std::sync::PoisonError::into_inner) = settings;
        self.sync_allowed();
        self.supervisor.set_cursor_highlight(settings.cursor_highlight);
    }

    /// The member's settings, as the hub sent them.
    pub async fn apply_settings(&self, settings: ComputerUseSettings) {
        let old = {
            let mut now = self.settings.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *now, settings)
        };
        self.sync_allowed();
        self.supervisor.set_cursor_highlight(settings.cursor_highlight);
        if old.enabled != settings.enabled {
            tracing::info!(enabled = settings.enabled, "computer use was turned {}", if settings.enabled { "on" } else { "off" });
            let _ = self.changed.send(());
            if settings.enabled {
                // Turned on: a call refused once it is off again is a new
                // step, said at the bottom of its thread's list, never the
                // old one said again in its place.
                locked(&self.refused_steps).clear();
            } else {
                self.let_everyone_go().await;
            }
        }
        // Calls from other places turned off: the threads driving from
        // elsewhere let go now.
        if old.remote_enabled && !settings.remote_enabled {
            for thread in self.remote.take_turns() {
                self.bump_stop(&thread);
                let changes = self.lease.stop(&thread, now_ms());
                self.say_changes(changes);
            }
        }
        // The cursor setting is applied to each session at its next call,
        // and to the daemon by a restart, now or once the desktop is free.
        if old.cursor_highlight != settings.cursor_highlight {
            locked(&self.cursor_set).clear();
            self.restart_for_cursor().await;
        }
        // Live frames just turned on (or their rate changed): a watched
        // holder is shown the desktop at once, not at its next action.
        if settings.streams_pip() && (!old.streams_pip() || old.fps() != settings.fps()) {
            self.wake_watched_holder();
        }
        self.publish();
    }

    /// Wakes the live frames for the holder a screen has open, if any, and
    /// keeps them coming for a while as an action would.
    fn wake_watched_holder(&self) {
        let Some(holder) = self.lease.holder().filter(|holder| self.watched(holder)) else { return };
        locked(&self.pip).threads.entry(holder).or_default().active_until = Some(Instant::now() + PIP_ACTIVE);
        self.pip_wake.notify_one();
    }

    /// Nobody holds or waits for the desktop, no call runs, the daemon stops.
    async fn let_everyone_go(&self) {
        let changes = self.lease.clear();
        for change in &changes {
            self.bump_stop(&change.thread);
        }
        self.say_changes(changes);
        self.supervisor.stop().await;
    }

    /// How computer use stands now.
    pub fn status(&self) -> ComputerUseStatus {
        let report = self.supervisor.report();
        let config = self.supervisor.config();
        let context = ShapeContext {
            driver: None,
            driver_off: !(self.hub_speaks.load(Ordering::Acquire) && self.settings().enabled),
            attribution: report.attribution.as_deref(),
            bundle_identity: report.bundle_identity.as_deref(),
            host_bundle_id: config.host_bundle_id.as_deref(),
        };
        let permissions = self.permissions.report(&report.permissions, &context, DriverNow { started_at: self.supervisor.started_at() });
        ComputerUseStatus {
            available: self.supervisor.available(),
            running: self.supervisor.running(),
            binary: self.supervisor.config().binary.as_ref().map(|path| path.display().to_string()),
            driver_version: report.driver_version,
            bundle_identity: report.bundle_identity,
            host_bundle_id: self.supervisor.config().host_bundle_id.clone(),
            attribution: report.attribution,
            host_app_name: self.host_app_name.get_or_init(|| self.permissions.host_app_name()).clone(),
            generation: self.supervisor.generation(),
            last_error: self.supervisor.last_error(),
            lease: self.lease.summary(),
            permissions,
            settings: self.settings(),
            takeover_supported: true,
        }
    }

    /// Looks at the OS permissions now, off the async threads, whether or
    /// not computer use is on or its driver runs. A change is told to the
    /// hub; with the driver running it is asked again too, so its own view
    /// is as fresh as the node's. A grant the idle driver started too early
    /// for restarts it.
    /// `asked`: the member asked for this look.
    pub async fn refresh_permissions(&self, asked: bool) {
        let changed = self.look(asked).await;
        if changed && self.supervisor.running() {
            self.supervisor.probe(false).await;
        }
        self.restart_if_waiting().await;
        self.publish();
    }

    /// One look at the OS permissions, taken in. Whether a row changed.
    ///
    /// Taken off Tokio and waited on at most [`LOOK_WAIT`]
    /// ([`crate::fs_probe`]): a probe macOS holds (its privacy prompt open,
    /// `tccd` not answering) never keeps `looking` held, so the next look,
    /// and every status the hub hears, still come. One held is said in the
    /// log and taken as no change; a look while it is held starts no
    /// second probe.
    async fn look(&self, asked: bool) -> bool {
        let _one = self.looking.lock().await;
        let probe = self.permissions.probe();
        match crate::fs_probe::probe_bounded_async(LOOK_KEY, LOOK_WAIT, move || probe.probe(asked)).await {
            Ok(facts) => self.permissions.observe(facts, now_ms()),
            Err(held) => {
                tracing::warn!(error = %held, "a look at the OS permissions did not answer in time: macOS may be holding it behind a privacy prompt");
                false
            }
        }
    }

    /// A look just before a driver starts, so a grant given since the last
    /// look is seen as from before the start and never said to wait for a
    /// restart the new driver does not need.
    async fn look_before_start(&self) {
        if !self.supervisor.running() && self.supervisor.available() {
            self.look(false).await;
        }
    }

    /// When the watch looks next: soon just after the member asked, before
    /// the first look, or while a new grant waits for the driver's restart;
    /// else seldom, a required permission still not granted too.
    fn next_look(&self) -> Duration {
        let asked_lately = locked(&self.asked_at).is_some_and(|at| at.elapsed() < PERMISSIONS_ASKED_FOR);
        look_pace(asked_lately, &self.status().permissions)
    }

    fn mark_asked(&self) {
        *locked(&self.asked_at) = Some(Instant::now());
    }

    /// A required grant waits for the driver to start again
    /// (`restart_required`), and no thread holds or waits for the desktop:
    /// the driver is restarted now, once for its generation, so the grant
    /// applies with nothing for the person to press. While a thread holds
    /// it, the grant waits, and the screens say "Restart required".
    async fn restart_if_waiting(&self) {
        if !self.status().permissions.restart_required() {
            return;
        }
        // No call is on the driver, and none can reach it until the restart
        // is done; else it waits for a later look.
        let Ok(_gate) = self.driver_gate.try_write() else { return };
        let summary = self.lease.summary();
        if summary.holder.is_some() || summary.queue_depth() > 0 {
            return;
        }
        let generation = self.supervisor.generation();
        if generation == 0 || self.auto_restarted.swap(generation, Ordering::AcqRel) == generation {
            return;
        }
        tracing::info!(generation, "an OS permission was granted while the computer-use driver ran idle: it is restarted to apply it");
        if let Err(why) = self.restart_driver().await {
            tracing::warn!("the computer-use driver could not be restarted for a new grant: {why}");
        }
    }

    /// The driver draws the agent's cursor, or draws none, as it was started
    /// ([`CuaSupervisor::cursor_waits`]): with no thread holding or waiting
    /// for the desktop it is restarted now to follow the setting; else once
    /// the hold ends (the sweep), or before the next one's first call.
    async fn restart_for_cursor(&self) {
        if !self.supervisor.cursor_waits() {
            return;
        }
        let Ok(_gate) = self.driver_gate.try_write() else { return };
        let summary = self.lease.summary();
        if summary.holder.is_some() || summary.queue_depth() > 0 {
            return;
        }
        if let Err(why) = self.restart_driver().await {
            tracing::warn!("the computer-use driver could not be restarted for the cursor setting: {why}");
        }
    }

    /// Ends the driver's generation and starts the next.
    async fn restart_driver(&self) -> Result<u64, String> {
        *locked(&self.tools) = None;
        self.look(false).await;
        let generation = self.supervisor.restart().await?;
        self.abandoned_generation.store(0, Ordering::Release);
        tracing::info!(generation, "the computer-use driver was restarted");
        self.supervisor.probe(false).await;
        let _ = self.changed.send(());
        Ok(generation)
    }

    /// One permission's row as this node reports it, when it has the press
    /// asked of it (`open`: its settings pane; else the system's question).
    fn pressable(&self, permission: &str, open: bool) -> Result<(), String> {
        let status = self.status();
        let item = status.permissions.get(permission).ok_or_else(|| format!("this machine has no `{permission}` permission"))?;
        match (open, item.can_open_settings, item.can_request) {
            (true, true, _) | (false, _, true) => Ok(()),
            (true, false, _) => Err(format!("this machine has no settings pane for `{permission}`")),
            (false, _, false) => Err(format!("this machine has no question to ask for `{permission}` now")),
        }
    }

    /// Says the status to the hub, when it changed and the hub takes it.
    pub fn publish(&self) {
        if !self.hub_speaks.load(Ordering::Acquire) {
            return;
        }
        let status = self.status();
        {
            let mut last = locked(&self.last_status);
            // Only news: a look that found nothing new is not told, whenever
            // it was.
            if last.as_ref().is_some_and(|last| last.same_but_when(&status)) {
                return;
            }
            *last = Some(status.clone());
        }
        if let Some(host) = self.host() {
            host.status(status);
        }
    }

    fn stop_signal(&self, thread: &ThreadId) -> watch::Receiver<u64> {
        locked(&self.stops).entry(thread.clone()).or_insert_with(|| watch::channel(0).0).subscribe()
    }

    /// The member stopped `thread`'s computer use: for the rest of its turn.
    fn stop_for_turn(&self, thread: &ThreadId) {
        let mark = self.turn_mark(thread);
        locked(&self.stopped_turns).insert(thread.clone(), mark);
        self.bump_stop(thread);
    }

    /// Whether the member stopped `thread`'s computer use in the turn it
    /// runs now (`mark`). A stop of an earlier turn is forgotten.
    fn stopped_this_turn(&self, thread: &ThreadId, mark: Option<i64>) -> bool {
        let mut stopped = locked(&self.stopped_turns);
        match stopped.get(thread) {
            Some(at) if *at == mark => true,
            Some(_) => {
                stopped.remove(thread);
                false
            }
            None => false,
        }
    }

    /// A thread let go of the desktop: what was kept for it goes (its live
    /// frames' label, app and window, its stop signal, which ends any call of its
    /// still under way), and its connection to the driver and its sessions
    /// there are ended ([`Self::end_sessions`]).
    fn forget_thread(&self, thread: &ThreadId) {
        self.forget_takeover(thread);
        locked(&self.pip).threads.remove(thread);
        locked(&self.stops).remove(thread);
        // Its next hold takes new sessions; only this hold's are ended, so
        // the end never reaches a session it took again meanwhile.
        // Said before its sessions are: whoever takes those knows the hold.
        if let Some(hold) = locked(&self.holds).remove(thread) {
            locked(&self.retired).push((thread.clone(), hold));
        }
        let sessions = locked(&self.sessions).remove(thread).unwrap_or_default();
        locked(&self.to_end).extend(sessions);
        self.tidy.notify_one();
    }

    /// Ends what threads that let go kept in the driver: their sessions, then
    /// the connection their calls went on. The driver takes a session's end
    /// only from the connection it is of; one already replaced ended its own.
    async fn end_sessions(&self) {
        let ending = std::mem::take(&mut *locked(&self.to_end));
        let retired = std::mem::take(&mut *locked(&self.retired));
        if !ending.is_empty()
            && let Some((generation, client)) = self.supervisor.agent_serving(&retired).await
        {
            for (of, session) in ending.into_iter().filter(|(of, _)| *of == generation) {
                locked(&self.cursor_set).remove(&(of, session.clone()));
                if let Err(err) = client.request("tools/call", json!({ "name": "end_session", "arguments": { "session": session } }), FRAME_WAIT).await {
                    tracing::debug!(error = %err, "a thread's driver session could not be ended");
                }
            }
        }
        if !retired.is_empty() {
            self.supervisor.retire_agent(&retired).await;
            self.publish();
        }
    }

    /// `thread`'s present hold of the desktop, numbered at its first call.
    /// None when it holds it no longer: read under the lock a hold's end
    /// takes after it let go, so a later holder's number is always higher.
    fn hold_of(&self, thread: &ThreadId) -> Option<u64> {
        let mut holds = locked(&self.holds);
        if !self.lease.holds(thread) {
            return None;
        }
        Some(*holds.entry(thread.clone()).or_insert_with(|| self.next_hold.fetch_add(1, Ordering::Relaxed)))
    }

    fn bump_stop(&self, thread: &ThreadId) {
        if let Some(stop) = locked(&self.stops).get(thread) {
            stop.send_modify(|epoch| *epoch += 1);
        }
    }

    /// Says each change of a hold in its own thread's list, and nowhere else;
    /// a thread that let go is forgotten.
    fn say_changes(&self, changes: Vec<LeaseChange>) {
        let any = !changes.is_empty();
        for change in changes {
            let gone = matches!(change.state, CuaLeaseState::Released | CuaLeaseState::StoppedByUser);
            let thread = change.thread.clone();
            self.say_lease(change);
            if gone {
                self.forget_thread(&thread);
            }
        }
        if any {
            self.publish();
        }
    }

    fn say_lease(&self, change: LeaseChange) {
        if !self.hub_speaks.load(Ordering::Acquire) {
            return;
        }
        let Some(host) = self.host() else { return };
        let remote = self.remote.hosts(&change.thread);
        let key = {
            let mut keys = locked(&self.lease_keys);
            // Another place's thread is given keys no list of its own uses.
            let key = keys
                .entry(change.thread.clone())
                .or_insert_with(|| if remote { format!("cua_lease:r{}", uuid::Uuid::new_v4().simple()) } else { format!("cua_lease:{}", self.ids.fetch_add(1, Ordering::Relaxed)) })
                .clone();
            if !matches!(change.state, CuaLeaseState::Active | CuaLeaseState::Queued { .. }) {
                keys.remove(&change.thread);
            }
            key
        };
        let lease = CuaLeaseEvent { thread_id: change.thread.clone(), state: change.state, at: now_ms(), node: None, machine: None };
        self.say_entry(host.as_ref(), &change.thread, &key, false, EntryBody::CuaLease { lease });
    }

    fn say_action(&self, action: &CuaActionEvent) {
        if !self.hub_speaks.load(Ordering::Acquire) {
            return;
        }
        if let Some(host) = self.host() {
            let open = action.status == CuaActionStatus::Running;
            self.say_entry(host.as_ref(), &action.thread_id, &format!("cua_action:{}", action.action_id), open, EntryBody::CuaAction { action: action.clone() });
        }
    }

    /// An entry of `thread`'s list: into this node's own, or, for a thread
    /// that drives this machine from elsewhere, to the hub, which passes it
    /// to the place that runs it.
    fn say_entry(&self, host: &dyn CuaHost, thread: &ThreadId, key: &str, open: bool, entry: EntryBody) {
        // A thread with a turn running here is this node's own, whatever it
        // did on this machine from elsewhere before.
        if self.remote.hosts(thread) && !host.turn_running(thread) {
            let frame = pill_proto::remote_cua::CuaEntryFrame { thread: thread.clone(), key: key.to_owned(), open, entry };
            host.send_frame(pill_proto::wire::NodeFrame::CuaEntry(frame));
        } else {
            host.entry(thread, key, open, entry);
        }
    }

    /// A thread's turn ended (done, failed or stopped): it lets go of the
    /// desktop, or its place in the queue.
    pub fn turn_ended(&self, thread: &ThreadId) {
        self.bump_stop(thread);
        let changes = self.lease.release(thread, now_ms());
        self.say_changes(changes);
        locked(&self.stops).remove(thread);
        locked(&self.stopped_turns).remove(thread);
        locked(&self.refused_steps).remove(thread);
    }

    /// The member's stop, release, restart, fresh look, or press on a
    /// permission.
    pub async fn control(self: &Arc<Self>, control: CuaControl) -> Result<(), String> {
        match control {
            CuaControl::Restart => {
                self.restart_driver().await?;
            }
            CuaControl::StopThread { thread } => {
                self.stop_for_turn(&thread);
                let changes = self.lease.stop(&thread, now_ms());
                self.say_changes(changes);
            }
            CuaControl::ReleaseLease => {
                let (holder, changes) = self.lease.release_holder(now_ms());
                if let Some(holder) = holder {
                    self.stop_for_turn(&holder);
                }
                self.say_changes(changes);
            }
            CuaControl::Takeover { thread, controller } => self.take_over(&thread, controller)?,
            CuaControl::FocusTarget { thread } => self.focus_target(&thread).await?,
            CuaControl::Refresh => {
                self.mark_asked();
                // Never starts the driver: the node's own look is enough.
                if self.supervisor.running() {
                    self.supervisor.probe(false).await;
                }
                self.refresh_permissions(true).await;
            }
            CuaControl::OpenPermissionSettings { permission } => {
                self.pressable(&permission, true)?;
                self.mark_asked();
                let probe = self.permissions.probe();
                tokio::task::spawn_blocking(move || probe.open_settings(&permission)).await.map_err(|err| err.to_string())??;
            }
            CuaControl::RequestPermission { permission } => {
                self.pressable(&permission, false)?;
                self.mark_asked();
                // The same question already waits for the person: it is
                // asked once, and this press waits on that answer alone.
                if !locked(&self.requesting).insert(permission.clone()) {
                    return Ok(());
                }
                let probe = self.permissions.probe();
                let runtime = self.clone();
                // The question may wait for the person (macOS Automation,
                // the Wayland portal): answered as asked after a moment,
                // and looked at again once they answer.
                let asking = tokio::spawn(async move {
                    let asked_for = permission.clone();
                    let asked = tokio::task::spawn_blocking(move || probe.request(&asked_for)).await.map_err(|err| err.to_string()).and_then(|asked| asked);
                    let result = match asked {
                        Ok(Asked::Done) => Ok(()),
                        Ok(Asked::ByDriver) => runtime.supervisor.prompt_permissions().await.map(|_| ()),
                        Err(why) => Err(why),
                    };
                    locked(&runtime.requesting).remove(&permission);
                    if let Err(why) = &result {
                        tracing::warn!(permission = %permission, "computer use: the system's question could not be asked: {why}");
                    }
                    runtime.refresh_permissions(false).await;
                    result
                });
                if let Ok(answered) = tokio::time::timeout(REQUEST_WAIT, asking).await {
                    answered.map_err(|err| err.to_string())??;
                }
            }
        }
        self.publish();
        Ok(())
    }

    /// Stops the daemon, leaving every lease as it is: the next call
    /// starts it again. `why` is said in the log.
    pub async fn stop_driver(&self, why: &str) {
        if self.supervisor.running() {
            tracing::info!(why, "the computer-use driver is stopped");
        }
        self.supervisor.stop().await;
        self.abandoned_generation.store(0, Ordering::Release);
    }

    /// The driver's gate taken whole, to reset generation `generation`:
    /// none while another call is on the driver, or once that generation is
    /// gone. The caller lets go of its own hold of the gate first.
    fn claim_reset(&self, generation: u64) -> Option<tokio::sync::RwLockWriteGuard<'_, ()>> {
        self.driver_gate.try_write().ok().filter(|_| self.supervisor.generation() == generation)
    }

    /// [`Self::claim_reset`], while the call given up on in `generation` is
    /// not known to be over: read with the gate held, for a call that ended
    /// well meanwhile says it is.
    fn claim_abandoned(&self, generation: u64) -> Option<tokio::sync::RwLockWriteGuard<'_, ()>> {
        self.claim_reset(generation).filter(|_| self.abandoned_generation.load(Ordering::Acquire) == generation)
    }

    /// Stops a driver left stuck in a call nobody waits for: the next call
    /// starts a new one.
    async fn reset_driver(&self, gate: tokio::sync::RwLockWriteGuard<'_, ()>, why: &str) {
        self.stop_driver(why).await;
        drop(gate);
        self.publish();
    }

    /// Stops the daemon as the node stops.
    pub async fn shutdown(&self) {
        let changes = self.lease.clear();
        self.say_changes(changes);
        self.supervisor.stop().await;
    }

    /// The sweeper, the live frames and the watch on the OS permissions,
    /// for as long as the node runs.
    pub fn run(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            // The first look at once, as the node starts: the hub hears of
            // the permissions whether or not computer use is on.
            loop {
                let next = {
                    let Some(runtime) = weak.upgrade() else { break };
                    runtime.refresh_permissions(false).await;
                    runtime.next_look()
                };
                tokio::time::sleep(next).await;
            }
        });
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(SWEEP);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let Some(runtime) = weak.upgrade() else { break };
                runtime.sweep();
                runtime.end_sessions().await;
                runtime.restart_for_cursor().await;
            }
        });
        // A hold that ends lets go of the app, its capture and the browser
        // now, not at the next sweep.
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(runtime) = weak.upgrade() else { break };
                if tokio::time::timeout(SWEEP, runtime.tidy.notified()).await.is_ok() {
                    runtime.end_sessions().await;
                }
            }
        });
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(runtime) = weak.upgrade() else { break };
                runtime.pip_once().await;
            }
        });
    }

    /// Lets go of a holder whose turn is over, or that has been idle.
    pub fn sweep(&self) {
        let now = now_ms();
        self.expire_takeover();
        let mut changes = self.lease.expire_idle(now);
        if let (Some(holder), Some(_)) = (self.lease.holder(), self.host())
            && !self.turn_running(&holder)
        {
            self.bump_stop(&holder);
            changes.extend(self.lease.release(&holder, now));
        }
        self.say_changes(changes);
        // A stop held for a turn that has ended is forgotten.
        if self.host().is_some() {
            let marks: Vec<(ThreadId, Option<i64>)> = locked(&self.stopped_turns).keys().map(|thread| (thread.clone(), self.turn_mark(thread))).collect();
            let mut stopped = locked(&self.stopped_turns);
            for (thread, now) in marks {
                if stopped.get(&thread).is_some_and(|mark| *mark != now) {
                    stopped.remove(&thread);
                }
            }
        }
    }

    // --- live frames -----------------------------------------------------

    fn pip_interval(&self) -> Duration {
        Duration::from_millis(1000 / u64::from(self.settings().fps()))
    }

    /// Waits for the next frame to be due, and takes it.
    async fn pip_once(self: &Arc<Self>) {
        let human = self.lease.holder().is_some_and(|holder| self.lease.is_human(&holder));
        let interval = if human { self.takeover_interval() } else { self.pip_interval() };
        let now_wanted = tokio::select! {
            _ = self.pip_wake.notified() => true,
            _ = tokio::time::sleep(interval) => false,
        };
        if !(self.local_offered() && self.settings().streams_pip()) {
            return;
        }
        // Only the driving thread, and only while a screen has it open.
        let Some(holder) = self.lease.holder().filter(|holder| self.watched(holder)) else { return };
        let wait = {
            let pip = locked(&self.pip);
            // A person who drives sees what they do as it is done, and the
            // desktop all along.
            let human = self.lease.is_human(&holder);
            let active = human || pip.threads.get(&holder).and_then(|of| of.active_until).is_some_and(|until| Instant::now() < until);
            if !now_wanted && !active {
                return;
            }
            pip.last_frame.map(|last| interval.saturating_sub(last.elapsed())).filter(|wait| !wait.is_zero() && !(human && now_wanted))
        };
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        }
        self.take_frame(&holder).await;
    }

    /// The window of the app `holder`'s agent works in, where only its process
    /// `pid` is known: kept for the frames after this one. `human`: the session
    /// of the person who drives, where it is their app ([`takeover`]).
    async fn find_window(&self, observer: &mcp::McpClient, holder: &ThreadId, pid: u32, human: Option<&str>) -> Option<(u32, u32)> {
        let listed = observer.request("tools/call", json!({ "name": "list_windows", "arguments": { "pid": pid } }), OWNER_WAIT).await.ok()?;
        let (window, app) = actions::front_window(&listed, pid)?;
        if let Some(human) = human {
            return self.takeovers.found(human, pid, window, app);
        }
        let mut pip = locked(&self.pip);
        // Its agent went elsewhere meanwhile, or named the window itself.
        let of = pip.threads.get_mut(holder).filter(|of| of.works == Works::App(Some(pid)) && of.target.is_none())?;
        of.target = Some((pid, window));
        of.app = of.app.take().or(app);
        of.target
    }

    /// One live frame of the window `holder`'s agent works in, or none. A
    /// window that is gone is forgotten; where it was a browser's, the driver
    /// is asked once where the agent's is now: a browser started again by the
    /// last call has frames before the next one ends. `human`: the session of
    /// the person who drives, whose points are on it ([`takeover`]).
    async fn window_frame(self: &Arc<Self>, observer: &mcp::McpClient, holder: &ThreadId, (pid, window_id): (u32, u32), human: Option<&str>) -> Option<actions::Frame> {
        let mut arguments = json!({
            "pid": pid,
            "window_id": window_id,
            "include_accessibility_tree": false,
            "display_only": true,
            "screenshot_format": "jpeg",
            "max_image_dimension": PIP_MAX_EDGE,
        });
        actions_on(&mut arguments, human);
        let why = match observer.request("tools/call", json!({ "name": "get_window_state", "arguments": arguments }), FRAME_WAIT).await {
            Ok(result) if !result.get("isError").and_then(Value::as_bool).unwrap_or(false) => match actions::frame_of(&result) {
                Some(frame) => return Some(frame),
                None => text_of(&result).unwrap_or_default(),
            },
            // The refusal's code may be in its text or its structured part.
            Ok(result) => result.to_string().chars().take(600).collect(),
            Err(err) => err.to_string(),
        };
        tracing::debug!(why = %why, "no live frame of the window");
        if window_gone(&why) {
            if let Some(human) = human {
                self.takeovers.lost(human, (pid, window_id));
            }
            let hold = locked(&self.holds).get(holder).copied();
            let before = {
                let mut pip = locked(&self.pip);
                pip.threads.get_mut(holder).filter(|of| of.target == Some((pid, window_id))).and_then(|of| {
                    of.target = None;
                    // Its process may be gone with it: a browser of the
                    // driver's own is started again as another.
                    let browser = of.browser.is_some();
                    of.forget_driver();
                    browser.then(|| of.known())
                })
            };
            // During a call the driver refuses to say: a `browser` or
            // `computer` call asks at its own end. An `apps({})` that only
            // lists does not, and frames wait for the next one that does.
            if let (Some(hold), Some(before)) = (hold, before) {
                self.look_where(holder, hold, WhereLook { before, selects: false, window: None, or_nowhere: false, wakes: true });
            }
        }
        None
    }

    /// One live frame of the whole desktop. For a screen alone, as the
    /// window's: the agent's own points on the desktop stay those of its last
    /// look. `human`: as [`Self::window_frame`]'s.
    async fn desktop_frame(&self, observer: &mcp::McpClient, human: Option<&str>) -> Option<actions::Frame> {
        let mut arguments = json!({ "max_image_dimension": PIP_MAX_EDGE, "screenshot_format": "jpeg", "display_only": true });
        actions_on(&mut arguments, human);
        match observer.request("tools/call", json!({ "name": "get_desktop_state", "arguments": arguments }), FRAME_WAIT).await {
            Ok(result) => actions::frame_of(&result),
            Err(err) => {
                tracing::debug!(error = %err, "no live frame");
                None
            }
        }
    }

    /// One live frame, for `holder` alone, while it drives the desktop and
    /// a screen has it open: none is taken otherwise. The frame is the
    /// window its agent works in, where that is known. Without one, it is the
    /// whole desktop, but none at all while the agent works in an app or a
    /// browser ([`Works::App`]): the person's desktop is not where it is.
    /// While a person drives, it is of what they drive ([`takeover::Pin`]).
    pub async fn take_frame(self: &Arc<Self>, holder: &ThreadId) -> bool {
        if self.lease.holder().as_ref() != Some(holder) || !self.watched(holder) || !self.settings().streams_pip() {
            return false;
        }
        let Some(observer) = self.supervisor.observer().await else { return false };
        // The node asks the driver how it stands, or a permission's question
        // waits for the person: no frame this time.
        let Some(_one) = self.supervisor.try_observe() else { return false };
        let (human, pin) = self.takeovers.pinned(holder).unzip();
        let pin = pin.filter(takeover::Pin::known);
        let generation = self.supervisor.generation();
        let (target, works, agents_app) = {
            let mut pip = locked(&self.pip);
            pip.last_frame = Some(Instant::now());
            let agents = pip.threads.get(holder).map(|of| (of.target, of.works, of.app.clone())).unwrap_or_default();
            pin.as_ref().map_or(agents, |pin| (pin.target, pin.works, pin.app.clone()))
        };
        let target = match (target, works) {
            (None, Works::App(Some(pid))) => self.find_window(&observer, holder, pid, human.as_deref().filter(|_| pin.is_some())).await,
            (target, _) => target,
        };
        // The window the agent works in, as the OS draws it, even behind
        // the person's own windows; never the person's front desktop while
        // the agent works elsewhere. Only pixels for a screen: the agent's
        // snapshot and its element tokens are left as they are.
        let window_frame = match target {
            Some(window) => self.window_frame(&observer, holder, window, human.as_deref()).await,
            None => None,
        };
        let of_window = window_frame.is_some();
        let frame = match window_frame {
            Some(frame) => frame,
            // Nor does a person who drives a window go from it to the desktop.
            None if works != Works::Desktop || human.is_some() && target.is_some() => return false,
            None => match self.desktop_frame(&observer, human.as_deref()).await {
                Some(frame) => frame,
                None => return false,
            },
        };
        // The desktop changed hands meanwhile: never shown to another thread,
        // nor what the agent is at as what a person drives, or the other way.
        if self.lease.holder().as_ref() != Some(holder) || self.takeovers.session_of(holder) != human {
            return false;
        }
        let Some(host) = self.host() else { return false };
        // The last before it is sent: a person's points are never on a
        // picture they were not.
        if let Some(human) = &human {
            if pin.is_none() {
                self.takeovers.pin_late(human, target, works, agents_app);
            }
            if !self.takeovers.ground(human, generation, target.filter(|_| of_window), &frame) {
                return false;
            }
        }
        let pinned = self.takeovers.pinned(holder).map(|(_, pin)| pin).filter(|_| human.is_some());
        let (seq, label, app) = {
            let mut pip = locked(&self.pip);
            let of = pip.threads.entry(holder.clone()).or_default();
            // Its agent went elsewhere while this one was taken: never the
            // desktop once it is in an app, nor one window as another's.
            let still = human.is_some() || if of_window { of.target == target } else { of.works == Works::Desktop };
            if !still {
                return false;
            }
            of.seq += 1;
            let app = match pinned {
                // Named since by the agent, where it is at the same window.
                Some(pin) => pin.app.or_else(|| of.app.clone().filter(|_| of.target == pin.target)),
                None => of.app.clone(),
            };
            (of.seq, of.label.clone(), app)
        };
        host.pip(CuaPipFrameEvent {
            thread_id: holder.clone(),
            seq,
            timestamp_ms: now_ms(),
            mime_type: frame.mime_type,
            width: frame.width,
            height: frame.height,
            data_base64: frame.data_base64,
            active_app: app,
            last_action_label: label,
            cursor: None,
            target_kind: Some(if of_window { CuaTargetKind::Window } else { CuaTargetKind::Desktop }),
        });
        true
    }

    // --- the tool server ---------------------------------------------------

    /// What the kept list of tools is of: the driver's file, and which of its
    /// tools it was asked for (`packed`), so a list kept of its whole
    /// registry is never taken for the packed one.
    fn binary_key(&self) -> Option<String> {
        let binary = self.supervisor.config().binary.as_ref()?;
        let meta = std::fs::metadata(binary).ok()?;
        let modified = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map(|at| at.as_millis()).unwrap_or(0);
        Some(format!("{}|{}|{modified}|packed-v1", binary.display(), meta.len()))
    }

    /// The driver's tools, as it lists them.
    pub async fn list_tools(&self) -> Result<Vec<Value>, String> {
        if !self.local_offered() {
            return Ok(Vec::new());
        }
        let running = self.supervisor.running();
        if let Some((generation, tools)) = locked(&self.tools).clone()
            && (!running || generation == self.supervisor.generation())
        {
            return Ok(tools);
        }
        let key = self.binary_key();
        if !running {
            let kept = std::fs::read_to_string(&self.tools_file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
            if let Some(kept) = kept.filter(|kept| kept["binary"].as_str() == key.as_deref())
                && let Some(tools) = kept["tools"].as_array()
            {
                return Ok(tools.clone());
            }
        }
        self.look_before_start().await;
        let (generation, client) = self.supervisor.agent().await?;
        let tools = match Self::tools_of(&client).await {
            // The connection was ended with a hold meanwhile: the next one's.
            Err(McpError::Transport(_)) => {
                let (_, client) = self.supervisor.agent().await?;
                Self::tools_of(&client).await
            }
            listed => listed,
        }
        .map_err(|err| err.to_string())?;
        *locked(&self.tools) = Some((generation, tools.clone()));
        let _ = std::fs::write(&self.tools_file, json!({ "binary": key, "tools": tools }).to_string());
        self.supervisor.probe(false).await;
        self.publish();
        Ok(tools)
    }

    /// Every tool `client`'s driver lists, but the ones withheld.
    async fn tools_of(client: &mcp::McpClient) -> Result<Vec<Value>, McpError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = client.request("tools/list", params, LIST_WAIT).await?;
            tools.extend(page["tools"].as_array().into_iter().flatten().filter(|tool| !tool["name"].as_str().is_some_and(withheld)).cloned());
            cursor = page.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
            if cursor.is_none() {
                return Ok(tools);
            }
        }
    }

    /// One call of the driver's tool by `thread`'s agent. The result, or why
    /// not, as a tool's result.
    pub async fn call(self: &Arc<Self>, thread: &ThreadId, params: Value) -> Value {
        self.run_call(thread, params, false).await
    }

    /// One call of the driver's tool by `thread`'s agent: one of this
    /// node's threads, or (`remote`) another place's, which the hub checked
    /// and whose turn it marked. Both take the same lease, permissions and
    /// stop.
    async fn run_call(self: &Arc<Self>, thread: &ThreadId, params: Value, remote: bool) -> Value {
        let tool = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let arguments = params.get("arguments").filter(|args| !args.is_null()).cloned().unwrap_or_else(|| json!({}));
        let machine = self.machine_for(remote);
        // Another place's thread was checked by the hub, which refuses one
        // that may not drive a desktop. One of this node's that may not is
        // told why first: no setup here would change that.
        if !remote && let Some(why) = self.host().and_then(|host| host.desktop_refused(thread)) {
            return tool_error(why);
        }
        if self.off_now() {
            let (step, said) = off_refusal(&machine);
            self.say_refused(thread, &tool, &arguments, &step);
            return tool_error(said);
        }
        if remote && !self.settings().remote_enabled {
            return tool_error("That machine doesn't take computer use from other places.");
        }
        if !self.supervisor.available() {
            return tool_error(format!("Computer use isn't available on {}: its driver wasn't found. {}", machine.words(), ask_guidance(&[], &machine)));
        }
        if withheld(&tool) {
            return tool_error(format!("{} isn't offered here: it installs or checks for software, which the person does, not a thread.", tool.trim()));
        }
        let Some(host) = self.host().cloned() else { return tool_error("the node is not ready") };
        if !self.turn_running(thread) {
            return tool_error("this thread's turn has ended: it can call nothing until its next turn");
        }
        if !remote && host.stopping(thread) {
            return tool_error(crate::tools::CANCELLED_BY_STOP);
        }
        if self.stopped_this_turn(thread, self.turn_mark(thread)) {
            return tool_error("The person stopped this thread's computer use for this turn: don't try again until they ask.");
        }
        // A person drives it: only what looks goes on. No step of the agent's,
        // so none is said.
        if self.held_back(thread, &tool, &arguments) {
            return tool_error(takeover::refusal(&tool, &arguments));
        }
        // A parallel drag whose sessions can't be told apart is refused
        // before it waits for the desktop: the refusal is the same in every
        // hold, since each hold's sessions share one prefix.
        if tool.trim().eq_ignore_ascii_case("parallel_mouse_drag")
            && let Err(why) = rewrite_sessions(&tool, thread, 0, &mut arguments.clone())
        {
            return tool_error(why);
        }
        let stop = self.stop_signal(thread);
        // The desktop, once it is this thread's turn.
        let acquired = tokio::select! {
            acquired = self.lease.acquire(thread, now_ms(), |change| self.say_lease(change)) => Some(acquired),
            _ = stopped(stop.clone()) => None,
        };
        // Turned off while it waited (which lets every waiter go, and stops
        // them): refused as off, not as stopped or as no desktop.
        if !matches!(acquired, Some(Ok(_))) && self.off_now() {
            let (step, said) = off_refusal(&machine);
            self.say_refused(thread, &tool, &arguments, &step);
            return tool_error(said);
        }
        match acquired {
            None => return tool_error("The person stopped this thread's computer use."),
            Some(Err(why)) => return tool_error(format!("No desktop for this thread: {why}.")),
            Some(Ok(_)) => {}
        }
        self.publish();
        let kind = CuaActionKind::of_call(&tool, &arguments);
        let summary = actions::summary(&tool, kind, &arguments);
        // The thread's own driver sessions for this hold, whatever the agent
        // named (each drag's of a parallel drag too). A hold that ended
        // meanwhile has no number (0): its call is never sent.
        let hold = self.hold_of(thread).unwrap_or(0);
        let mut sent = arguments.clone();
        let sessions = match rewrite_sessions(&tool, thread, hold, &mut sent) {
            Ok(sessions) => sessions,
            // Not a step that failed, nor computer use off: the call itself
            // is malformed, which the agent fixes (checked before the lease
            // too, so this is only a guard).
            Err(why) => return tool_error(why),
        };
        let arguments = sent;

        let mut call = CallGuard {
            runtime: self,
            thread: thread.clone(),
            action: Some(CuaActionEvent {
                action_id: format!("cua_{}", uuid::Uuid::new_v4().simple()),
                thread_id: thread.clone(),
                tool: tool.clone(),
                kind,
                summary: summary.clone(),
                app_name: actions::app_of(&arguments).or_else(|| self.selected_for(thread, &tool)),
                status: CuaActionStatus::Running,
                started_at: now_ms(),
                duration_ms: None,
                coords: actions::coords_of(&arguments),
                thumbnail_ref: None,
                error: None,
                error_kind: None,
                node: None,
                machine: None,
            }),
            began: Instant::now(),
        };
        // Whether the agent was in no app until this call.
        let mut entered = false;
        {
            let mut pip = locked(&self.pip);
            let of = pip.threads.entry(thread.clone()).or_default();
            of.active_until = Some(Instant::now() + PIP_ACTIVE);
            of.label = Some(summary);
            if tool.trim().eq_ignore_ascii_case("browser") {
                // Never a late call's of a hold that ended: numbers only grow.
                of.browser_hold = of.browser_hold.max(hold);
            }
            // The app a packed call asks for is named once the call was in it:
            // until then the frames are still the last one's.
            if !packed_tool(&tool)
                && let Some(app) = actions::app_of(&arguments)
            {
                of.app = Some(app);
            }
        }
        entered |= self.enters(thread, &tool, &arguments);
        if let Some(action) = &call.action {
            self.say_action(action);
        }
        let wait = self.call_waits.call_wait_for(&tool, &arguments);
        // What the last hold kept in the driver goes before this one's call.
        self.end_sessions().await;
        // Stopped, let go or turned off while it waited: never sent, not
        // even to be cancelled at once.
        let over = || stop.has_changed().unwrap_or(true) || !self.lease.holds(thread) || self.off_now();
        // Reset for this call, which is then sent once more.
        let mut again = false;
        // Until when a busy driver is asked again.
        let mut patience: Option<Instant> = None;
        let answer = loop {
            if hold == 0 {
                break Err(McpError::Transport("cancelled".into()));
            }
            // The node's own question on this connection ends first: the
            // driver would refuse this call meanwhile. Given the call's own
            // time, for a driver stuck in it would be stuck in the call too.
            tokio::select! {
                biased;
                _ = self.where_look.lock() => {}
                _ = stopped(stop.clone()) => break Err(McpError::Transport("cancelled".into())),
                _ = tokio::time::sleep(wait) => {
                    let gate = self.claim_reset(self.supervisor.generation());
                    let after = if gate.is_some() { RESET_SAID } else { "The driver wasn't reset: another call is still using it." };
                    let said = format!("{} wasn't run on {}: the driver gave no answer within {} seconds. {after} Check the screen, then try again.", tool.trim(), machine.words(), wait.as_secs().max(1));
                    self.never_entered(thread, entered);
                    call.end(CuaActionStatus::Failed, Some(said.clone()), Some(CuaErrorKind::Other));
                    drop(call);
                    if let Some(gate) = gate {
                        self.reset_driver(gate, "the driver never said where it has the agent").await;
                    }
                    return tool_error(said);
                }
            }
            // Known only now, when it was still being asked.
            if let Some(action) = call.action.as_mut().filter(|action| action.app_name.is_none()) {
                action.app_name = self.selected_for(thread, &tool);
            }
            entered |= self.enters(thread, &tool, &arguments);
            // A restart or a reset waits for this call, and this call for
            // one under way.
            let gate = self.driver_gate.read().await;
            self.look_before_start().await;
            let (generation, client) = match self.supervisor.agent_for(&(thread.clone(), hold)).await {
                // Another hold has the desktop by now.
                Ok(None) => break Err(McpError::Transport("cancelled".into())),
                Ok(Some((generation, client))) => {
                    locked(&self.sessions).entry(thread.clone()).or_default().extend(sessions.iter().map(|session| (generation, session.clone())));
                    for session in &sessions {
                        self.apply_cursor(generation, session, &client).await;
                    }
                    (generation, client)
                }
                Err(why) => {
                    self.never_entered(thread, entered);
                    // Turned off between the lease and the driver.
                    if self.off_now() {
                        let (step, said) = off_refusal(&machine);
                        call.end(CuaActionStatus::Failed, Some(step), Some(CuaErrorKind::Disabled));
                        self.publish();
                        return tool_error(said);
                    }
                    call.end(CuaActionStatus::Failed, Some(why.clone()), Some(CuaErrorKind::Unavailable));
                    self.publish();
                    return tool_error(format!(
                        "The computer-use driver on {} didn't start: {} Try once more; if it still doesn't start, it needs a restart. {}",
                        machine.words(),
                        sentence(&why),
                        ask_guidance(&[], &machine)
                    ));
                }
            };
            if over() {
                break Err(McpError::Transport("cancelled".into()));
            }
            // Taken over while it waited to be sent.
            if self.held_back(thread, &tool, &arguments) {
                self.never_entered(thread, entered);
                call.end(CuaActionStatus::Stopped, Some(takeover::HELD_BACK_STEP.into()), None);
                return tool_error(takeover::refusal(&tool, &arguments));
            }
            if let Some(of) = locked(&self.pip).threads.get_mut(thread) {
                if of.driver != generation {
                    of.forget_driver();
                }
                of.driver = 0;
            }
            let mut sent = Sent { abandoned: &self.abandoned_generation, generation, answered: false };
            let answer = client.request_until("tools/call", json!({ "name": tool, "arguments": arguments }), wait, stopped(stop.clone())).await;
            // One too long was never sent: the driver is at nothing.
            sent.answered = matches!(answer, Ok(_) | Err(McpError::Server { .. } | McpError::TooLong { .. }));
            if sent.answered
                && busy_refusal(&answer).is_none()
                && let Some(of) = locked(&self.pip).threads.get_mut(thread)
            {
                of.driver = generation;
            }
            drop(sent);
            // It takes calls: whatever was given up on is over. Said before
            // the gate is let go, so no reset misses it.
            if answer.as_ref().is_ok_and(|result| !result.get("isError").and_then(Value::as_bool).unwrap_or(false)) {
                let _ = self.abandoned_generation.compare_exchange(generation, 0, Ordering::AcqRel, Ordering::Acquire);
            }
            drop(gate);
            if let Some(busy) = busy_refusal(&answer) {
                // At another of this node's calls: the agent's to wait for.
                if busy == Busy::InProgress && self.driver_gate.try_write().is_err() {
                    break answer;
                }
                // None of it was run, so whatever it does it may be sent
                // again, until the driver had its time to be free.
                let until = *patience.get_or_insert_with(|| Instant::now() + self.call_waits.grace);
                if Instant::now() < until {
                    tokio::select! {
                        _ = tokio::time::sleep(self.call_waits.grace / BUSY_ASKS) => {}
                        _ = stopped(stop.clone()) => {}
                    }
                    continue;
                }
                // Still at a call given up on: nothing of this node's waits
                // for it, so the driver is reset. A call that only reads is
                // then sent once more; one that acts is the agent's to send
                // again, once it has looked.
                let Some(gate) = self.claim_abandoned(generation) else { break answer };
                let why = "clearing a wedged driver left busy by a cancelled call";
                if only_reads(&tool, &arguments) && !again {
                    self.reset_driver(gate, why).await;
                    again = true;
                    patience = None;
                    continue;
                }
                let said = format!("{} wasn't run on {}: the driver was still busy with an earlier call that was cancelled. {RESET_SAID} Check the screen, then try again.", tool.trim(), machine.words());
                self.never_entered(thread, entered);
                call.end(CuaActionStatus::Failed, Some(said.clone()), Some(CuaErrorKind::Other));
                drop(call);
                self.reset_driver(gate, why).await;
                return tool_error(said);
            }
            if let Err(McpError::Timeout { wait, .. }) = &answer
                && !self.off_now()
            {
                let gate = self.claim_reset(generation);
                let said = timed_out(&tool, &arguments, *wait, gate.is_some(), &machine);
                self.never_entered(thread, entered && gate.is_some());
                call.end(CuaActionStatus::Failed, Some(said.clone()), Some(CuaErrorKind::Other));
                drop(call);
                if let Some(gate) = gate {
                    self.reset_driver(gate, "a computer-use call timed out").await;
                }
                return tool_error(said);
            }
            break answer;
        };
        let reset = again && answer.is_ok();
        self.never_entered(thread, entered && answer.is_err());
        let result = match answer {
            Ok(result) => {
                // Where the agent works now: its live frames follow it.
                self.follow_selection(thread, hold, entered, &tool, &arguments, &result).await;
                if let Some(target) = actions::target_of(&tool, &arguments, &result) {
                    let target = match target {
                        actions::Target::Window { pid, window_id } => Some((pid, window_id)),
                        actions::Target::Desktop => None,
                    };
                    let app = actions::app_of_result(&result).or_else(|| actions::app_of(&arguments));
                    let mut pip = locked(&self.pip);
                    // Only while the hold lasts (read under the frames'
                    // lock, which the hold's end takes after it lets go): a
                    // reply landing as the hold ends never brings back the
                    // window forgotten with it for the thread's next hold.
                    if let Some(of) = pip.threads.get_mut(thread).filter(|_| self.lease.holds(thread)) {
                        // Another window, and nothing names its app: the
                        // head never names one app over another's picture.
                        if of.target != target && app.is_none() {
                            of.app = None;
                        }
                        of.target = target;
                        if target.is_none() {
                            of.works = Works::Desktop;
                        }
                        if app.is_some() {
                            of.app = app;
                        }
                    }
                }
                let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
                if failed {
                    // Read whole for a permission it names; kept cut.
                    let why = if packed_tool(&tool) { actions::packed_failure(&tool, &result) } else { text_of(&result) };
                    let kind = self.error_kind_of(why.as_deref());
                    let guidance = if kind == CuaErrorKind::MissingPermission { access_guidance(&self.status().permissions, why.as_deref().unwrap_or_default(), &machine) } else { None };
                    call.end(CuaActionStatus::Failed, why.as_deref().map(cut), Some(kind));
                    match guidance {
                        Some(guidance) => with_guidance(result, guidance),
                        None => result,
                    }
                } else {
                    call.end(CuaActionStatus::Completed, None, None);
                    result
                }
            }
            // Turned off mid-call: every holder is let go and stopped.
            Err(_) if self.off_now() => {
                let (step, said) = off_refusal(&machine);
                call.end(CuaActionStatus::Failed, Some(step), Some(CuaErrorKind::Disabled));
                tool_error(said)
            }
            Err(McpError::Transport(why)) if why == "cancelled" => {
                call.end(CuaActionStatus::Stopped, None, Some(CuaErrorKind::Stopped));
                tool_error("The person stopped this thread's computer use.")
            }
            // Refused here, before the driver hung up on it: nothing was run,
            // and nothing of the hold is lost.
            Err(err @ McpError::TooLong { .. }) => {
                let said = format!(
                    "{} wasn't run on {}: {err}. Nothing was sent, and the app or page you picked is still picked. Send it in smaller parts: split a long text or script over several calls, or put fewer actions or steps in each.",
                    tool.trim(),
                    machine.words()
                );
                call.end(CuaActionStatus::Failed, Some(said.clone()), Some(CuaErrorKind::Other));
                tool_error(said)
            }
            Err(err) => {
                let why = err.to_string();
                let kept = actions::kept_refusal(&tool, &why);
                let kind = if self.supervisor.running() { self.error_kind_of(Some(&kept)) } else { CuaErrorKind::Unavailable };
                call.end(CuaActionStatus::Failed, Some(kept), Some(kind));
                let guidance = match kind {
                    CuaErrorKind::MissingPermission => access_guidance(&self.status().permissions, &why, &machine),
                    CuaErrorKind::Unavailable => Some(format!(
                        "Computer use on {} stopped answering. Try once more; if it fails again, it needs a restart. {}",
                        machine.words(),
                        ask_guidance(&[], &machine)
                    )),
                    _ => None,
                };
                match guidance {
                    Some(guidance) => tool_error(format!("{} {guidance}", sentence(&why))),
                    None => tool_error(why),
                }
            }
        };
        drop(call);
        let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
        if !failed && tool.trim().eq_ignore_ascii_case("computer") && actions::stops(&arguments) {
            self.done_with_app(thread, hold);
        }
        // Reset on the way to this answer: what was lost with it is said.
        let result = if reset { with_guidance(result, RESET_SAID.to_owned()) } else { result };
        if CuaActionKind::acts_for_call(&tool, &arguments) {
            self.pip_wake.notify_one();
        }
        result
    }

    /// Whether a call of `thread`'s agent does more than look while a person
    /// drives its desktop.
    fn held_back(&self, thread: &ThreadId, tool: &str, arguments: &Value) -> bool {
        self.lease.is_human(thread) && takeover::waits(tool, arguments)
    }

    /// The agent let go of its app (`computer`'s `stop: true`): the desktop is
    /// the next thread's at once, not only once this one was idle. Kept where
    /// the hold has a browser session, which would end with it, or another
    /// call under way. The turn goes on, and may take the desktop again.
    fn done_with_app(&self, thread: &ThreadId, hold: u64) {
        let browses = locked(&self.pip).threads.get(thread).is_some_and(|of| of.browser_hold == hold);
        if !browses && self.hold_lasts(thread, hold) {
            self.say_changes(self.lease.release_if_idle(thread, now_ms()));
        }
    }

    /// The app `thread`'s `computer` calls work in, which they do not name.
    fn selected_for(&self, thread: &ThreadId, tool: &str) -> Option<String> {
        if !tool.trim().eq_ignore_ascii_case("computer") {
            return None;
        }
        locked(&self.pip).threads.get(thread)?.selected.as_ref()?.1.clone()
    }

    /// Whose window `window_id` is, and its app's name, asked of the driver on
    /// the node's own connection. None when it does not say in time.
    async fn owner_of(&self, window_id: u32) -> Option<(u32, Option<String>)> {
        let look = async {
            let observer = self.supervisor.observer().await?;
            let _one = self.supervisor.observe().await;
            let listed = observer.request("tools/call", json!({ "name": "list_windows", "arguments": {} }), OWNER_WAIT).await.ok()?;
            actions::window_owner(&listed, window_id)
        };
        tokio::time::timeout(OWNER_WAIT, look).await.ok().flatten()
    }

    /// Asks the driver where it has the agent of `thread`'s `hold`, with
    /// `apps({})`, which only reads, and takes the answer in once it comes
    /// ([`Self::landed`]). On that hold's own connection, the one that knows;
    /// never starting one. The call that led here waits for none of it.
    ///
    /// Never cancelled or given up on, however late: the driver ends the
    /// agent's browser session and selection with any call that is. The
    /// agent's next call waits for it instead (`where_look`, taken before this
    /// returns); the end of the hold, or of the driver, ends it.
    fn look_where(self: &Arc<Self>, thread: &ThreadId, hold: u64, look: WhereLook) {
        let turn = self.where_look.clone().try_lock_owned();
        let (lane, runtime, thread) = (self.where_look.clone(), Arc::downgrade(self), thread.clone());
        tokio::spawn(async move {
            // Another call's is under way, of calls sent side by side.
            let _turn = match turn {
                Ok(turn) => turn,
                Err(_) => lane.lock_owned().await,
            };
            let client = match runtime.upgrade() {
                Some(runtime) => runtime.supervisor.agent_serving(&[(thread.clone(), hold)]).await,
                None => None,
            };
            // Nothing of the runtime is kept while it is waited for.
            let Some((_, client)) = client else { return };
            let answer = client.request_to_end("tools/call", json!({ "name": "apps", "arguments": {} })).await;
            if let (Some(runtime), Some(found)) = (runtime.upgrade(), answer.ok().as_ref().and_then(actions::whereabouts)) {
                runtime.landed(&thread, hold, look, found);
            }
        });
    }

    /// Takes in where the driver said it has the agent.
    fn landed(&self, thread: &ThreadId, hold: u64, look: WhereLook, found: actions::Whereabouts) {
        {
            let mut pip = locked(&self.pip);
            let Some(of) = pip.threads.get_mut(thread).filter(|_| self.hold_lasts(thread, hold)) else { return };
            if look.before != of.known() {
                return;
            }
            match (look.selects, found.selected, found.browser) {
                (true, Some(at), _) => {
                    let app = at.app.or_else(|| of.app.take());
                    of.enter(Some(at.pid), look.window.or(at.window), app.clone());
                    of.selected = Some((at.pid, app));
                }
                (true, None, _) if look.or_nowhere => of.works = Works::Desktop,
                (false, selected, Some(at)) => {
                    // Forgotten with a window that went: the next `computer`
                    // step is listed with its app from the start.
                    if of.selected.is_none() {
                        of.selected = selected.map(|at| (at.pid, at.app));
                    }
                    of.enter(Some(at.pid), at.window, at.app);
                }
                _ => return,
            }
        }
        if look.wakes {
            self.pip_wake.notify_one();
        }
    }

    /// `thread`'s call is about to take it into an app: with no window known
    /// yet, there are no frames of the desktop from now on. Whether it was in
    /// none before.
    fn enters(&self, thread: &ThreadId, tool: &str, arguments: &Value) -> bool {
        if !(packed_tool(tool) && actions::enters_app(tool, arguments)) {
            return false;
        }
        let mut pip = locked(&self.pip);
        let of = pip.threads.get_mut(thread).filter(|of| of.works == Works::Desktop && of.target.is_none());
        of.map(|of| of.works = Works::App(None)).is_some()
    }

    /// The call that was to take `thread` into an app (`entered`) did not:
    /// it is in none, as before it.
    fn never_entered(&self, thread: &ThreadId, entered: bool) {
        let mut pip = locked(&self.pip);
        if let Some(of) = pip.threads.get_mut(thread).filter(|of| entered && of.known() == (Works::App(None), None, None)) {
            of.works = Works::Desktop;
        }
    }

    /// Whether `thread` still has the desktop by its `hold`.
    fn hold_lasts(&self, thread: &ThreadId, hold: u64) -> bool {
        self.lease.holds(thread) && locked(&self.holds).get(thread) == Some(&hold)
    }

    /// Takes in where a `browser` call of `thread`'s `hold` left the agent. Its
    /// result never says which window that is, so one in another browser than
    /// the call before is asked after ([`Self::look_where`]); one in the same
    /// keeps the window found, whether or not its steps went well. A window
    /// that is not found is unknown, never the one before.
    fn follow_browser(self: &Arc<Self>, thread: &ThreadId, hold: u64, entered: bool, arguments: &Value, failed: bool) {
        let named = actions::browser_named(arguments);
        // Named by its process, its app or a profile of the driver's own, it
        // is selected for `computer` too; one the driver chose is not.
        let selects = actions::selects_app("browser", arguments);
        let pid = actions::id_of(arguments, &["pid"]);
        let window = actions::id_of(arguments, &["window_id"]).filter(|_| !failed);
        let before = {
            let mut pip = locked(&self.pip);
            let Some(of) = pip.threads.get_mut(thread).filter(|_| self.hold_lasts(thread, hold)) else { return };
            let same = match &named {
                Some(_) if pid.is_some() && of.works == Works::App(pid) && of.selected.as_ref().map(|(pid, _)| *pid) == pid => true,
                Some(_) => of.browser == named,
                None => of.stays_in_browser(),
            };
            if !same {
                // A failed one may have got to its browser first, or not.
                if selects {
                    let pid = pid.filter(|_| !failed);
                    of.enter(pid, None, actions::app_of(arguments).filter(|_| !failed));
                    of.selected = pid.map(|pid| (pid, None));
                } else {
                    of.enter(None, None, None);
                }
                of.browser = (!failed).then(|| named.unwrap_or_default());
            }
            if let (Some(window), Works::App(Some(pid))) = (window, of.works) {
                of.target = Some((pid, window));
            }
            // By its process alone, its window is found as a frame is due.
            if of.target.is_some() || selects && !failed && pid.is_some() {
                return;
            }
            of.known()
        };
        let wakes = CuaActionKind::acts_for_call("browser", arguments);
        self.look_where(thread, hold, WhereLook { before, selects, window, or_nowhere: entered && failed, wakes });
    }

    /// Takes in what a packed call of `thread`'s `hold` says of where the
    /// agent works: `apps`, and a `browser` call that names its browser,
    /// select an app; `computer` names only the window it looks at. The two
    /// together are the window the live frames follow, never a window with
    /// another app's process: one whose app is not known for sure is asked
    /// after ([`Self::owner_of`], [`Self::look_where`]). `entered`: the agent
    /// was in no app before this call.
    async fn follow_selection(self: &Arc<Self>, thread: &ThreadId, hold: u64, entered: bool, tool: &str, arguments: &Value, result: &Value) {
        // Only while the hold lasts, as below for the other tools.
        let lasts = || self.hold_lasts(thread, hold);
        let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
        let tool = tool.trim().to_ascii_lowercase();
        if tool == "computer" && !actions::stops(arguments) {
            let Some(window_id) = actions::live_window(arguments, result) else { return };
            let (known, asked, target) = locked(&self.pip).threads.get(thread).map(|of| (of.selected.clone(), of.asked, of.target)).unwrap_or_default();
            let selected = match &known {
                // Another window than the one followed may be another process's:
                // a browser of the driver's own that was started again.
                Some((pid, Some(_))) if target.is_none_or(|at| at == (*pid, window_id)) => known.clone(),
                // Asked after already, and it has no name.
                Some((pid, None)) if asked == Some((*pid, window_id)) => known.clone(),
                _ => self.owner_of(window_id).await.or_else(|| known.clone()),
            };
            let mut pip = locked(&self.pip);
            let Some(of) = pip.threads.get_mut(thread).filter(|_| lasts()) else { return };
            // Another was selected while this one was asked after.
            if of.selected != known {
                return;
            }
            let (pid, app) = selected.clone().unzip();
            if of.works != Works::App(pid) {
                of.browser = None;
            }
            of.enter(pid, Some(window_id), app.flatten());
            of.asked = of.target.filter(|_| of.app.is_none());
            of.selected = selected;
            return;
        }
        if tool == "browser" {
            return self.follow_browser(thread, hold, entered, arguments, failed);
        }
        let mut pip = locked(&self.pip);
        let Some(of) = pip.threads.get_mut(thread).filter(|_| lasts()) else { return };
        match tool.as_str() {
            "apps" => match actions::selected_app(arguments, result) {
                Some((pid, app)) => {
                    let window = of.target.filter(|(at, _)| *at == pid).map(|(_, window)| window);
                    if of.works != Works::App(Some(pid)) {
                        of.browser = None;
                    }
                    of.enter(Some(pid), window, app.or_else(|| actions::app_of(arguments)));
                    of.selected = Some((pid, of.app.clone()));
                }
                // It may have selected the app and then failed to bring it
                // forward, or have started one with no process yet: asked.
                None if actions::selects_app(&tool, arguments) => {
                    if failed {
                        of.selected = None;
                    }
                    // Nor is the browser of the call before known to be the
                    // one selected still.
                    of.browser = None;
                    let look = WhereLook { before: of.known(), selects: true, window: None, or_nowhere: entered, wakes: true };
                    self.look_where(thread, hold, look);
                }
                None => {}
            },
            // It let go of the app: it works in none.
            "computer" if !failed => {
                of.enter(None, None, None);
                of.works = Works::Desktop;
                of.selected = None;
                of.browser = None;
            }
            _ => {}
        }
    }

    /// Whether computer use is off here: turned off, or a hub that does not
    /// speak it.
    fn off_now(&self) -> bool {
        !self.settings().enabled || !self.hub_speaks.load(Ordering::Acquire)
    }

    /// The machine a call's refusals are about: this one, as the hub says
    /// it is known, for a call from another place.
    fn machine_for(&self, remote: bool) -> Machine {
        if remote { Machine::Away(self.remote.targets().and_then(|targets| targets.this)) } else { Machine::Here }
    }

    /// A call refused before it reached the desktop because computer use is
    /// off (`error`), said in the thread's list as a failed `disabled` step,
    /// so its screen can offer to turn it on in place. One step a turn: a
    /// call refused again is said again in its place. Only for a thread
    /// whose turn runs (one that may not drive this desktop was refused
    /// before).
    fn say_refused(&self, thread: &ThreadId, tool: &str, arguments: &Value, error: &str) {
        if self.host().is_none() || !self.turn_running(thread) {
            return;
        }
        let mark = self.turn_mark(thread);
        let action_id = {
            let mut said = locked(&self.refused_steps);
            let step = said.entry(thread.clone()).or_insert_with(|| (mark, String::new()));
            if step.0 != mark || step.1.is_empty() {
                *step = (mark, format!("cua_{}", uuid::Uuid::new_v4().simple()));
            }
            step.1.clone()
        };
        let action_kind = CuaActionKind::of_call(tool, arguments);
        self.say_action(&CuaActionEvent {
            action_id,
            thread_id: thread.clone(),
            tool: tool.to_owned(),
            kind: action_kind,
            summary: actions::summary(tool, action_kind, arguments),
            app_name: actions::app_of(arguments),
            status: CuaActionStatus::Failed,
            started_at: now_ms(),
            duration_ms: Some(0),
            coords: actions::coords_of(arguments),
            thumbnail_ref: None,
            error: Some(error.to_owned()),
            error_kind: Some(CuaErrorKind::Disabled),
            node: None,
            machine: None,
        });
    }

    /// Why a step failed, as a screen reads it: access is missing (the
    /// driver said so, or a required permission is not granted or waits
    /// for a restart), or something else.
    fn error_kind_of(&self, why: Option<&str>) -> CuaErrorKind {
        let permissions = self.status().permissions;
        let lacking = permissions.checked_at.is_some() && !permissions.all_required_granted();
        if about_access(why.unwrap_or_default()) || lacking { CuaErrorKind::MissingPermission } else { CuaErrorKind::Other }
    }

    /// The cursor setting, on a session's first call in a daemon's
    /// generation: a new daemon (a restart, a first start) comes up with
    /// the driver's default, which is to show it. One the driver didn't take
    /// (it was busy, say) is forgotten, so the next ask or call sets it.
    async fn apply_cursor(&self, generation: u64, session: &str, client: &mcp::McpClient) {
        {
            let mut set = locked(&self.cursor_set);
            // A past daemon's sessions are gone with it.
            set.retain(|(of, _)| *of == generation);
            if !set.insert((generation, session.to_owned())) {
                return;
            }
        }
        let on = self.settings().cursor_highlight;
        let set = json!({ "name": "set_agent_cursor", "arguments": { "enabled": on, "session": session } });
        match client.request("tools/call", set, FRAME_WAIT).await {
            Ok(result) if !result.get("isError").and_then(Value::as_bool).unwrap_or(false) => return,
            Ok(result) => tracing::debug!(error = text_of(&result).as_deref().unwrap_or_default(), "the agent cursor could not be set"),
            Err(err) => tracing::debug!(error = %err, "the agent cursor could not be set"),
        }
        locked(&self.cursor_set).remove(&(generation, session.to_owned()));
    }

    /// What one message of the tool protocol is answered with, if anything.
    async fn answer(self: &Arc<Self>, thread: &ThreadId, method: &str, id: Value, params: Value) -> Value {
        let answer = |result: Value| json!({ "jsonrpc": "2.0", "id": id.clone(), "result": result });
        match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
                let version = VERSIONS.iter().find(|known| **known == asked).unwrap_or(&VERSIONS[0]);
                let mut result = json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": true } },
                    "serverInfo": { "name": CUA_SERVER, "version": crate::update::version() },
                });
                if self.offered() {
                    result["instructions"] = match self.remote.described().filter(|_| self.remote_offered()) {
                        Some(machines) => json!(format!("{INSTRUCTIONS}\n\n{machines}")),
                        None => json!(INSTRUCTIONS),
                    };
                }
                answer(result)
            }
            "ping" => answer(json!({})),
            "tools/list" => match self.listed_tools(thread).await {
                Ok(tools) => answer(json!({ "tools": crate::tools::slim_listed(tools) })),
                Err(why) => {
                    tracing::warn!(%thread, "the computer-use tools could not be listed: {why}");
                    answer(json!({ "tools": [] }))
                }
            },
            "tools/call" => answer(self.route_call(thread, params).await),
            _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "this server has no such method" } }),
        }
    }

    /// One harness's `pill_cua` server, from its relay's first line to its
    /// end: every call is `thread`'s.
    pub async fn session<R, W>(self: Arc<Self>, thread: ThreadId, read: R, write: W) -> anyhow::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        self.session_checked(thread, None, read, write).await
    }

    /// [`Self::session`], each tool call first weighed by `draining` (NH-3):
    /// while it says the slot drains, the call is answered refused, never
    /// run, and the session stays open for when the slot is taken up again.
    pub async fn session_checked<R, W>(self: Arc<Self>, thread: ThreadId, draining: Option<crate::tools::DrainingCheck>, read: R, mut write: W) -> anyhow::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut lines = read.lines();
        let (out, mut outgoing) = mpsc::unbounded_channel::<Value>();
        let mut changed = self.changed.subscribe();
        let running: Arc<Mutex<HashMap<String, tokio::task::AbortHandle>>> = Arc::default();
        let result = async {
            loop {
                tokio::select! {
                    line = lines.next_line() => {
                        let Some(line) = line? else { break };
                        if line.trim().is_empty() {
                            continue;
                        }
                        let messages = match serde_json::from_str::<Value>(&line) {
                            Ok(Value::Array(many)) => many,
                            Ok(one) => vec![one],
                            Err(_) => {
                                let _ = out.send(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "a line that is not JSON" } }));
                                continue;
                            }
                        };
                        for message in messages {
                            if let Some(refused) = draining.as_ref().and_then(|draining| draining()).and_then(|moved_to| crate::tools::draining_answer(&message, &moved_to)) {
                                let _ = out.send(refused);
                                continue;
                            }
                            self.take(&thread, message, &out, &running);
                        }
                    }
                    Some(message) = outgoing.recv() => {
                        write.write_all(&pill_proto::json_line::line(&message)?).await?;
                        write.flush().await?;
                    }
                    Ok(()) = changed.recv() => {
                        let _ = out.send(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
                    }
                }
            }
            anyhow::Ok(())
        }
        .await;
        for (_, task) in locked(&running).drain() {
            task.abort();
        }
        result
    }

    fn take(self: &Arc<Self>, thread: &ThreadId, message: Value, out: &mpsc::UnboundedSender<Value>, running: &Arc<Mutex<HashMap<String, tokio::task::AbortHandle>>>) {
        let Some(method) = message.get("method").and_then(Value::as_str).map(str::to_owned) else { return };
        if method == "notifications/cancelled" {
            if let Some(task) = message.pointer("/params/requestId").and_then(|request| locked(running).remove(&request.to_string())) {
                task.abort();
            }
            return;
        }
        let Some(id) = message.get("id").filter(|id| !id.is_null()).cloned() else { return };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let (runtime, thread, out, key, tasks) = (self.clone(), thread.clone(), out.clone(), id.to_string(), running.clone());
        let mut held = locked(running);
        let ended = key.clone();
        let task = tokio::spawn(async move {
            let reply = runtime.answer(&thread, &method, id, params).await;
            let _ = out.send(reply);
            locked(&tasks).remove(&ended);
        });
        held.insert(key, task.abort_handle());
    }
}

/// One call under way: however it ends (answered, failed, or dropped when
/// the harness cancels it), its action is said to have ended and its hold
/// on the desktop counts it no longer.
struct CallGuard<'a> {
    runtime: &'a CuaRuntime,
    thread: ThreadId,
    action: Option<CuaActionEvent>,
    began: Instant,
}

impl CallGuard<'_> {
    fn end(&mut self, status: CuaActionStatus, error: Option<String>, error_kind: Option<CuaErrorKind>) {
        if let Some(mut action) = self.action.take() {
            action.status = status;
            action.error = error;
            action.error_kind = error_kind;
            action.duration_ms = Some(self.began.elapsed().as_millis() as u64);
            self.runtime.say_action(&action);
        }
    }
}

impl Drop for CallGuard<'_> {
    fn drop(&mut self) {
        if self.action.is_some() {
            self.end(CuaActionStatus::Stopped, Some("the call was cancelled".into()), Some(CuaErrorKind::Stopped));
        }
        self.runtime.lease.done_with_call(&self.thread);
    }
}

/// One call sent to a generation of the driver: given up on before it
/// answered (its time up, stopped, or dropped when the harness cancels it),
/// the generation is marked, for the driver may still be at it.
struct Sent<'a> {
    abandoned: &'a AtomicU64,
    generation: u64,
    answered: bool,
}

impl Drop for Sent<'_> {
    fn drop(&mut self) {
        if !self.answered {
            // Never over a later generation's: they only grow.
            self.abandoned.fetch_max(self.generation, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
mod tests;
