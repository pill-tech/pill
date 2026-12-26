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
//! 4. passes it to the embedded driver as it is (the driver's own tools,
//!    listed as the driver lists them, so a newer driver's tools need no
//!    change here), with no approval of the driver's or the harness's: the
//!    tools are Pill's own and approved like `mcp__pill`;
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
pub mod supervisor;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use pill_proto::cua::{
    ComputerUseSettings, ComputerUseStatus, CuaActionEvent, CuaActionKind, CuaActionStatus, CuaControl, CuaErrorKind, CuaLeaseEvent, CuaLeaseState, CuaPipFrameEvent, CUA_SERVER, LEASE_IDLE_MS, PIP_MAX_EDGE,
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
use supervisor::{CuaSupervisor, DriverConfig};

/// What the node's relay says in its first line for a computer-use server.
pub const RELAY_SERVER: &str = "cua";

/// What `initialize` tells an agent of computer use.
pub const INSTRUCTIONS: &str = "\
Native computer use is built in: the pill_cua tools drive this machine's desktop and are \
pre-approved, so don't ask permission just to use them (still follow any rule that says to ask \
before an action). Prefer accessibility snapshots and element actions (get_window_state, element \
tokens, invoke_menu) over raw pixel coordinates, and check the screen again after acting. To check \
again, get_window_state with since: \"latest\" returns only what changed, not the whole tree; batch \
a known sequence of actions into one run_steps call with observe: {} to see the result once. One \
thread drives the desktop at a time: a call may wait while another thread finishes. If computer \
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
pub fn rewrite_sessions(tool: &str, thread: &ThreadId, hold: u64, arguments: &mut Value) -> Result<Vec<String>, String> {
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

/// The driver's tools that take long by nature.
const LONG_TOOLS: [&str; 9] =
    ["run_steps", "run_script", "replay_trajectory", "verify_state", "wait", "browser_prepare", "browser_navigate", "browser_download", "parse_visual_regions"];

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
/// sent again, it would ask twice.
fn only_reads(tool: &str, arguments: &Value) -> bool {
    SNAPSHOT_TOOLS.contains(&tool.trim().to_ascii_lowercase().as_str()) && !prompts_user(tool, arguments)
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
        let base = if only_reads(&tool, arguments) {
            self.snapshot
        } else if LONG_TOOLS.contains(&tool.as_str()) || prompts_user(&tool, arguments) {
            self.long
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
    /// Sends a frame to the hub: remote computer use's ([`remote`]).
    /// Whether it went.
    fn send_frame(&self, _frame: pill_proto::wire::NodeFrame) -> bool {
        false
    }
}

/// What one thread's live frames carry.
#[derive(Default)]
struct ThreadPip {
    seq: u64,
    active_until: Option<Instant>,
    label: Option<String>,
    app: Option<String>,
    /// The window the agent works in (`pid`, `window_id`), as its calls
    /// last said: its frames are that window's, captured by the OS even
    /// behind others. None: the desktop.
    target: Option<(u32, u32)>,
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
    fn node(&self) -> Option<String> {
        match self {
            Machine::Away(Some(this)) => Some(this.node.as_str().to_owned()),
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
/// ([`pill_proto::cua::permission`]). Follows a whole sentence.
pub(crate) fn ask_guidance(permissions: &[String], machine: &Machine) -> String {
    let mut part = serde_json::Map::new();
    part.insert("kind".into(), json!("computer_use"));
    part.insert("what".into(), json!("<what you mean to do on the desktop>"));
    if !permissions.is_empty() {
        part.insert("permissions".into(), json!(permissions));
    }
    if let Some(node) = machine.node() {
        part.insert("node".into(), json!(node));
    }
    let unnamed = if matches!(machine, Machine::Away(None)) { " Add `node`: that machine's node id." } else { "" };
    format!(
        "Don't give up or tell the person how to fix it: call ask_raise with a part {} so they get a one-click setup card in Inbox and in this thread.{unnamed} The ask is answered by itself once the machine is ready: wait for that, then try again.",
        Value::Object(part)
    )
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
    use pill_proto::cua::{CuaPermissionState, permission};
    let mut lacking: Vec<String> =
        permissions.items.iter().filter(|item| item.required && not_usable(item) && item.state != CuaPermissionState::Unknown).map(|item| item.name.clone()).collect();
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
/// named: closed, or now another process's.
fn window_gone(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    ["window_id_not_found", "window_owner_pid_mismatch", "window not found", "no such window"].iter().any(|phrase| said.contains(phrase))
}

/// The first text of a result.
fn text_of(result: &Value) -> Option<String> {
    result.get("content")?.as_array()?.iter().find_map(|part| part.get("text").and_then(Value::as_str)).map(|text| text.chars().take(300).collect())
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
    } else if said.starts_with("a call is in progress") {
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
            requesting: Mutex::default(),
            driver_gate: tokio::sync::RwLock::new(()),
            call_waits,
            abandoned_generation: AtomicU64::new(0),
            remote: remote::RemoteCua::default(),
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

    async fn serve_remote(&self, req: pill_proto::remote_cua::CuaRpcReq) -> pill_proto::remote_cua::CuaRpcReply {
        use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReply};
        let settings = self.settings();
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
            match self.remote.cached_tools() {
                Some(tools) => tools,
                None => {
                    let Some(host) = self.host().cloned() else { return Ok(Vec::new()) };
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
    async fn route_call(&self, thread: &ThreadId, mut params: Value) -> Value {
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

    /// The member's settings, as the hub sent them.
    pub async fn apply_settings(&self, settings: ComputerUseSettings) {
        let old = {
            let mut now = self.settings.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *now, settings)
        };
        self.sync_allowed();
        if old.enabled != settings.enabled {
            tracing::info!(enabled = settings.enabled, "computer use was turned {}", if settings.enabled { "on" } else { "off" });
            let _ = self.changed.send(());
            if !settings.enabled {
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
        // The cursor setting is applied to each session at its next call.
        if old.cursor_highlight != settings.cursor_highlight {
            locked(&self.cursor_set).clear();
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
    /// still under way), and its driver sessions are ended.
    fn forget_thread(&self, thread: &ThreadId) {
        locked(&self.pip).threads.remove(thread);
        locked(&self.stops).remove(thread);
        // Its next hold takes new sessions; only this hold's are ended, so
        // the end never reaches a session it took again meanwhile.
        locked(&self.holds).remove(thread);
        let sessions = locked(&self.sessions).remove(thread).unwrap_or_default();
        locked(&self.to_end).extend(sessions);
    }

    /// Ends the sessions of threads that let go, in the daemon they were of.
    async fn end_sessions(&self) {
        let ending = std::mem::take(&mut *locked(&self.to_end));
        if ending.is_empty() {
            return;
        }
        let Some((generation, client)) = self.supervisor.agent_if_running().await else { return };
        for (of, session) in ending.into_iter().filter(|(of, _)| *of == generation) {
            locked(&self.cursor_set).remove(&(of, session.clone()));
            if let Err(err) = client.request("tools/call", json!({ "name": "end_session", "arguments": { "session": session } }), FRAME_WAIT).await {
                tracing::debug!(error = %err, "a thread's driver session could not be ended");
            }
        }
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
    async fn pip_once(&self) {
        let interval = self.pip_interval();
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
            let active = pip.threads.get(&holder).and_then(|of| of.active_until).is_some_and(|until| Instant::now() < until);
            if !now_wanted && !active {
                return;
            }
            pip.last_frame.map(|last| interval.saturating_sub(last.elapsed())).filter(|wait| !wait.is_zero())
        };
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        }
        self.take_frame(&holder).await;
    }

    /// One live frame of the window `holder`'s agent works in, or none: the
    /// desktop's is taken instead. A window that is gone is forgotten.
    async fn window_frame(&self, observer: &mcp::McpClient, holder: &ThreadId, (pid, window_id): (u32, u32)) -> Option<actions::Frame> {
        let arguments = json!({
            "pid": pid,
            "window_id": window_id,
            "include_accessibility_tree": false,
            "display_only": true,
            "screenshot_format": "jpeg",
            "max_dimension": PIP_MAX_EDGE,
        });
        let why = match observer.request("tools/call", json!({ "name": "get_window_state", "arguments": arguments }), FRAME_WAIT).await {
            Ok(result) if !result.get("isError").and_then(Value::as_bool).unwrap_or(false) => match actions::frame_of(&result) {
                Some(frame) => return Some(frame),
                None => text_of(&result).unwrap_or_default(),
            },
            // The refusal's code may be in its text or its structured part.
            Ok(result) => result.to_string().chars().take(600).collect(),
            Err(err) => err.to_string(),
        };
        tracing::debug!(why = %why, "no live frame of the window; the desktop's instead");
        if window_gone(&why) {
            let mut pip = locked(&self.pip);
            if let Some(of) = pip.threads.get_mut(holder).filter(|of| of.target == Some((pid, window_id))) {
                of.target = None;
            }
        }
        None
    }

    /// One live frame, for `holder` alone, while it drives the desktop and
    /// a screen has it open: none is taken otherwise. The frame is the
    /// window its agent works in, where its calls named one; else (or once
    /// that window is gone) the whole desktop.
    pub async fn take_frame(&self, holder: &ThreadId) -> bool {
        if self.lease.holder().as_ref() != Some(holder) || !self.watched(holder) || !self.settings().streams_pip() {
            return false;
        }
        let Some(observer) = self.supervisor.observer().await else { return false };
        let target = {
            let mut pip = locked(&self.pip);
            pip.last_frame = Some(Instant::now());
            pip.threads.get(holder).and_then(|of| of.target)
        };
        // The window the agent works in, as the OS draws it, even behind
        // the person's own windows; never the person's front desktop while
        // the agent works elsewhere. Only pixels for a screen: the agent's
        // snapshot and its element tokens are left as they are.
        let window_frame = match target {
            Some(window) => self.window_frame(&observer, holder, window).await,
            None => None,
        };
        let frame = match window_frame {
            Some(frame) => frame,
            None => {
                let result = match observer.request("tools/call", json!({ "name": "get_desktop_state", "arguments": { "max_image_dimension": PIP_MAX_EDGE } }), FRAME_WAIT).await {
                    Ok(result) => result,
                    Err(err) => {
                        tracing::debug!(error = %err, "no live frame");
                        return false;
                    }
                };
                let Some(frame) = actions::frame_of(&result) else { return false };
                frame
            }
        };
        // The desktop changed hands meanwhile: never shown to another thread.
        if self.lease.holder().as_ref() != Some(holder) {
            return false;
        }
        let (seq, label, app) = {
            let mut pip = locked(&self.pip);
            let of = pip.threads.entry(holder.clone()).or_default();
            of.seq += 1;
            (of.seq, of.label.clone(), of.app.clone())
        };
        let Some(host) = self.host() else { return false };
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
        });
        true
    }

    // --- the tool server ---------------------------------------------------

    fn binary_key(&self) -> Option<String> {
        let binary = self.supervisor.config().binary.as_ref()?;
        let meta = std::fs::metadata(binary).ok()?;
        let modified = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map(|at| at.as_millis()).unwrap_or(0);
        Some(format!("{}|{}|{modified}", binary.display(), meta.len()))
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
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = client.request("tools/list", params, LIST_WAIT).await.map_err(|err| err.to_string())?;
            tools.extend(page["tools"].as_array().into_iter().flatten().filter(|tool| !tool["name"].as_str().is_some_and(withheld)).cloned());
            cursor = page.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        *locked(&self.tools) = Some((generation, tools.clone()));
        let _ = std::fs::write(&self.tools_file, json!({ "binary": key, "tools": tools }).to_string());
        self.supervisor.probe(false).await;
        self.publish();
        Ok(tools)
    }

    /// One call of the driver's tool by `thread`'s agent. The result, or why
    /// not, as a tool's result.
    pub async fn call(&self, thread: &ThreadId, params: Value) -> Value {
        self.run_call(thread, params, false).await
    }

    /// One call of the driver's tool by `thread`'s agent: one of this
    /// node's threads, or (`remote`) another place's, which the hub checked
    /// and whose turn it marked. Both take the same lease, permissions and
    /// stop.
    async fn run_call(&self, thread: &ThreadId, params: Value, remote: bool) -> Value {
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
        let kind = CuaActionKind::of_tool(&tool);
        let summary = actions::summary(&tool, kind, &arguments);
        // The thread's own driver sessions for this hold, whatever the agent
        // named (each drag's of a parallel drag too).
        let hold = *locked(&self.holds).entry(thread.clone()).or_insert_with(|| self.next_hold.fetch_add(1, Ordering::Relaxed));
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
                app_name: actions::app_of(&arguments),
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
        {
            let mut pip = locked(&self.pip);
            let of = pip.threads.entry(thread.clone()).or_default();
            of.active_until = Some(Instant::now() + PIP_ACTIVE);
            of.label = Some(summary);
            if let Some(app) = actions::app_of(&arguments) {
                of.app = Some(app);
            }
        }
        if let Some(action) = &call.action {
            self.say_action(action);
        }
        let wait = self.call_waits.call_wait_for(&tool, &arguments);
        // Reset for this call, which is then sent once more.
        let mut again = false;
        // Until when a busy driver is asked again.
        let mut patience: Option<Instant> = None;
        let answer = loop {
            // A restart or a reset waits for this call, and this call for
            // one under way.
            let gate = self.driver_gate.read().await;
            self.look_before_start().await;
            let (generation, client) = match self.supervisor.agent().await {
                Ok((generation, client)) => {
                    locked(&self.sessions).entry(thread.clone()).or_default().extend(sessions.iter().map(|session| (generation, session.clone())));
                    for session in &sessions {
                        self.apply_cursor(generation, session, &client).await;
                    }
                    (generation, client)
                }
                Err(why) => {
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
            // Stopped, let go or turned off while it waited: never sent, not
            // even to be cancelled at once.
            if stop.has_changed().unwrap_or(true) || !self.lease.holds(thread) || self.off_now() {
                break Err(McpError::Transport("cancelled".into()));
            }
            let mut sent = Sent { abandoned: &self.abandoned_generation, generation, answered: false };
            let answer = client.request_until("tools/call", json!({ "name": tool, "arguments": arguments }), wait, stopped(stop.clone())).await;
            sent.answered = matches!(answer, Ok(_) | Err(McpError::Server { .. }));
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
        let result = match answer {
            Ok(result) => {
                // Where the agent works now: its live frames follow it.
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
                        if app.is_some() {
                            of.app = app;
                        }
                    }
                }
                let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
                if failed {
                    let why = text_of(&result);
                    let kind = self.error_kind_of(why.as_deref());
                    let guidance = if kind == CuaErrorKind::MissingPermission { access_guidance(&self.status().permissions, why.as_deref().unwrap_or_default(), &machine) } else { None };
                    call.end(CuaActionStatus::Failed, why, Some(kind));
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
            Err(err) => {
                let why = err.to_string();
                let kind = if self.supervisor.running() { self.error_kind_of(Some(&why)) } else { CuaErrorKind::Unavailable };
                call.end(CuaActionStatus::Failed, Some(why.clone()), Some(kind));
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
        // Reset on the way to this answer: what was lost with it is said.
        let result = if reset { with_guidance(result, RESET_SAID.to_owned()) } else { result };
        if CuaActionKind::acts_for(&tool) {
            self.pip_wake.notify_one();
        }
        result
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
        let action_kind = CuaActionKind::of_tool(tool);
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
        let set = json!({ "name": "set_agent_cursor_enabled", "arguments": { "enabled": on, "session": session } });
        match client.request("tools/call", set, FRAME_WAIT).await {
            Ok(result) if !result.get("isError").and_then(Value::as_bool).unwrap_or(false) => return,
            Ok(result) => tracing::debug!(error = text_of(&result).as_deref().unwrap_or_default(), "the agent cursor could not be set"),
            Err(err) => tracing::debug!(error = %err, "the agent cursor could not be set"),
        }
        locked(&self.cursor_set).remove(&(generation, session.to_owned()));
    }

    /// What one message of the tool protocol is answered with, if anything.
    async fn answer(&self, thread: &ThreadId, method: &str, id: Value, params: Value) -> Value {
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
