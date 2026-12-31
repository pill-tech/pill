//! First-party Computer Use: the bundled `cua-driver`, run by each node as
//! an embedded daemon, offered to every harness as Pill's own `pill_cua`
//! tool server.
//!
//! The member sets [`ComputerUseSettings`] on a node's row
//! (`node.cua_configure`); the hub sends them with the node's
//! [`crate::wire::Settings`] (`computer_use`). The node says how its driver
//! stands ([`ComputerUseStatus`]) in its hello and whenever that changes.
//!
//! Only one thread drives a node's desktop at a time: the node keeps a fair
//! FIFO lease ([`CuaLeaseState`]). Everything a thread's computer use does
//! is said to that thread alone: each action ([`CuaActionEvent`]) and each
//! change of its lease ([`CuaLeaseEvent`]) is an entry of its transcript
//! ([`crate::transcript::EntryBody::CuaAction`],
//! [`crate::transcript::EntryBody::CuaLease`]), and its live
//! picture-in-picture frames ([`CuaPipFrameEvent`]) go to the screens that
//! have that thread open and nowhere else, never kept.
//!
//! Wire compatibility: a node sends none of this, and offers no `pill_cua`
//! tools, to a hub whose welcome does not say [`CUA_FEATURE`].

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::*;

/// The wire feature both ends say to speak computer use.
pub const CUA_FEATURE: &str = "computer_use";
/// The name every harness knows the node's computer-use tool server by:
/// its tools read `mcp__pill_cua__<tool>`.
pub const CUA_SERVER: &str = "pill_cua";

/// Whether an MCP server's name is computer use's own: `pill_cua`, or any
/// name that begins as it does (`pill_cua_x`, `pill-cua…`). A harness may
/// spell a server's tools `pill_cua_x_click` as well as `pill_cua_click`,
/// so no server of the person's may take such a name, lest its tools pass
/// as computer use's, approved unasked.
pub fn computer_use_name(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    name.starts_with(CUA_SERVER) || name.starts_with("pill-cua")
}

/// Live picture-in-picture frames a second, when the member set nothing
/// else, and the least and most they may set.
pub const PIP_FPS_DEFAULT: u8 = 2;
pub const PIP_FPS_MIN: u8 = 1;
pub const PIP_FPS_MAX: u8 = 5;
/// The longest edge of a live frame, in pixels.
pub const PIP_MAX_EDGE: u32 = 960;
/// The most bytes of base64 one live frame may carry: a bigger one is
/// dropped, never sent.
pub const PIP_MAX_BASE64: usize = 1_500_000;
/// A lease no computer-use call renewed for this long is let go.
pub const LEASE_IDLE_MS: u64 = 60_000;

fn yes() -> bool {
    true
}

fn fps_default() -> u8 {
    PIP_FPS_DEFAULT
}

/// How a node's computer use is set. On by default: an agent on the node
/// may use the desktop with no prompt of the driver's or the tool's (the
/// thread's own `ask_before` still holds for what it governs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerUseSettings {
    /// Off: this machine's own desktop is offered to no thread (its own,
    /// or another place's), and the embedded driver is stopped. Its threads
    /// may still drive another machine that allows it, through the hub.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Live picture-in-picture frames of the desktop, sent to the screens
    /// that have the driving thread open.
    #[serde(default = "yes")]
    pub pip_enabled: bool,
    /// Live frames a second at most ([`PIP_FPS_MIN`] to [`PIP_FPS_MAX`]).
    /// Frames are taken only while a thread holds the lease: after each
    /// action, and between actions at most this often.
    #[serde(default = "fps_default")]
    pub pip_fps: u8,
    /// The driver's agent cursor is shown where it acts.
    #[serde(default = "yes")]
    pub cursor_highlight: bool,
    /// Screens fold the live frame away while the driving thread is idle.
    #[serde(default)]
    pub auto_minimize_pip_on_idle: bool,
    /// Threads at other places (a cloud sandbox, another machine) may
    /// drive this machine's desktop through the hub
    /// ([`crate::remote_cua`]), while computer use is on.
    #[serde(default = "yes")]
    pub remote_enabled: bool,
}

impl Default for ComputerUseSettings {
    fn default() -> Self {
        ComputerUseSettings { enabled: true, pip_enabled: true, pip_fps: PIP_FPS_DEFAULT, cursor_highlight: true, auto_minimize_pip_on_idle: false, remote_enabled: true }
    }
}

impl ComputerUseSettings {
    /// Whether these are settings a node can take, and if not, why.
    pub fn check(&self) -> Result<(), String> {
        if !(PIP_FPS_MIN..=PIP_FPS_MAX).contains(&self.pip_fps) {
            return Err(format!("`pip_fps` is {PIP_FPS_MIN} to {PIP_FPS_MAX} frames a second"));
        }
        Ok(())
    }

    /// `pip_fps` held to what a node takes.
    pub fn fps(&self) -> u8 {
        self.pip_fps.clamp(PIP_FPS_MIN, PIP_FPS_MAX)
    }

    /// Live frames are taken at all.
    pub fn streams_pip(&self) -> bool {
        self.enabled && self.pip_enabled
    }

    /// Threads at other places may drive this machine's desktop.
    pub fn takes_remote(&self) -> bool {
        self.enabled && self.remote_enabled
    }
}

