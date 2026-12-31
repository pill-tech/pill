//! A vaulted login's field typed by computer use
//! ([`VaultLoginCuaTarget`]): into a native app, or the system's own prompt,
//! as the hub's order names it, where no page takes it.
//!
//! The hub weighed who may use the login; this node holds the rest of what a
//! thread's own `pill_cua` call is held to: computer use on, the thread not
//! stopped, one thread at the desktop at a time ([`super::lease`]), the
//! step said in its list. The lease is taken again by the thread that holds
//! it already, at once: an agent that drives the desktop asks for the fill
//! in the middle of doing so.
//!
//! **Where it goes**: an agent sees a window's fields by their names (the
//! driver's `computer`), never by a handle, and a click of its own may be
//! refused and leave the focus where it was. So a field named
//! ([`VaultLoginCuaTarget::control`]) is looked for in a read of the window
//! made for this alone, and typed into by that read's own handle; and a
//! password goes to the window's one password field where none is named
//! ([`field_in`]). It is typed into no field that shows what it holds, and
//! nowhere on a guess: a window that could not be read whole, or that has no
//! such field, takes none. What has the focus takes it only where the order
//! says so ([`VaultLoginCuaTarget::focused`]): a terminal, the system's own
//! prompt. That is by real keys alone ([`arguments_of`]): what the driver
//! types behind other windows goes, on some systems, to the first field it
//! finds there instead.
//!
//! **The value** goes to the driver over the node's own line to it
//! ([`super::supervisor::CuaSupervisor::observer_started`]), never through
//! an agent's. It is written once, into a buffer wiped when dropped
//! ([`super::mcp::McpClient::request_secret`]), never into a [`Value`]. What
//! is said of the step ([`CuaActionEvent`]) is a fixed line; so is every
//! reason given back ([`FillError`]): never the value, its length, the
//! login's name, nor anything the driver said, which may repeat what it was
//! given and is wiped once read, with the line it came on.
//!
//! **What counts**: what is refused before the driver is given the value,
//! or by the driver having typed none of it, is one of
//! [`pill_proto::vault::PRE_ENTRY_FILL_ERRORS`]; anything else that is not a
//! plain yes may have typed some of it, and is one of
//! [`pill_proto::vault::CHARGED_FILL_ERRORS`]. A yes the driver could not
//! check is one still, for it can read no password back; one it doubts, or
//! after which it saw the field unchanged, is not ([`doubted`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use pill_proto::cua::{CuaActionEvent, CuaActionKind, CuaActionStatus, CuaErrorKind, CuaPermissionState, permission};
use pill_proto::vault::{CuaDeliveryMode, LoginField, VaultLoginCuaTarget};
use pill_proto::ThreadId;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::lease::LeaseError;
use super::mcp::{McpClient, McpError};
use super::{CallGuard, CuaRuntime, Sent, about_access, busy_refusal, locked, stopped, BUSY_ASKS};
use crate::node::now_ms;
use crate::vault_fill::FillError;

/// The step's tool, as the thread's list says it: the one the agent called.
const TOOL: &str = "secret_login_fill";
/// What of a fill's time is the driver's to type in: nothing is sent later
/// than this before the end, so a desktop that was long in coming is said
/// to have been busy, never a typing cut short.
const TYPE_LEAST: Duration = Duration::from_secs(4);
/// The turn's mark of a thread that has none here ([`Visit`]).
const VISIT: i64 = i64::MIN;

/// What fills through computer use keep on a node.
#[derive(Default)]
pub struct SecretFills {
    /// The fills under way of each thread this node knows no turn of.
    visits: Mutex<HashMap<ThreadId, u32>>,
}

/// A thread with no turn known here, while a fill of its is under way: one
/// of another place's that has made no call of its own on this desktop yet.
/// It counts as driving meanwhile, or the sweep would take the desktop from
/// it; as its last fill ends it lets go, for no end of a turn will be told
/// here.
struct Visit<'a> {
    runtime: &'a CuaRuntime,
    thread: ThreadId,
}

impl<'a> Visit<'a> {
    fn of(runtime: &'a CuaRuntime, thread: &ThreadId) -> Option<Visit<'a>> {
        let mut visits = locked(&runtime.secret_fills.visits);
        if !visits.contains_key(thread) {
            if runtime.turn_running(thread) {
                return None;
            }
            runtime.remote.begin(thread, VISIT);
        }
        *visits.entry(thread.clone()).or_default() += 1;
        Some(Visit { runtime, thread: thread.clone() })
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        // Held to the end: another fill of the thread's begins its visit
        // before this one's end, or after it.
        let mut visits = locked(&self.runtime.secret_fills.visits);
        let left = visits.get(&self.thread).copied().unwrap_or(0).saturating_sub(1);
        if left > 0 {
            visits.insert(self.thread.clone(), left);
            return;
        }
        visits.remove(&self.thread);
        // A call of its own came meanwhile: the hub says its turn's end, as
        // any's.
        if self.runtime.remote.turn_mark(&self.thread) == Some(VISIT) {
            self.runtime.remote_turn_ended(&self.thread);
        }
    }
}

/// What a step that typed `field` is said as.
fn summary_of(field: LoginField) -> &'static str {
    match field {
        LoginField::Password => "Filled vaulted password",
        LoginField::Username => "Filled vaulted username",
        LoginField::Totp => "Filled vaulted code",
        LoginField::Unknown => "Filled vaulted field",
    }
}