/// How one OS permission computer use needs stands.
///
/// A state this build does not know (a newer node's) reads as
/// [`Self::Unknown`], so an older hub or screen never drops a report for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CuaPermissionState {
    Granted,
    Denied,
    /// This system has no such permission.
    NotApplicable,
    /// The system grants it now, and the driver running was started before
    /// it was granted: it can use it only once it starts again (macOS reads
    /// a process's Screen Recording grant once, as it starts).
    RestartRequired,
    /// What it needs was not found: no signed-in desktop session (Windows,
    /// Linux).
    NotFound,
    /// This system has no way to grant it (a Wayland desktop with no
    /// screen-sharing portal).
    Unavailable,
    /// Not known yet: the driver is not running, or did not say. Last, so
    /// it can take any state this build does not know.
    #[default]
    #[serde(other)]
    Unknown,
}

impl CuaPermissionState {
    /// Whether the driver can use it now.
    pub fn usable(self) -> bool {
        matches!(self, CuaPermissionState::Granted | CuaPermissionState::NotApplicable)
    }
}

/// The OS permissions the node knows by name.
pub mod permission {
    /// macOS: clicking, typing and reading windows. Required.
    pub const ACCESSIBILITY: &str = "accessibility";
    /// macOS: seeing the screen. Required.
    pub const SCREEN_RECORDING: &str = "screen_recording";
    /// macOS: Apple Events to System Events. Recommended.
    pub const AUTOMATION: &str = "automation";
    /// macOS: files macOS protects. Optional.
    pub const FULL_DISK_ACCESS: &str = "full_disk_access";
    /// Windows, Linux: a signed-in desktop session. Required.
    pub const DESKTOP_SESSION: &str = "desktop_session";
    /// Windows: input to apps that run as administrator. Optional.
    pub const ADMIN_APPS: &str = "admin_apps";
    /// Linux on Wayland: the desktop portal's screen and input grant.
    /// Required there.
    pub const SCREEN_AND_INPUT: &str = "screen_and_input";

    /// Every name a member may ask about.
    pub const ALL: [&str; 7] = [ACCESSIBILITY, SCREEN_RECORDING, AUTOMATION, FULL_DISK_ACCESS, DESKTOP_SESSION, ADMIN_APPS, SCREEN_AND_INPUT];

    /// Whether `name` is one of them.
    pub fn known(name: &str) -> bool {
        ALL.contains(&name)
    }
}

/// One OS permission computer use needs: `accessibility`,
/// `screen_recording` on macOS; others on other systems
/// ([`permission`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CuaPermission {
    /// Its name, in snake case: `accessibility`, `screen_recording`.
    pub name: String,
    pub state: CuaPermissionState,
    /// What a screen may say of it, when there is more to say: plain
    /// words, never a path, a bundle id or a raw OS error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Computer use cannot work without it. One that is not required
    /// (recommended or optional) never makes a machine need permissions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// For a grant the system asks for once (macOS Automation): whether it
    /// has asked yet. None when that is not known or does not apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<bool>,
    /// The node can raise the system's own question for it now
    /// (`node.cua_permission_request`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_request: bool,
    /// The node can open its own pane of the system's settings
    /// (`node.cua_permission_open`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_open_settings: bool,
    /// What was found, when that is the answer: the kind of desktop
    /// (`x11`, `wayland`) for a Linux `desktop_session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
}

impl CuaPermission {
    /// A permission by name and state, nothing else said.
    pub fn new(name: impl Into<String>, state: CuaPermissionState) -> Self {
        CuaPermission { name: name.into(), state, ..Default::default() }
    }
}

/// The OS permissions computer use needs, and who said how they stand.
/// Built to grow: a native probe of the node's own (macOS TCC, Windows,
/// Linux) adds its findings to `items` and `extra` without a change of
/// wire.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CuaPermissions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<CuaPermission>,
    /// Who said it: `cua-driver` (its `check_permissions`), `native` (the
    /// node's own probe).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// When it was said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Millis>,
    /// Anything else the probe found, as it gave it.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub extra: serde_json::Value,
}

impl CuaPermissions {
    /// The permission by its name.
    pub fn get(&self, name: &str) -> Option<&CuaPermission> {
        self.items.iter().find(|item| item.name == name)
    }

    /// Every permission said is granted (or none applies). False while
    /// nothing is known.
    pub fn all_granted(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|item| item.state.usable())
    }

    /// Every required permission is granted and usable by the driver now.
    /// Recommended and optional ones (Automation, Full Disk Access,
    /// Administrator apps) never count. False while nothing is known.
    pub fn all_required_granted(&self) -> bool {
        self.checked_at.is_some() && self.items.iter().filter(|item| item.required).all(|item| item.state.usable())
    }

    /// A required permission is granted and waits for the driver to start
    /// again.
    pub fn restart_required(&self) -> bool {
        self.items.iter().any(|item| item.required && item.state == CuaPermissionState::RestartRequired)
    }

    /// The canonical names of the required permissions the machine reports
    /// not granted, as a `computer_use` ask names them: each one an ask
    /// knows ([`permission::known`]), never one only waiting for the
    /// driver's restart or whose state is unknown, at most
    /// [`crate::ask::CUA_PERMISSIONS_MOST`].
    pub fn lacking(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|item| {
                item.required
                    && permission::known(&item.name)
                    && !item.state.usable()
                    && !matches!(item.state, CuaPermissionState::RestartRequired | CuaPermissionState::Unknown)
            })
            .map(|item| item.name.clone())
            .take(crate::ask::CUA_PERMISSIONS_MOST)
            .collect()
    }
}

/// What a `computer_use` part an agent is told to raise says it is for,
/// until the agent writes its own.
pub const ASK_WHAT: &str = "<what you mean to do on the desktop>";

/// The `computer_use` part an agent is told to raise: `ask_raise` takes it
/// as it is. `permissions` are the canonical names it lacks
/// ([`permission`]); `node` the machine, when it is not the asking
/// thread's own.
pub fn ask_part(permissions: &[String], node: Option<&NodeId>) -> serde_json::Value {
    let mut part = serde_json::Map::new();
    part.insert("kind".into(), "computer_use".into());
    part.insert("what".into(), ASK_WHAT.into());
    if !permissions.is_empty() {
        part.insert("permissions".into(), permissions.into());
    }
    if let Some(node) = node {
        part.insert("node".into(), node.as_str().into());
    }
    serde_json::Value::Object(part)
}

/// What an agent is told to do when computer use cannot run on a machine:
/// raise a `computer_use` ask (the one-click card in Inbox and in the
/// thread), never stop at telling the person what to press, and try again
/// once it is answered. The node and the hub say it in the same words.
/// `node`: the machine, when it is not the asking thread's own;
/// `unnamed`: it is another machine whose id is not known here, so the
/// agent adds it. Follows a whole sentence.
pub fn ask_guidance(permissions: &[String], node: Option<&NodeId>, unnamed: bool) -> String {
    let unnamed = if unnamed && node.is_none() { " Add `node`: that machine's node id." } else { "" };
    format!(
        "Don't give up or tell the person how to fix it: call ask_raise with a part {} so they get a one-click setup card in Inbox and in this thread.{unnamed} The ask is answered by itself once the machine is ready: wait for that, then try again.",
        ask_part(permissions, node)
    )
}

/// Who holds a node's desktop now, and who waits for it, first first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CuaLeaseSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<ThreadId>,
    /// Since when the holder holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Millis>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<ThreadId>,
}

impl CuaLeaseSummary {
    pub fn queue_depth(&self) -> usize {
        self.queued.len()
    }
}

/// What a node says of its computer use: whether its machine has the
/// bundled driver, whether the driver runs, who it answers as, the lease,
/// and the OS permissions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComputerUseStatus {
    /// The bundled `cua-driver` was found beside the node.
    pub available: bool,
    /// Its embedded daemon runs now.
    #[serde(default)]
    pub running: bool,
    /// Where the driver was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_version: Option<String>,
    /// The bundle the driver's `health_report` saw as its host (macOS):
    /// the app the OS charges its permissions to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_identity: Option<String>,
    /// The bundle id the node told the driver it runs under
    /// (`CUA_DRIVER_HOST_BUNDLE_ID`), when it found one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_bundle_id: Option<String>,
    /// Who the driver's `check_permissions` says its permissions are
    /// (`host` when embedded as it should be).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution: Option<String>,
    /// The app macOS lists the node's permissions under, by the name
    /// System Settings shows: `Pill` inside `Pill.app`, `Pill Node` inside
    /// `PillNode.app`. None for a node that runs in no app (the CLI), and
    /// off macOS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_app_name: Option<String>,
    /// The daemon's generation: one more at each start or restart.
    #[serde(default)]
    pub generation: u64,
    /// What went wrong last, in a person's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub lease: CuaLeaseSummary,
    #[serde(default)]
    pub permissions: CuaPermissions,
    /// The settings the node runs under now.
    #[serde(default)]
    pub settings: ComputerUseSettings,
}

impl ComputerUseStatus {
    /// Whether `other` says the same, when it was checked aside: a fresh
    /// look that found nothing new is no news to tell or to keep.
    pub fn same_but_when(&self, other: &ComputerUseStatus) -> bool {
        let mut mine = self.clone();
        mine.permissions.checked_at = other.permissions.checked_at;
        mine == *other
    }

    /// An agent can use the desktop now, or would once the daemon starts.
    pub fn usable(&self) -> bool {
        self.available && self.settings.enabled
    }
}

/// The driver's packed tools (cua-driver 0.87.0 on), the ones agents are
/// listed: `apps` picks an app, `computer` looks at its window and acts in
/// it, `browser` runs steps in a web page. Each refuses an argument it does
/// not know, so nothing is ever added to theirs.
pub const PACKED_TOOLS: [&str; 3] = ["apps", "computer", "browser"];

/// Whether `tool` is one of [`PACKED_TOOLS`], however it is spelled.
pub fn packed_tool(tool: &str) -> bool {
    PACKED_TOOLS.contains(&tool.trim().to_ascii_lowercase().as_str())
}

/// Whether `args` give `key` a value.
fn given(args: &Value, key: &str) -> bool {
    args.get(key).is_some_and(|value| !value.is_null())
}