/// What a fill asks of the window it names, to find its field in: every
/// control of it, and no picture.
pub(super) fn look_of(pid: u32, window: u64) -> Value {
    json!({ "name": "get_window_state", "arguments": { "pid": pid, "window_id": window, "full_output": true, "include_screenshot": false } })
}

/// The handle of the field a login's `field` goes into, among the controls a
/// `read` of its window tells: the one named `control`, by the name (or the
/// placeholder) people see; where none is named, the window's one password
/// field. A password's is one that hides what it holds, named or not. Refused
/// where there is none, where several could be it, and
/// ([`FillError::CuaUnread`]) where the window was not read whole: one that is
/// missing from it, or a second, would not show.
fn field_in(read: &Value, control: Option<&str>, field: LoginField) -> Result<String, FillError> {
    let said = &read["structuredContent"];
    if said["truncated"] == json!(true) || said["degraded"] == json!(true) {
        return Err(FillError::CuaUnread);
    }
    let elements: Vec<&Value> = said["elements"].as_array().ok_or(FillError::CuaUnread)?.iter().filter(|element| takes_text(element)).collect();
    let mut found = match control.map(|name| name.trim().to_lowercase()) {
        Some(name) if name.is_empty() => return Err(FillError::CuaBadTarget),
        Some(name) => {
            let named = |element: &&Value, key: &str| element[key].as_str().is_some_and(|said| said.trim().to_lowercase() == name);
            let by = |key: &str| elements.iter().copied().filter(|element| named(element, key)).collect::<Vec<_>>();
            Some(by("label")).filter(|found| !found.is_empty()).unwrap_or_else(|| by("placeholder"))
        }
        None => elements.iter().copied().filter(|element| hides(element)).collect(),
    };
    // Two of one name, one of them for passwords: each its own.
    if found.len() > 1 && control.is_some() {
        found.retain(|element| hides(element) == (field == LoginField::Password));
    }
    match found[..] {
        [one] if field != LoginField::Password || hides(one) => one["element_token"].as_str().map(str::to_owned).ok_or(FillError::CuaBadTarget),
        _ => Err(FillError::CuaBadTarget),
    }
}

/// Whether an order names what it is typed into one way, and a password's
/// says where it goes: a window to look for its field in, or `focused`. The
/// hub refuses the rest first, with more to say.
fn names_its_place(target: &VaultLoginCuaTarget, field: LoginField) -> bool {
    let window = target.pid.is_some() && target.window_id.is_some();
    if target.window_id.is_some() && target.pid.is_none() {
        return false;
    }
    if target.focused {
        return target.control.is_none() && target.delivery_mode != Some(CuaDeliveryMode::Background);
    }
    window || target.control.is_none() && field != LoginField::Password
}

/// A role of any platform's as one word: `AXTextField`, `password text`.
fn role_of(said: &Value) -> String {
    let role: String = said.as_str().unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).collect();
    let role = role.to_ascii_lowercase();
    role.strip_prefix("ax").unwrap_or(&role).to_owned()
}

/// Whether text is typed into this control (the driver's own list of them).
fn takes_text(element: &Value) -> bool {
    hides(element) || matches!(role_of(&element["role"]).as_str(), "textfield" | "textarea" | "textbox" | "edit" | "entry" | "input" | "searchfield" | "text" | "combobox")
}

/// Whether this control is a password's: it shows none of what it holds.
fn hides(element: &Value) -> bool {
    element["is_password"] == json!(true) || [&element["role"], &element["subrole"]].into_iter().any(|said| matches!(role_of(said).as_str(), "securetextfield" | "passwordtext"))
}

/// `type_text`'s arguments but the text: the one field found, by its handle
/// `token` alone (its window is the handle's own, and the driver refuses
/// both); else the window or the app named; else what is in front. What has
/// the focus in a window or an app is typed to by real keys, the window
/// brought to the front for them: only those go where the focus is on every
/// system.
fn arguments_of(target: &VaultLoginCuaTarget, token: Option<&str>) -> Value {
    let mut args = match (token, target.pid, target.window_id) {
        (Some(token), Some(pid), _) => json!({ "element_token": token, "pid": pid }),
        (_, Some(pid), Some(window)) => json!({ "pid": pid, "window_id": window }),
        (_, Some(pid), None) => json!({ "pid": pid }),
        (_, None, _) => json!({ "scope": "desktop" }),
    };
    args["literal"] = json!(true);
    let in_front = (target.focused && target.pid.is_some()).then_some(CuaDeliveryMode::Foreground);
    if let Some(mode) = target.delivery_mode.or(in_front) {
        args["delivery_mode"] = json!(mode.as_str());
    }
    args
}