/// Whether a packed call's `key` (`actions`, `steps`) gives it anything to
/// do. One that is no list is not taken for an empty one.
pub fn given_steps(args: &Value, key: &str) -> bool {
    given(args, key) && args[key].as_array().is_none_or(|steps| !steps.is_empty())
}

/// Whether a `browser` call asks for a browser of the driver's own
/// (`profile: "isolated"`, `"isolated:<name>"`).
pub fn isolated_browser(args: &Value) -> bool {
    args.get("profile").and_then(Value::as_str).is_some_and(|profile| profile.starts_with("isolated"))
}

/// What one computer-use action did, as a person reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CuaActionKind {
    Click,
    DoubleClick,
    RightClick,
    Move,
    Drag,
    TypeText,
    Hotkey,
    Scroll,
    Screenshot,
    Wait,
    FocusApp,
    Snapshot,
    Other,
}

impl CuaActionKind {
    /// The kind of a call of the driver's tool `tool`.
    pub fn of_tool(tool: &str) -> CuaActionKind {
        let tool = tool.trim().to_ascii_lowercase();
        let tool = tool.strip_prefix("browser_").unwrap_or(&tool);
        match tool {
            // A button pressed or let go alone (the halves of a drag by
            // hand) is a click's kind: it changes the screen.
            "click" | "left_click" | "mouse_button_down" | "mouse_button_up" => CuaActionKind::Click,
            "double_click" => CuaActionKind::DoubleClick,
            "right_click" => CuaActionKind::RightClick,
            "move_cursor" | "mouse_move" | "move" | "hover" => CuaActionKind::Move,
            "drag" | "left_click_drag" | "mouse_drag" | "parallel_mouse_drag" => CuaActionKind::Drag,
            "type_text" | "type" | "set_value" | "clipboard_write" => CuaActionKind::TypeText,
            "hotkey" | "press_key" | "key" => CuaActionKind::Hotkey,
            "scroll" => CuaActionKind::Scroll,
            "get_desktop_state" | "screenshot" | "zoom" => CuaActionKind::Screenshot,
            "wait" | "verify_state" => CuaActionKind::Wait,
            "launch_app" | "bring_to_front" | "focus_app" | "invoke_menu" | "set_window_frame" | "navigate" => CuaActionKind::FocusApp,
            // The packed tools, by what they mostly do: [`Self::of_call`]
            // tells more from what one was given. `browser` has no kind of
            // its own, which a reader older than it would refuse.
            "apps" | "browser" => CuaActionKind::FocusApp,
            "computer" => CuaActionKind::Click,
            "get_window_state" | "get_accessibility_tree" | "list_windows" | "list_apps" | "get_browser_state" => CuaActionKind::Snapshot,
            _ => CuaActionKind::Other,
        }
    }

    /// The kind of one call: [`of_tool`](Self::of_tool)'s, but for a packed
    /// tool ([`packed_tool`]), whose arguments say what it does: a look, or
    /// steps that act.
    pub fn of_call(tool: &str, args: &Value) -> CuaActionKind {
        let one = |key: &str| match args.get(key).and_then(Value::as_array).map(Vec::as_slice) {
            Some([one]) => one.as_object().and_then(|step| step.keys().next()).map(String::as_str),
            _ => None,
        };
        match tool.trim().to_ascii_lowercase().as_str() {
            "apps" if !given(args, "select") && !given(args, "launch") => CuaActionKind::Snapshot,
            "computer" if args.get("stop") == Some(&Value::Bool(true)) => CuaActionKind::Other,
            "computer" if !given_steps(args, "actions") => CuaActionKind::Snapshot,
            "computer" => match one("actions") {
                Some("double_click") => CuaActionKind::DoubleClick,
                Some("right_click") => CuaActionKind::RightClick,
                Some("key" | "shortcut") => CuaActionKind::Hotkey,
                Some("menu") => CuaActionKind::FocusApp,
                Some("insert" | "set" | "type") => CuaActionKind::TypeText,
                Some("scroll") => CuaActionKind::Scroll,
                Some("hover") => CuaActionKind::Move,
                Some("drag") => CuaActionKind::Drag,
                Some("expect") => CuaActionKind::Wait,
                _ => CuaActionKind::Click,
            },
            "browser" if !given_steps(args, "steps") && !isolated_browser(args) => CuaActionKind::Snapshot,
            "browser" => match one("steps") {
                Some("click") => CuaActionKind::Click,
                Some("type") => CuaActionKind::TypeText,
                Some("scroll") => CuaActionKind::Scroll,
                _ => CuaActionKind::FocusApp,
            },
            _ => Self::of_tool(tool),
        }
    }

    /// Whether an action of this kind changes what is on the screen, so a
    /// fresh live frame is worth taking after it.
    pub fn acts(&self) -> bool {
        !matches!(self, CuaActionKind::Screenshot | CuaActionKind::Snapshot | CuaActionKind::Other)
    }

    /// Whether a call of the driver's tool `tool` may change what is on the
    /// screen: its kind [`acts`](Self::acts), or it is a batch
    /// ([`is_batch`](Self::is_batch)), whose steps mostly do. A batch keeps
    /// [`Other`](Self::Other) as its kind on the wire: a kind of its own
    /// would be refused by a reader older than it.
    pub fn acts_for(tool: &str) -> bool {
        Self::of_tool(tool).acts() || Self::is_batch(tool)
    }