/// `type_text`'s params with `text` in them, in a buffer wiped when dropped
/// and sized at once, so no part of the text is left behind as it grows.
pub(super) fn params_of(text: &str, rest: &Value) -> Option<Zeroizing<String>> {
    // At most `\u00XX` for each byte, and its quotes.
    let mut quoted = Zeroizing::new(Vec::with_capacity(text.len() * 6 + 2));
    serde_json::to_writer(&mut *quoted, text).ok()?;
    let quoted = std::str::from_utf8(&quoted).ok()?;
    let rest = rest.to_string();
    let rest = rest.strip_prefix('{').filter(|rest| *rest != "}")?;
    let mut params = Zeroizing::new(String::with_capacity(quoted.len() + rest.len() + 64));
    params.push_str(r#"{"name":"type_text","arguments":{"text":"#);
    params.push_str(quoted);
    params.push(',');
    params.push_str(rest);
    params.push('}');
    Some(params)
}

/// The driver's own codes for a step it refused before it typed anything.
const REFUSED_FIRST: [&str; 8] = [
    "target_focus_unconfirmed",
    "stale_revision",
    "invalid_element_token",
    "stale_element_token",
    "window_not_found",
    "window_id_not_found",
    "window_owner_pid_mismatch",
    "screen_locked",
];

/// Its code for a window that takes no typing from behind, refused as early:
/// it asks for the same again in front.
const REFUSED_BEHIND: &str = "background_unavailable";

/// Why the driver did not type it, from what it `said` and whether it says
/// itself that it `refused` it, or that it may have been `typed` in part:
/// given back only on its word that nothing was typed.
fn refusal_of(said: &str, refused: bool, typed: bool) -> FillError {
    if typed {
        return FillError::CuaRefused;
    }
    let said = Zeroizing::new(said.to_ascii_lowercase());
    if about_access(&said) {
        return FillError::CuaPermissionDenied;
    }
    let words = || said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    if words().any(|word| word == REFUSED_BEHIND) {
        return FillError::CuaBehind;
    }
    if refused || words().any(|word| REFUSED_FIRST.contains(&word)) { FillError::CuaBadTarget } else { FillError::CuaRefused }
}

/// `said` without `text`, as it is or as JSON writes it. With none, `said`.
fn without(said: String, text: &str) -> Zeroizing<String> {
    let said = Zeroizing::new(said);
    if text.is_empty() {
        return said;
    }
    let written = Zeroizing::new(serde_json::to_string(text).unwrap_or_default());
    let written = written.get(1..written.len().saturating_sub(1)).unwrap_or_default();
    // The longer first: the other may be a part of it.
    let said = if written.is_empty() || written == text { said } else { Zeroizing::new(said.replace(written, " ")) };
    Zeroizing::new(said.replace(text, " "))
}

/// Whether the driver, saying it sent the text, doubts that it is in the
/// field (cua-driver 0.87.0's `type_text`). Its `effect` says so itself where
/// it read another value back (`suspected_noop`, on Linux) or sent a part
/// (`partial`). `unverifiable` is all it says of a password that went in, for
/// none can be read back, of keys sent to the front, and of text sent behind
/// other windows; but on Windows of a field it read and saw unchanged too,
/// which only its words tell apart. A `field` that shows its text is doubted
/// also where it changed to something else: one that hides it reads as its
/// dots. Words that `text` itself brought in only ever add a doubt.
fn doubted(result: &Value, field: LoginField) -> bool {
    let effect = |of: &str| result["structuredContent"]["effect"] == json!(of);
    if effect("suspected_noop") || effect("partial") {
        return true;
    }
    let blocks = result["content"].as_array().into_iter().flatten().filter_map(|block| block["text"].as_str());
    let mut said = blocks.chain(result["structuredContent"]["summary"].as_str());
    effect("unverifiable") && said.any(|said| said.contains("value is unchanged") || field != LoginField::Password && said.contains("did not contain the requested text"))
}

/// How the driver's `answer` to a fill of `text`, a login's `field`, reads.
/// What it says is looked through for its codes alone, `text` taken out of it
/// first (it may repeat what it was given), and wiped.
fn outcome(answer: Result<Value, McpError>, field: LoginField, text: &str) -> Result<(), FillError> {
    // A code that a short `text` cuts in two reads as none, which counts.
    match answer {
        Ok(mut result) => {
            let is = |key: &str, of: &[&str]| result["structuredContent"][key].as_str().is_some_and(|said| of.contains(&said));
            let refused = is("effect", &["refused"]) || is("status", &["refused"]);
            // Its code may be one of those it refuses with before it types.
            let typed = is("effect", &["unverifiable", "suspected_noop", "partial", "indeterminate"]);
            let failed = result["isError"] == json!(true);
            let done = if failed || refused {
                Err(refusal_of(&without(result.to_string(), text), refused, typed))
            } else if doubted(&result, field) {
                Err(FillError::CuaRefused)
            } else {
                Ok(())
            };
            pill_proto::vault::wipe_json(&mut result);
            done
        }
        Err(McpError::Server { code: -32602, .. }) => Err(FillError::CuaBadTarget),
        Err(McpError::Server { mut message, .. }) => Err(refusal_of(&without(std::mem::take(&mut *message), text), false, false)),
        Err(McpError::TooLong { .. }) => Err(FillError::CuaBadTarget),
        Err(McpError::Timeout { .. }) => Err(FillError::TimedOut),
        // Stopped, or the driver went away, once it had it.
        Err(McpError::Transport(_)) => Err(FillError::CuaRefused),
    }
}

impl CuaRuntime {
    /// Types `value`, a login's `field`, into what `target` names, for
    /// `thread` (none: the owner himself, only while no thread drives), all
    /// of it within `wait`.
    pub async fn type_secret(&self, thread: Option<&ThreadId>, field: LoginField, target: &VaultLoginCuaTarget, value: &Zeroizing<String>, wait: Duration) -> Result<(), FillError> {
        let until = Instant::now() + wait;
        let ready_by = until - TYPE_LEAST.min(wait / 3);
        self.may_type(thread)?;
        if !names_its_place(target, field) {
            return Err(FillError::CuaBadTarget);
        }
        let _visit = thread.and_then(|thread| Visit::of(self, thread));
        if thread.is_some_and(|thread| self.stopped_this_turn(thread, self.turn_mark(thread))) {
            return Err(FillError::CuaStopped);
        }
        let stop = thread.map(|thread| self.stop_signal(thread));
        // Everything before the driver has it, in the time there is for it.
        let mut held = tokio::time::timeout_at(ready_by, self.desktop_for(thread, stop.as_ref())).await.map_err(|_| FillError::CuaBusy)??;
        // A password is typed as kept, spaces and all; a username or a code
        // trimmed: as into a page.
        let text = if field == LoginField::Password { value.as_str() } else { value.trim() };
        let pause = self.call_waits.grace / BUSY_ASKS;
        let mut said = false;
        let done = loop {
            // Neither a restart nor a reset ends the driver under it.
            let gate = tokio::time::timeout_at(ready_by, self.driver_gate.read()).await.map_err(|_| FillError::CuaBusy)?;
            let started = async {
                self.look_before_start().await;
                self.access_to_type()?;
                let (generation, client) = self.supervisor.observer_started().await.map_err(|_| if self.off_now() { FillError::CuaDisabled } else { FillError::NoCua })?;
                // Its own until it is typed: it takes one call at a time, and
                // no other look at the window makes the handle found an old one.
                Ok::<_, FillError>((generation, client, self.supervisor.observe().await))
            };
            let (generation, client, line) = match tokio::time::timeout_at(ready_by, started).await {
                Ok(Ok(started)) => started,
                Ok(Err(why)) => break Err(why),
                Err(_) => break Err(FillError::CuaBusy),
            };
            let mut sent = Sent { abandoned: &self.abandoned_generation, generation, answered: true };
            let found = self.find_field(&client, target, field, &mut sent, ready_by, stop.as_ref()).await;
            let params = match found {
                Ok(token) => params_of(text, &arguments_of(target, token.as_deref())),
                Err(FillError::CuaBusy) if Instant::now() + pause < ready_by => {
                    drop((sent, line, gate));
                    tokio::time::sleep(pause).await;
                    continue;
                }
                Err(why) => break Err(why),
            };
            let Some(params) = params else { break Err(FillError::CuaBadTarget) };
            // Turned off, stopped or let go while it waited: never sent.
            if self.off_now() {
                break Err(FillError::CuaDisabled);
            }
            if let (Some(thread), Some(stop)) = (thread, &stop)
                && (stop.has_changed().unwrap_or(true) || !self.lease.holds(thread))
            {
                break Err(FillError::CuaStopped);
            }
            // Taken over while it waited: a person's hands are on the field.
            if thread.is_some_and(|thread| self.lease.is_human(thread)) {
                break Err(FillError::CuaHumanInControl);
            }
            if !said && let Some(thread) = thread {
                let action = action_of(thread, field);
                self.say_action(&action);
                if let Some(held) = &mut held {
                    held.action = Some(action);
                    held.began = Instant::now();
                }
                said = true;
            }
            sent.answered = false;
            let answer = client.request_secret("tools/call", &params, until.saturating_duration_since(Instant::now()), stop_of(stop.as_ref())).await;
            sent.answered = answered(&answer);
            drop((sent, line));
            // It takes one call at a time, and ran none of this one: asked
            // again while there is time to type it whole.
            if busy_refusal(&answer).is_some() {
                if Instant::now() + pause < ready_by {
                    drop(gate);
                    tokio::time::sleep(pause).await;
                    continue;
                }
                break Err(FillError::CuaBusy);
            }
            let done = outcome(answer, field, text);
            if done.is_ok() {
                let _ = self.abandoned_generation.compare_exchange(generation, 0, Ordering::AcqRel, Ordering::Acquire);
            }
            break done;
        };
        if let Some(held) = &mut held {
            match done {
                Ok(()) => held.end(CuaActionStatus::Completed, None, None),
                Err(FillError::CuaStopped) => held.end(CuaActionStatus::Stopped, None, Some(CuaErrorKind::Stopped)),
                Err(why) => held.end(CuaActionStatus::Failed, Some(why.said()), Some(error_kind_of(why))),
            }
        }
        drop(held);
        self.pip_wake.notify_one();
        done
    }

    /// The handle of the field a fill of `field` goes into ([`field_in`]),
    /// looked for in the window it names; none where it goes to what has the
    /// focus ([`names_its_place`]). Nothing is typed yet: whatever goes wrong
    /// here is never charged.
    async fn find_field(&self, client: &Arc<McpClient>, target: &VaultLoginCuaTarget, field: LoginField, sent: &mut Sent<'_>, by: Instant, stop: Option<&watch::Receiver<u64>>) -> Result<Option<String>, FillError> {
        if target.focused || target.control.is_none() && field != LoginField::Password {
            return Ok(None);
        }
        let (Some(pid), Some(window)) = (target.pid, target.window_id) else { return Err(FillError::CuaBadTarget) };
        sent.answered = false;
        let read = client.request_until("tools/call", look_of(pid, window), by.saturating_duration_since(Instant::now()), stop_of(stop)).await;
        sent.answered = answered(&read);
        if busy_refusal(&read).is_some() {
            return Err(FillError::CuaBusy);
        }
        match read {
            Ok(read) if read["isError"] != json!(true) => field_in(&read, target.control.as_deref(), field).map(Some),
            Ok(read) if about_access(&read.to_string().to_ascii_lowercase()) => Err(FillError::CuaPermissionDenied),
            Err(McpError::Timeout { .. }) => Err(FillError::CuaBusy),
            Err(McpError::Transport(_)) if stop.is_some_and(|stop| stop.has_changed().unwrap_or(true)) => Err(FillError::CuaStopped),
            Err(McpError::Transport(_)) => Err(FillError::NoCua),
            // No window there, or none the driver could read now.
            _ => Err(FillError::CuaUnread),
        }
    }

    /// Whether anything may be typed for `thread` on this desktop, before it
    /// is waited for: as one of its own calls is refused.
    fn may_type(&self, thread: Option<&ThreadId>) -> Result<(), FillError> {
        if self.off_now() {
            return Err(FillError::CuaDisabled);
        }
        if !self.supervisor.available() {
            return Err(FillError::NoCua);
        }
        let host = self.host().ok_or(FillError::NoCua)?;
        let Some(thread) = thread else { return Ok(()) };
        if self.lease.is_human(thread) {
            return Err(FillError::CuaHumanInControl);
        }
        if host.turn_running(thread) {
            if host.desktop_refused(thread).is_some() {
                return Err(FillError::CuaDisabled);
            }
            if host.stopping(thread) {
                return Err(FillError::CuaStopped);
            }
        } else if !self.settings().remote_enabled {
            return Err(FillError::CuaDisabled);
        }
        Ok(())
    }

    /// The desktop for `thread`, once it is its turn: at once where it holds
    /// it already. The hold of it for this one step.
    async fn desktop_for(&self, thread: Option<&ThreadId>, stop: Option<&watch::Receiver<u64>>) -> Result<Option<CallGuard<'_>>, FillError> {
        let (Some(thread), Some(stop)) = (thread, stop) else {
            // The owner's own waits for no thread, and types over none.
            return if self.lease.holder().is_some() { Err(FillError::CuaBusy) } else { Ok(None) };
        };
        let acquired = tokio::select! {
            acquired = self.lease.acquire(thread, now_ms(), |change| self.say_lease(change)) => acquired,
            _ = stopped(stop.clone()) => Err(LeaseError::Stopped),
        };
        match acquired {
            Ok(_) => {
                let held = CallGuard { runtime: self, thread: thread.clone(), action: None, began: Instant::now() };
                self.publish();
                Ok(Some(held))
            }
            // Turned off while it waited, which stops every waiter.
            Err(_) if self.off_now() => Err(FillError::CuaDisabled),
            Err(LeaseError::Stopped) => Err(FillError::CuaStopped),
            Err(LeaseError::Disabled) => Err(FillError::CuaBusy),
        }
    }

    /// Refused where the last look says this machine lets nothing be typed.
    /// One not known yet is the driver's to say.
    fn access_to_type(&self) -> Result<(), FillError> {
        let permissions = self.status().permissions;
        let denied = |name| permissions.get(name).is_some_and(|item| matches!(item.state, CuaPermissionState::Denied | CuaPermissionState::NotFound | CuaPermissionState::Unavailable));
        if [permission::ACCESSIBILITY, permission::DESKTOP_SESSION, permission::SCREEN_AND_INPUT].into_iter().any(denied) { Err(FillError::CuaPermissionDenied) } else { Ok(()) }
    }
}