    /// [`acts_for`](Self::acts_for), of one call: a packed tool acts only
    /// when it was given something to do.
    pub fn acts_for_call(tool: &str, args: &Value) -> bool {
        if packed_tool(tool) { Self::of_call(tool, args).acts() } else { Self::acts_for(tool) }
    }

    /// Whether the driver's tool `tool` runs a batch of other calls in one
    /// (`run_steps`, `run_script`).
    pub fn is_batch(tool: &str) -> bool {
        matches!(tool.trim().to_ascii_lowercase().as_str(), "run_steps" | "run_script")
    }
}

/// How an action stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CuaActionStatus {
    Running,
    Completed,
    Failed,
    /// The member stopped the thread's computer use while it ran.
    Stopped,
}

/// Why an action failed, in a form a screen can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CuaErrorKind {
    /// An OS permission it needs is not granted (or waits for a restart).
    MissingPermission,
    /// The driver did not start, or stopped answering: the screen offers
    /// a restart.
    Unavailable,
    /// The member stopped it, or its turn ended.
    Stopped,
    /// Computer use is turned off on the machine: the screen offers to
    /// turn it on. A reader older than this kind reads it as [`Other`].
    ///
    /// [`Other`]: CuaErrorKind::Other
    Disabled,
    /// Anything else: the step itself did not work.
    #[serde(other)]
    Other,
}

/// One computer-use action of a thread's agent. Said when it starts
/// (`running`) and again, in the same place, when it ends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CuaActionEvent {
    pub action_id: String,
    pub thread_id: ThreadId,
    /// The driver's tool that was called.
    pub tool: String,
    pub kind: CuaActionKind,
    /// What it did in plain words: `Clicked "Save" in Safari`.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    pub status: CuaActionStatus,
    /// When it started.
    pub started_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Where it acted, in the coordinates the agent gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coords: Option<(f32, f32)>,
    /// A small picture of the result, when one is kept: never the frame
    /// itself in the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why it failed, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<CuaErrorKind>,
    /// The machine whose desktop it acted on, when that is not the
    /// thread's own ([`crate::remote_cua`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// That machine's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

/// Where the agent's cursor is on a live frame, from 0 to 1 across and
/// down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CuaCursor {
    pub x_norm: f32,
    pub y_norm: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_kind: Option<CuaActionKind>,
}

/// One live picture-in-picture frame of the desktop a thread drives. Sent
/// only to the screens that have that thread open, and never kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CuaPipFrameEvent {
    pub thread_id: ThreadId,
    /// One more for each frame of the thread's, from 1.
    pub seq: u64,
    pub timestamp_ms: Millis,
    /// `image/png`, `image/jpeg` or `image/webp`.
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    /// At most [`PIP_MAX_EDGE`] on its longest edge and
    /// [`PIP_MAX_BASE64`] bytes.
    pub data_base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<CuaCursor>,
}

/// How a thread's hold on its node's desktop stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CuaLeaseState {
    /// It drives the desktop.
    Active,
    /// Another thread drives it: this one waits, `position` from 1.
    Queued { position: u32, holder_thread_id: ThreadId },
    /// It let go: its turn ended, it was idle, or computer use was turned
    /// off.
    Released,
    /// The member stopped its computer use.
    StoppedByUser,
}

/// A change of a thread's hold on its node's desktop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CuaLeaseEvent {
    pub thread_id: ThreadId,
    #[serde(flatten)]
    pub state: CuaLeaseState,
    pub at: Millis,
    /// The machine whose desktop it is, when that is not the thread's own
    /// ([`crate::remote_cua`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// That machine's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

/// What the member asks of a node's computer use ([`crate::wire::HubFrame::Cua`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum CuaControl {
    /// Restart the embedded daemon: a new generation, so permissions the
    /// OS granted since are read afresh.
    Restart,
    /// Stop one thread's computer use now: its call in flight is refused
    /// and its lease (or its place in the queue) let go.
    StopThread { thread: ThreadId },
    /// Let the desktop go, whoever holds it: as [`Self::StopThread`] for
    /// the holder.
    ReleaseLease,
    /// Say the status again, permissions read afresh: the node's own probe
    /// of the OS, whether or not computer use is on or its driver runs.
    Refresh,
    /// Open one permission's own pane of the system's settings on the
    /// node's machine ([`permission`]).
    OpenPermissionSettings { permission: String },
    /// Raise the system's own question for one permission on the node's
    /// machine, where there is one (macOS Automation, Accessibility and
    /// Screen Recording; the Wayland portal's screen and input grant).
    RequestPermission { permission: String },
}

impl CuaControl {
    /// Whether the hub keeps it for a node that is away, to give it when
    /// it is back: a restart, a release and a stop. A fresh look or a pane
    /// opened hours later would mean nothing, so those are dropped.
    pub fn kept_while_away(&self) -> bool {
        matches!(self, CuaControl::Restart | CuaControl::StopThread { .. } | CuaControl::ReleaseLease)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_on_and_old_rows_read_as_the_defaults() {
        let d = ComputerUseSettings::default();
        assert!(d.enabled && d.pip_enabled && d.cursor_highlight && !d.auto_minimize_pip_on_idle);
        assert_eq!(d.pip_fps, PIP_FPS_DEFAULT);
        let old: ComputerUseSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(old, d);
        assert!(old.remote_enabled && old.takes_remote(), "an old row takes remote calls while on");
        let local: ComputerUseSettings = serde_json::from_str(r#"{"remote_enabled":false}"#).unwrap();
        assert!(local.enabled && !local.takes_remote());
        let off: ComputerUseSettings = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
        assert!(!off.takes_remote(), "off is off for every place");
        assert!(!off.enabled && off.pip_enabled);
        assert!(!off.streams_pip());
        let round: ComputerUseSettings = serde_json::from_value(serde_json::to_value(d).unwrap()).unwrap();
        assert_eq!(round, d);
    }

    /// The part an agent is told to raise is one `ask_raise` takes as it
    /// is, naming the machine and the permissions only when given.
    #[test]
    fn the_ask_part_is_one_ask_raise_takes() {
        let node: NodeId = "nod_01J0000000000000000000TEST".parse().unwrap();
        let lacking = [permission::SCREEN_RECORDING.to_owned()];
        for (permissions, on) in [(&[][..], None), (&lacking[..], Some(&node))] {
            let part = ask_part(permissions, on);
            let raised: crate::ask::NewPart = serde_json::from_value(part.clone()).unwrap();
            assert!(crate::ask::check_parts(&[raised]).is_empty(), "{part}");
            assert_eq!(part.get("node").is_some(), on.is_some(), "{part}");
            assert_eq!(part.get("permissions").is_some(), !permissions.is_empty(), "{part}");
        }
        let said = ask_guidance(&[], Some(&node), true);
        assert!(said.contains(&ask_part(&[], Some(&node)).to_string()) && !said.contains("Add `node`"), "{said}");
        assert!(ask_guidance(&[], None, true).contains("Add `node`: that machine's node id."));
        assert!(!ask_guidance(&[], None, false).contains("Add `node`"));
    }

    /// Only the required permissions reported not granted are lacking:
    /// never one waiting for a restart, unknown, or not one an ask names.
    #[test]
    fn lacking_is_the_required_ones_not_granted() {
        use CuaPermissionState::*;
        let required = |name: &str, state| CuaPermission { required: true, ..CuaPermission::new(name, state) };
        let permissions = CuaPermissions {
            items: vec![
                required(permission::ACCESSIBILITY, Granted),
                required(permission::SCREEN_RECORDING, Denied),
                required(permission::DESKTOP_SESSION, RestartRequired),
                required(permission::SCREEN_AND_INPUT, Unknown),
                CuaPermission::new(permission::AUTOMATION, Denied),
                required("camera", Denied),
            ],
            checked_at: Some(1),
            ..CuaPermissions::default()
        };
        assert_eq!(permissions.lacking(), [permission::SCREEN_RECORDING]);
        assert!(CuaPermissions::default().lacking().is_empty());
    }

    #[test]
    fn computer_uses_name_and_every_name_like_it_are_its_own() {
        for name in ["pill_cua", "PILL_CUA", " pill_cua_x ", "pill_cuax", "pill-cua", "Pill-Cua-2"] {
            assert!(computer_use_name(name), "{name}");
        }
        for name in ["pill", "github", "cua", "my_pill_cua"] {
            assert!(!computer_use_name(name), "{name}");
        }
    }

    #[test]
    fn fps_is_bounded() {
        for fps in PIP_FPS_MIN..=PIP_FPS_MAX {
            assert!(ComputerUseSettings { pip_fps: fps, ..Default::default() }.check().is_ok());
        }
        assert!(ComputerUseSettings { pip_fps: 0, ..Default::default() }.check().is_err());
        assert!(ComputerUseSettings { pip_fps: 6, ..Default::default() }.check().is_err());
        assert_eq!(ComputerUseSettings { pip_fps: 9, ..Default::default() }.fps(), PIP_FPS_MAX);
    }

    #[test]
    fn tools_have_kinds() {
        assert_eq!(CuaActionKind::of_tool("click"), CuaActionKind::Click);
        assert_eq!(CuaActionKind::of_tool("browser_click"), CuaActionKind::Click);
        assert_eq!(CuaActionKind::of_tool("type_text"), CuaActionKind::TypeText);
        assert_eq!(CuaActionKind::of_tool("get_window_state"), CuaActionKind::Snapshot);
        assert_eq!(CuaActionKind::of_tool("get_desktop_state"), CuaActionKind::Screenshot);
        assert_eq!(CuaActionKind::of_tool("health_report"), CuaActionKind::Other);
        assert!(CuaActionKind::Click.acts() && !CuaActionKind::Snapshot.acts());
    }

    #[test]
    fn a_packed_call_has_the_kind_of_what_it_was_given() {
        use serde_json::json;
        use CuaActionKind as K;
        for (tool, args, kind, acts) in [
            ("apps", json!({}), K::Snapshot, false),
            ("apps", json!({ "select": null }), K::Snapshot, false),
            ("apps", json!({ "select": 42 }), K::FocusApp, true),
            (" Apps ", json!({ "launch": "Notes" }), K::FocusApp, true),
            ("computer", json!({}), K::Snapshot, false),
            ("computer", json!({ "window": 7, "query": "Save" }), K::Snapshot, false),
            ("computer", json!({ "actions": [] }), K::Snapshot, false),
            ("computer", json!({ "stop": true }), K::Other, false),
            ("computer", json!({ "view": 1, "actions": [{ "click": { "row": 1 } }] }), K::Click, true),
            ("computer", json!({ "actions": [{ "type": { "row": 1, "value": "x" } }] }), K::TypeText, true),
            ("computer", json!({ "actions": [{ "key": "enter" }] }), K::Hotkey, true),
            ("computer", json!({ "actions": [{ "key": "tab" }, { "insert": "x" }] }), K::Click, true),
            ("computer", json!({ "actions": "[]" }), K::Click, true),
            ("browser", json!({}), K::Snapshot, false),
            ("browser", json!({ "query": "Save", "steps": [] }), K::Snapshot, false),
            ("browser", json!({ "profile": "existing" }), K::Snapshot, false),
            ("browser", json!({ "profile": "isolated" }), K::FocusApp, true),
            ("browser", json!({ "profile": "isolated:work" }), K::FocusApp, true),
            ("browser", json!({ "steps": [{ "navigate": "https://example.com" }] }), K::FocusApp, true),
            ("browser", json!({ "steps": [{ "type": { "text": "x" } }] }), K::TypeText, true),
            ("browser", json!({ "steps": [{ "eval": "1" }, { "eval": "2" }] }), K::FocusApp, true),
        ] {
            assert_eq!(CuaActionKind::of_call(tool, &args), kind, "{tool} {args}");
            assert_eq!(CuaActionKind::acts_for_call(tool, &args), acts, "{tool} {args}");
        }
        // Every other tool as before, whatever it was given.
        for tool in ["click", "run_steps", "get_window_state", "health_report"] {
            assert_eq!(CuaActionKind::of_call(tool, &json!({ "stop": true })), CuaActionKind::of_tool(tool), "{tool}");
            assert_eq!(CuaActionKind::acts_for_call(tool, &json!({})), CuaActionKind::acts_for(tool), "{tool}");
        }
        assert!(packed_tool(" Computer ") && !packed_tool("computer_use") && !packed_tool("browser_click"));
    }

    #[test]
    fn mouse_buttons_and_drags_are_actions() {
        for (tool, kind) in [
            ("mouse_button_down", CuaActionKind::Click),
            ("mouse_button_up", CuaActionKind::Click),
            (" Mouse_Button_Up ", CuaActionKind::Click),
            ("mouse_drag", CuaActionKind::Drag),
            ("parallel_mouse_drag", CuaActionKind::Drag),
            ("PARALLEL_MOUSE_DRAG", CuaActionKind::Drag),
        ] {
            assert_eq!(CuaActionKind::of_tool(tool), kind, "{tool}");
            assert!(CuaActionKind::of_tool(tool).acts(), "{tool} changes the screen: a fresh live frame after it");
        }
    }

    #[test]
    fn batches_act_but_keep_a_kind_old_readers_know() {
        for tool in ["run_steps", "run_script", " Run_Steps ", "RUN_SCRIPT"] {
            assert!(CuaActionKind::is_batch(tool), "{tool}");
            assert!(CuaActionKind::acts_for(tool), "{tool} may change the screen: a fresh live frame after it");
            assert_eq!(CuaActionKind::of_tool(tool), CuaActionKind::Other, "{tool}: no kind an older reader would refuse");
        }
        assert!(CuaActionKind::acts_for("click"));
        assert!(!CuaActionKind::acts_for("get_window_state"));
        assert!(!CuaActionKind::acts_for("health_report"));
        assert!(!CuaActionKind::is_batch("run_command"));
    }

    #[test]
    fn lease_and_control_wire_shapes() {
        let thread: ThreadId = "thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap();
        let queued = CuaLeaseEvent { thread_id: thread.clone(), state: CuaLeaseState::Queued { position: 2, holder_thread_id: thread.clone() }, at: 5, node: None, machine: None };
        let json = serde_json::to_value(&queued).unwrap();
        assert_eq!(json["state"], "queued");
        assert_eq!(json["position"], 2);
        assert_eq!(serde_json::from_value::<CuaLeaseEvent>(json).unwrap(), queued);
        let stop = serde_json::to_value(CuaControl::StopThread { thread: thread.clone() }).unwrap();
        assert_eq!(stop["do"], "stop_thread");
        assert_eq!(serde_json::to_value(CuaControl::Restart).unwrap(), serde_json::json!({ "do": "restart" }));
    }

    #[test]
    fn status_reads_from_an_empty_object() {
        let status: ComputerUseStatus = serde_json::from_str(r#"{"available":true}"#).unwrap();
        assert!(status.usable() && !status.running && status.generation == 0);
        assert!(!status.permissions.all_granted());
        let perms = CuaPermissions {
            items: vec![
                CuaPermission::new("accessibility", CuaPermissionState::Granted),
                CuaPermission::new("screen_recording", CuaPermissionState::Granted),
            ],
            ..Default::default()
        };
        assert!(perms.all_granted());
        assert_eq!(status.host_app_name, None);
        let checked = |at| ComputerUseStatus { permissions: CuaPermissions { checked_at: Some(at), ..perms.clone() }, ..status.clone() };
        assert!(checked(1).same_but_when(&checked(2)), "only when it was checked differs");
        assert!(!checked(1).same_but_when(&ComputerUseStatus { running: true, ..checked(1) }));
    }

    #[test]
    fn only_required_permissions_count_and_a_restart_is_not_ready() {
        let item = |name: &str, state, required| CuaPermission { required, ..CuaPermission::new(name, state) };
        let mut perms = CuaPermissions {
            items: vec![
                item(permission::ACCESSIBILITY, CuaPermissionState::Granted, true),
                item(permission::SCREEN_RECORDING, CuaPermissionState::Granted, true),
                item(permission::AUTOMATION, CuaPermissionState::Denied, false),
                item(permission::FULL_DISK_ACCESS, CuaPermissionState::Denied, false),
            ],
            checked_at: Some(1),
            ..Default::default()
        };
        assert!(perms.all_required_granted(), "Full Disk Access and Automation never count");
        assert!(!perms.all_granted());
        perms.items[1].state = CuaPermissionState::RestartRequired;
        assert!(!perms.all_required_granted() && perms.restart_required());
        perms.items[1].state = CuaPermissionState::Granted;
        perms.checked_at = None;
        assert!(!perms.all_required_granted(), "nothing known yet is not ready");
        for name in permission::ALL {
            assert!(permission::known(name));
        }
        assert!(!permission::known("camera"));
    }

    #[test]
    fn new_wire_reads_old_and_old_wire_reads_new() {
        // An item from before the metadata reads with none of it.
        let old: CuaPermission = serde_json::from_str(r#"{"name":"accessibility","state":"granted"}"#).unwrap();
        assert_eq!(old, CuaPermission::new("accessibility", CuaPermissionState::Granted));
        assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({ "name": "accessibility", "state": "granted" }), "nothing said that is not set");
        // A state this build does not know is Unknown, never a lost report.
        let newer: CuaPermission = serde_json::from_str(r#"{"name":"x","state":"something_newer"}"#).unwrap();
        assert_eq!(newer.state, CuaPermissionState::Unknown);
        for (state, word) in [(CuaPermissionState::RestartRequired, "restart_required"), (CuaPermissionState::NotFound, "not_found"), (CuaPermissionState::Unavailable, "unavailable")] {
            assert_eq!(serde_json::to_value(state).unwrap(), word);
            assert_eq!(serde_json::from_value::<CuaPermissionState>(serde_json::json!(word)).unwrap(), state);
        }
        let full = CuaPermission { required: true, asked: Some(false), can_request: true, can_open_settings: true, found: Some("wayland".into()), detail: Some("d".into()), ..CuaPermission::new("automation", CuaPermissionState::Denied) };
        assert_eq!(serde_json::from_value::<CuaPermission>(serde_json::to_value(&full).unwrap()).unwrap(), full);
        let kind: CuaErrorKind = serde_json::from_str(r#""a_newer_kind""#).unwrap();
        assert_eq!(kind, CuaErrorKind::Other);
        assert_eq!(serde_json::to_value(CuaErrorKind::MissingPermission).unwrap(), "missing_permission");
        // `disabled` is new: said as such, and every kind said before it
        // still reads as it did.
        assert_eq!(serde_json::to_value(CuaErrorKind::Disabled).unwrap(), "disabled");
        for (said, kind) in [
            ("missing_permission", CuaErrorKind::MissingPermission),
            ("unavailable", CuaErrorKind::Unavailable),
            ("stopped", CuaErrorKind::Stopped),
            ("other", CuaErrorKind::Other),
            ("disabled", CuaErrorKind::Disabled),
        ] {
            assert_eq!(serde_json::from_value::<CuaErrorKind>(serde_json::json!(said)).unwrap(), kind, "{said}");
        }
        // An action kept before `disabled` existed reads unchanged, and one
        // with it round-trips.
        let kept = serde_json::json!({
            "action_id": "cua_1", "thread_id": "thr_01M9WW457GA1Z74QN80R4CKH0K", "tool": "click", "kind": "click",
            "summary": "Clicked", "status": "failed", "started_at": 1, "error_kind": "unavailable"
        });
        let action: CuaActionEvent = serde_json::from_value(kept.clone()).unwrap();
        assert_eq!(action.error_kind, Some(CuaErrorKind::Unavailable));
        let off = CuaActionEvent { error_kind: Some(CuaErrorKind::Disabled), ..action };
        let said = serde_json::to_value(&off).unwrap();
        assert_eq!(said["error_kind"], "disabled");
        assert_eq!(serde_json::from_value::<CuaActionEvent>(said).unwrap(), off);
    }

    #[test]
    fn permission_controls_and_what_is_kept_for_a_node_away() {
        let open = CuaControl::OpenPermissionSettings { permission: "screen_recording".into() };
        assert_eq!(serde_json::to_value(&open).unwrap(), serde_json::json!({ "do": "open_permission_settings", "permission": "screen_recording" }));
        let ask = CuaControl::RequestPermission { permission: "automation".into() };
        assert_eq!(serde_json::to_value(&ask).unwrap(), serde_json::json!({ "do": "request_permission", "permission": "automation" }));
        assert!(CuaControl::Restart.kept_while_away() && CuaControl::ReleaseLease.kept_while_away());
        assert!(!CuaControl::Refresh.kept_while_away() && !open.kept_while_away() && !ask.kept_while_away());
    }
}