/// Ends as the thread whose `stop` it is is stopped; the owner's own never.
async fn stop_of(stop: Option<&watch::Receiver<u64>>) {
    match stop {
        Some(stop) => stopped(stop.clone()).await,
        None => std::future::pending().await,
    }
}

/// Whether the driver is at nothing after this: it answered, or was never
/// asked.
fn answered(answer: &Result<Value, McpError>) -> bool {
    matches!(answer, Ok(_) | Err(McpError::Server { .. } | McpError::TooLong { .. }))
}

/// The step, as `thread`'s list has it while it is typed.
fn action_of(thread: &ThreadId, field: LoginField) -> CuaActionEvent {
    CuaActionEvent {
        action_id: format!("cua_{}", uuid::Uuid::new_v4().simple()),
        thread_id: thread.clone(),
        tool: TOOL.to_owned(),
        kind: CuaActionKind::TypeText,
        summary: summary_of(field).to_owned(),
        app_name: None,
        status: CuaActionStatus::Running,
        started_at: now_ms(),
        duration_ms: None,
        coords: None,
        thumbnail_ref: None,
        error: None,
        error_kind: None,
        node: None,
        machine: None,
    }
}

fn error_kind_of(why: FillError) -> CuaErrorKind {
    match why {
        FillError::CuaPermissionDenied => CuaErrorKind::MissingPermission,
        FillError::CuaDisabled => CuaErrorKind::Disabled,
        FillError::NoCua => CuaErrorKind::Unavailable,
        FillError::CuaStopped => CuaErrorKind::Stopped,
        _ => CuaErrorKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the text holds, it is the one argument it is, and its buffer
    /// never grows (a part of it left behind would not be wiped).
    #[test]
    fn a_text_is_written_whole_into_one_buffer() {
        let rest = arguments_of(&VaultLoginCuaTarget::default(), None);
        for text in ["", "plain", "\"},{\"scope\":\"window", "\u{0}\u{1}\u{1f}\u{7f}\u{0}", "p\u{e4}ss \u{1f511}\n\t\\"] {
            let params = params_of(text, &rest).unwrap();
            let read: Value = serde_json::from_str(&params).unwrap();
            assert_eq!(read, json!({ "name": "type_text", "arguments": { "text": text, "literal": true, "scope": "desktop" } }));
            assert!(serde_json::to_string(text).unwrap().len() <= text.len() * 6 + 2, "{text:?}");
        }
    }

    /// A field is typed into by its handle alone, its window never beside it.
    #[test]
    fn what_is_typed_into_is_named_one_way() {
        let window = VaultLoginCuaTarget { pid: Some(7), window_id: Some(9), control: Some("Password".into()), ..Default::default() };
        assert_eq!(arguments_of(&window, Some("s0000002a:1")), json!({ "literal": true, "element_token": "s0000002a:1", "pid": 7 }));
        assert_eq!(arguments_of(&window, None), json!({ "literal": true, "pid": 7, "window_id": 9 }));
        // What has the focus there: by real keys, and in front of everything
        // there is no other way.
        let focused = VaultLoginCuaTarget { control: None, focused: true, ..window };
        assert_eq!(arguments_of(&focused, None), json!({ "literal": true, "pid": 7, "window_id": 9, "delivery_mode": "foreground" }));
        assert_eq!(arguments_of(&VaultLoginCuaTarget { focused: true, ..Default::default() }, None), json!({ "literal": true, "scope": "desktop" }));
    }

    /// A password's order says where it goes, or that the focus does.
    #[test]
    fn a_password_never_goes_where_nothing_says() {
        let (password, username) = (LoginField::Password, LoginField::Username);
        let desktop = VaultLoginCuaTarget::default();
        let app = VaultLoginCuaTarget { pid: Some(7), ..desktop.clone() };
        let window = VaultLoginCuaTarget { window_id: Some(9), ..app.clone() };
        for (target, alone) in [(&desktop, false), (&app, false), (&window, true)] {
            assert_eq!((names_its_place(target, password), names_its_place(target, username)), (alone, true), "{target:?}");
            let focused = VaultLoginCuaTarget { focused: true, ..target.clone() };
            assert!(names_its_place(&focused, password));
            assert!(!names_its_place(&VaultLoginCuaTarget { control: Some("P".into()), ..focused.clone() }, password), "one or the other");
            assert!(!names_its_place(&VaultLoginCuaTarget { delivery_mode: Some(CuaDeliveryMode::Background), ..focused }, password), "by real keys alone");
        }
        for of_no_window in [VaultLoginCuaTarget { control: Some("P".into()), ..app }, VaultLoginCuaTarget { window_id: Some(9), ..desktop }] {
            assert!(!names_its_place(&of_no_window, username), "{of_no_window:?}");
        }
    }

    /// The controls as the driver tells them on each platform.
    #[test]
    fn a_field_is_found_by_its_name_or_as_the_one_for_passwords() {
        let read = |elements: Value| json!({ "structuredContent": { "elements": elements } });
        let found = |elements: &Value, control: Option<&str>, field| field_in(&read(elements.clone()), control, field);
        let token = |n: u8| Ok(format!("s0000000{n}:1"));
        let (password, username, bad) = (LoginField::Password, LoginField::Username, Err(FillError::CuaBadTarget));
        let linux = json!([
            { "role": "label", "label": "Password", "element_token": "s00000009:1" },
            { "role": "text", "label": "User", "element_token": "s00000001:1" },
            { "role": "password text", "label": "Password", "element_token": "s00000002:1" },
        ]);
        let mac = json!([
            { "role": "AXTextField", "placeholder": "Name", "element_token": "s00000001:1" },
            { "role": "AXTextField", "subrole": "AXSecureTextField", "element_token": "s00000002:1" },
            { "role": "AXButton", "label": "Unlock", "element_token": "s00000003:1" },
        ]);
        let windows = json!([
            { "role": "Edit", "label": "PIN", "is_password": false, "element_token": "s00000001:1" },
            { "role": "Edit", "label": "PIN", "is_password": true, "element_token": "s00000002:1" },
        ]);
        for elements in [&linux, &mac, &windows] {
            assert_eq!(found(elements, None, password), token(2), "{elements}");
            for nowhere in ["Elsewhere", "", " \t"] {
                assert_eq!((found(elements, Some(nowhere), password), found(elements, Some(nowhere), username)), (bad.clone(), bad.clone()), "{nowhere:?}");
            }
        }
        assert_eq!((found(&linux, Some(" user "), username), found(&linux, Some("password"), password)), (token(1), token(2)));
        assert_eq!((found(&mac, Some("name"), username), found(&mac, Some("Unlock"), password)), (token(1), bad.clone()), "never a button");
        assert_eq!((found(&windows, Some("PIN"), username), found(&windows, Some("PIN"), password)), (token(1), token(2)));
        // One that shows what is typed takes no password, though named.
        assert_eq!((found(&linux, Some("User"), password), found(&mac, Some("Name"), password)), (bad.clone(), bad.clone()));
        let two = json!([{ "role": "password text", "label": "New", "element_token": "s00000001:1" }, { "role": "password text", "label": "Again", "element_token": "s00000002:1" }]);
        assert_eq!((found(&two, None, password), found(&two, Some("Again"), password)), (bad.clone(), token(2)), "which of two is never guessed");
        let shown = json!([{ "role": "AXTextField", "label": "Email", "element_token": "s00000001:1" }]);
        assert_eq!((found(&json!([]), None, password), found(&shown, None, password)), (bad.clone(), bad.clone()), "never what has the focus instead");
        assert_eq!(found(&json!([{ "role": "password text", "label": "P" }]), Some("P"), password), bad, "one with no handle");
        // Not read whole, it may lack the field meant, or a second.
        let (whole, unread) = (read(linux), Err(FillError::CuaUnread));
        assert_eq!(field_in(&whole, None, password), token(2));
        for cut in ["truncated", "degraded"] {
            let mut part = whole.clone();
            part["structuredContent"][cut] = json!(true);
            for named in [None, Some("Password")] {
                assert_eq!(field_in(&part, named, password), unread, "{cut} {named:?}");
            }
            assert_eq!(field_in(&part, Some("User"), username), unread);
            part["structuredContent"][cut] = json!(false);
            assert_eq!(field_in(&part, None, password), token(2));
        }
        for none in [json!({}), json!({ "structuredContent": {} }), json!({ "structuredContent": { "elements": null } }), json!({ "structuredContent": { "elements": {} } })] {
            assert_eq!((field_in(&none, None, password), field_in(&none, Some("User"), username)), (unread.clone(), unread.clone()), "{none}");
        }
    }

    /// cua-driver 0.87.0's own answers to `type_text`, as its MCP line says
    /// them (its `structuredContent` a closed `ActionResult`), on each system.
    #[test]
    fn a_yes_the_driver_doubts_is_none() {
        let answer = |effect: &str, said: &str| json!({ "content": [{ "type": "text", "text": said }], "structuredContent": { "effect": effect, "route": "accessibility", "summary": said } });
        let read = |result: Value, field| outcome(Ok(result), field, "hunter2-window");
        let (password, username, refused) = (LoginField::Password, LoginField::Username, Err(FillError::CuaRefused));
        // Sent, and nothing to check it by: how every password goes in.
        for blind in [
            "Sent (unverified) 14 character(s) (via targeted AT-SPI); the element value could not be read back. Confirm with get_window_state before retrying.",
            "Typed text into the focused desktop application.",
            "Typed 14 character(s) as real key events (delivery_mode=foreground, focus_after=target); unconfirmed. Check the image.",
            "\u{1f4e8} Accepted (verification pending) 14 char(s) on pid 7 via UIA ValuePattern (element_index=[1]; verify: pending). \u{2014} the provider may publish its new value only after this call returns. Take a fresh snapshot before retrying.",
            "\u{1f4e8} Sent 14 char(s) to pid 7 via PostMessage (0ms delay; not verified \u{2014} could not read the focused field back, e.g. the target isn't foreground or exposes no ValuePattern). If it didn't land, retry with delivery_mode:\"foreground\".",
            "\u{1f4e8} Sent (unverified) 14 char(s). \u{2014} driver could not confirm the text landed; verify via screenshot, and re-call with delivery_mode:\"foreground\" if it didn't.",
        ] {
            assert_eq!((read(answer("unverifiable", blind), password), read(answer("unverifiable", blind), username)), (Ok(()), Ok(())), "{blind}");
        }
        assert_eq!(read(answer("confirmed", "Typed 5 character(s) into element [0] (via targeted AT-SPI); it reads back 'alice'."), username), Ok(()));
        // Read back, and not there.
        let unchanged = "\u{1f4e8} Sent 14 char(s) to pid 7 via PostMessage, but the focused field's value is unchanged: the text was dropped, or it replaced an identical selection. Take a fresh snapshot before retrying; if it did not land, retry with delivery_mode:\"foreground\".";
        let other = "\u{1f4e8} Sent 14 char(s) to pid 7 via PostMessage, but the focused field's value did not contain the requested text after dispatch \u{2014} delivery was incomplete or dropped (e.g. a VCL/LibreOffice grid not in cell-edit mode). Retry with delivery_mode:\"foreground\".";
        assert_eq!((read(answer("unverifiable", unchanged), password), read(answer("unverifiable", unchanged), username)), (refused, refused));
        assert_eq!((read(answer("unverifiable", other), password), read(answer("unverifiable", other), username)), (Ok(()), refused), "a password's field reads as its dots");
        let mut summary_alone = answer("unverifiable", unchanged);
        summary_alone["content"] = json!([]);
        assert_eq!(read(summary_alone, password), refused);
        for effect in ["suspected_noop", "partial"] {
            assert_eq!(read(answer(effect, "AT-SPI accepted 14 character(s) (via targeted AT-SPI), but element [1] stayed unchanged ('') after the write."), password), refused, "{effect}");
        }
        // Refused with a code it refuses with first, part of it sent already.
        let cut = |effect: &str| json!({ "content": [{ "type": "text", "text": "background_unavailable: the stroke was interrupted" }], "isError": true, "structuredContent": { "code": "background_unavailable", "effect": effect } });
        assert_eq!((read(cut("unverifiable"), password), read(cut("indeterminate"), password), read(cut("refused"), password)), (refused, refused, Err(FillError::CuaBehind)));
        // A WPF window's password box, as real Windows said it.
        let said = "Background delivery is not available for target window class 'HwndWrapper[DefaultDomain;Pipeline Execution Thread;43eeda06-e68a-44ba-be27-082dd52630a6]' on this event kind (text_input). Act on the element by its element_token from get_window_state if it has one. Retry this action with delivery_mode:\"foreground\" otherwise; Cua Driver will activate the target for the action and restore the previous foreground afterward.";
        let wpf = json!({ "content": [{ "type": "text", "text": said }], "isError": true, "structuredContent": {
            "code": "background_unavailable", "effect": "refused", "event_kind": "text_input",
            "escalation": { "reason": "background input is dropped by this surface; retry this action with delivery_mode:\"foreground\".", "recommended": "foreground" },
            "suggestion": "Retry this action with delivery_mode:\"foreground\".",
            "target_class": "HwndWrapper[DefaultDomain;Pipeline Execution Thread;43eeda06-e68a-44ba-be27-082dd52630a6]",
        } });
        assert_eq!((read(wpf.clone(), password), read(wpf, username)), (Err(FillError::CuaBehind), Err(FillError::CuaBehind)));
    }

    /// The value never reads as one of the driver's codes, however the driver
    /// writes it; and with no value, its codes read as they are.
    #[test]
    fn a_value_is_taken_out_of_what_the_driver_says() {
        let failed = |said: &str| Ok(json!({ "content": [{ "type": "text", "text": said }], "isError": true }));
        let password = LoginField::Password;
        for text in ["screen_locked", "background_unavailable", "\"screen_locked\\", "a\nwindow_not_found\t\"", "permission denied \u{1}\\"] {
            assert_eq!(outcome(failed(&format!("typed 3 of {text}")), password, text), Err(FillError::CuaRefused), "{text:?}");
            let said = McpError::Server { code: -32000, message: Zeroizing::new(format!("typed 3 of {text}")) };
            assert_eq!(outcome(Err(said), password, text), Err(FillError::CuaRefused), "{text:?}");
            let json = json!({ "said": text }).to_string();
            for said in [text.to_owned(), json] {
                assert!(!without(said.clone(), text).contains("screen_locked") && !without(said, text).contains("denied"), "{text:?}");
            }
        }
        assert_eq!(outcome(failed("screen_locked: unlock it"), LoginField::Username, ""), Err(FillError::CuaBadTarget));
        assert_eq!(outcome(failed("Accessibility permission is not granted"), LoginField::Username, ""), Err(FillError::CuaPermissionDenied));
        assert_eq!(*without("as it is".into(), ""), "as it is");
    }
}
