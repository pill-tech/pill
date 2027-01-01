//! A person drives the desktop a thread holds, in place of its agent.
//!
//! Taken over ([`CuaControl::Takeover`]), the hold stays the thread's
//! ([`super::lease`]) and nothing of the agent's is ended: the app it
//! selected, its browser and its tabs are as it left them once it is handed
//! back. No step of the agent's starts meanwhile ([`refusal`]); one already at
//! the driver runs to its end, since the driver ends the agent's browser and
//! selection with any call that is cancelled. What only looks goes on.
//!
//! **What the person does** ([`CuaHumanInput`]) is done one after another, in
//! the order it came, on the node's own connection to the driver (the
//! observer) and in a driver session of the takeover's own, so it never
//! touches the agent's session or its element tokens. An ended session is
//! refused by the driver for good, so each takeover of a hold has its own.
//!
//! **Where it lands**: a point is on the live frame the person sees, from 0 to
//! 1 across and down. While they drive, each frame is taken in their session
//! as one the driver keeps the scale of (`display_only: false`), so a pixel of
//! it is the same place on the machine whatever the screen's scaling. A point
//! goes to what that picture is of ([`Grounding`]), a window or the desktop;
//! with no picture it goes nowhere.
//!
//! **What they drive** is where the agent was as they took over ([`Pin`]), and
//! stays that: a look of the agent's at another window moves neither the
//! picture nor where a password is typed. Where the agent is goes on being
//! followed beside it, for when the desktop is handed back. A window that closes
//! gives way to another of its own app alone.
//!
//! **What they type** goes to the driver in a buffer wiped when dropped, as a
//! vaulted login's does ([`super::secret_fill`]), and is in no log line.
//!
//! [`CuaControl::Takeover`]: pill_proto::cua::CuaControl::Takeover

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use pill_proto::ThreadId;
use pill_proto::cua::{CuaController, CuaHumanInput, CuaInputOrder, HUMAN_SCROLL_MOST, PIP_FPS_MAX, TAKEOVER_FPS_MIN};
use pill_proto::vault::wipe_json;
use serde_json::{Value, json};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use super::actions::{self, Frame};
use super::mcp::{McpClient, McpError};
use super::{BUSY_ASKS, CuaRuntime, FRAME_WAIT, Sent, Works, busy_refusal, locked, only_reads, session_for};
use crate::node::now_ms;

/// The most inputs that wait for the ones before them.
const QUEUE_MOST: usize = 32;
/// How long the driver has for one input: a long text is typed key by key.
const INPUT_WAIT: Duration = Duration::from_secs(30);

/// Why a step of the agent's is refused while a person drives.
const HELD_BACK: &str = r#"{"code":"human_in_control","message":"a person is in control of this screen: your input is held back until they hand it back. Looking goes on (`apps({})`, `computer({})`, `browser({})`). Wait for them to hand back before acting again."}"#;
/// Why the agent's `computer({ stop: true })` is.
const STOP_HELD: &str = r#"{"code":"human_in_control","message":"a person is in control of this screen: it is not stopped until they hand it back."}"#;
/// Why its look at the clipboard is, which may hold what the person copied.
const CLIPBOARD_HELD: &str = r#"{"code":"human_in_control","message":"a person is in control of this screen: its clipboard is not read until they hand it back."}"#;
/// What a step held back as it was about to be sent says in the thread.
pub(super) const HELD_BACK_STEP: &str = "A person took control before this was done.";

/// The driver's own codes for input it refused before any of it was sent, that
/// the same window may take in front.
const WANTS_FRONT: [&str; 4] = ["background_unavailable", "foreground_required", "background_occluded", "target_occluded"];

fn reads_clipboard(tool: &str) -> bool {
    tool.trim().eq_ignore_ascii_case("clipboard_read")
}

/// Whether a call of the agent's waits while a person drives: all but one that
/// only looks at the screen.
pub(super) fn waits(tool: &str, arguments: &Value) -> bool {
    !only_reads(tool, arguments) || reads_clipboard(tool)
}

/// What the agent is told of a call held back while a person drives.
pub(super) fn refusal(tool: &str, arguments: &Value) -> &'static str {
    match tool {
        _ if reads_clipboard(tool) => CLIPBOARD_HELD,
        _ if tool.trim().eq_ignore_ascii_case("computer") && actions::stops(arguments) => STOP_HELD,
        _ => HELD_BACK,
    }
}

/// What the person drives: where the agent was as they took over, whatever it
/// looks at since.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Pin {
    /// The three as `ThreadPip` has them.
    pub(super) target: Option<(u32, u32)>,
    pub(super) works: Works,
    pub(super) app: Option<String>,
    /// They were sent no picture of it yet, and saw none before they took
    /// over: what they point at or type was meant for something else.
    unseen: bool,
}

impl Pin {
    fn of(target: Option<(u32, u32)>, works: Works, app: Option<String>) -> Pin {
        Pin { target, works, app, unseen: target.is_none() && works != Works::Desktop }
    }

    /// Whether it is known at all: an agent taken over as it went into an app
    /// was nowhere yet.
    pub(super) fn known(&self) -> bool {
        self.target.is_some() || self.works != Works::App(None)
    }

    /// Whether a picture of `of` (a window; none: the desktop) is one of it.
    fn is(&self, of: Option<(u32, u32)>) -> bool {
        self.target == of && (of.is_some() || self.works == Works::Desktop)
    }
}

/// What a point of the person's is on: the picture last taken for them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Grounding {
    /// The window it is of (`pid`, `window_id`); none, the desktop.
    of: Option<(u32, u32)>,
    width: u32,
    height: u32,
    /// The driver's generation that knows its scale.
    generation: u64,
}

impl Grounding {
    /// The pixel of the picture at (`x`, `y`), each from 0 to 1.
    fn pixel(&self, x: f32, y: f32) -> (i64, i64) {
        let along = |at: f32, size: u32| (at.clamp(0.0, 1.0) * size.saturating_sub(1) as f32).round() as i64;
        (along(x, self.width), along(y, self.height))
    }
}

/// One input, what is typed held apart from the rest.
enum Act {
    Input(CuaHumanInput),
    Text(Zeroizing<String>),
}

impl Act {
    fn of(mut event: CuaHumanInput) -> Act {
        match &mut event {
            CuaHumanInput::TypeText { text } => Act::Text(Zeroizing::new(std::mem::take(text))),
            // One character, with nothing held: typed, on every keyboard.
            CuaHumanInput::PressKey { key, modifiers } if modifiers.is_empty() && key.chars().count() == 1 => Act::Text(Zeroizing::new(std::mem::take(key))),
            _ => Act::Input(event),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Act::Text(_) => "type_text",
            Act::Input(CuaHumanInput::Click { .. }) => "click",
            Act::Input(CuaHumanInput::Drag { .. }) => "drag",
            Act::Input(CuaHumanInput::Scroll { .. }) => "scroll",
            Act::Input(CuaHumanInput::FocusTarget) => "bring_to_front",
            Act::Input(_) => "press_key",
        }
    }
}

/// The desktop as a person holds it now.
struct Taken {
    thread: ThreadId,
    session: String,
    waiting: VecDeque<Act>,
    /// Told of each input, and of the end.
    wake: Arc<Notify>,
    pin: Pin,
    /// Of `pin` always.
    grounding: Option<Grounding>,
}

#[derive(Default)]
pub(super) struct Takeovers {
    now: Mutex<Option<Taken>>,
    /// Numbers the takeovers: no two share a driver session.
    nth: AtomicU64,
}

enum Next {
    Do(Act),
    Wait,
    Over,
}

impl Takeovers {
    fn with<T>(&self, session: &str, of: impl FnOnce(&mut Taken) -> T) -> Option<T> {
        locked(&self.now).as_mut().filter(|taken| taken.session == session).map(of)
    }

    /// The driver session of the person who drives `thread`'s desktop.
    pub(super) fn session_of(&self, thread: &ThreadId) -> Option<String> {
        locked(&self.now).as_ref().filter(|taken| taken.thread == *thread).map(|taken| taken.session.clone())
    }

    /// That session, and what the person drives in it.
    pub(super) fn pinned(&self, thread: &ThreadId) -> Option<(String, Pin)> {
        locked(&self.now).as_ref().filter(|taken| taken.thread == *thread).map(|taken| (taken.session.clone(), taken.pin.clone()))
    }

    /// What the person drives is known only now: where the agent was going as
    /// they took over. Never another place than one known already.
    pub(super) fn pin_late(&self, session: &str, target: Option<(u32, u32)>, works: Works, app: Option<String>) {
        self.with(session, |taken| {
            if !taken.pin.known() {
                taken.pin = Pin { unseen: true, ..Pin::of(target, works, app) };
            }
        });
    }

    /// The window of the app `pid` the person drives, where only the app was
    /// known.
    pub(super) fn found(&self, session: &str, pid: u32, window: u32, app: Option<String>) -> Option<(u32, u32)> {
        self.with(session, |taken| {
            let pin = &mut taken.pin;
            if pin.works == Works::App(Some(pid)) && pin.target.is_none() {
                pin.target = Some((pid, window));
                pin.app = pin.app.take().or(app);
            }
            pin.target.filter(|(of, _)| *of == pid)
        })
        .flatten()
    }

    /// `window` is gone: where the person drove it, nothing of theirs goes to
    /// it any more, and another window of its app is looked for.
    pub(super) fn lost(&self, session: &str, window: (u32, u32)) {
        self.with(session, |taken| {
            if taken.pin.target == Some(window) {
                taken.pin = Pin { target: None, works: Works::App(Some(window.0)), app: taken.pin.app.take(), unseen: true };
                taken.grounding = None;
            }
        });
    }

    /// A picture taken in `session` goes to the person: their points are on it
    /// from now on. Not one of anything but what they drive, whose points
    /// would land elsewhere. One of no size is none to point at. Whether it is
    /// one to send.
    pub(super) fn ground(&self, session: &str, generation: u64, of: Option<(u32, u32)>, frame: &Frame) -> bool {
        self.with(session, |taken| {
            if !taken.pin.is(of) {
                return false;
            }
            taken.grounding = (frame.width > 0 && frame.height > 0).then_some(Grounding { of, width: frame.width, height: frame.height, generation });
            taken.pin.unseen &= taken.grounding.is_none();
            true
        })
        .unwrap_or(false)
    }

    fn next(&self, session: &str) -> Next {
        self.with(session, |taken| taken.waiting.pop_front().map_or(Next::Wait, Next::Do)).unwrap_or(Next::Over)
    }

    /// Puts an input behind those that wait. A scroll that follows another at
    /// the same place goes on with it, and is the first let go of when too
    /// many wait.
    fn queue(&self, thread: &ThreadId, event: CuaHumanInput) -> Result<(), &'static str> {
        let mut now = locked(&self.now);
        let taken = now.as_mut().filter(|taken| taken.thread == *thread).ok_or("nobody drives this desktop")?;
        if let (CuaHumanInput::Scroll { x, y, dx, dy }, Some(Act::Input(CuaHumanInput::Scroll { x: last_x, y: last_y, dx: last_dx, dy: last_dy }))) = (&event, taken.waiting.back_mut())
            && (x - *last_x).abs() < 0.02
            && (y - *last_y).abs() < 0.02
        {
            let sum = |a: i32, b: i32| a.saturating_add(b).clamp(-HUMAN_SCROLL_MOST, HUMAN_SCROLL_MOST);
            (*last_dx, *last_dy) = (sum(*last_dx, *dx), sum(*last_dy, *dy));
            return Ok(());
        }
        let act = Act::of(event);
        if taken.waiting.len() >= QUEUE_MOST {
            let scroll = taken.waiting.iter().position(|act| matches!(act, Act::Input(CuaHumanInput::Scroll { .. })));
            match scroll {
                Some(at) => drop(taken.waiting.remove(at)),
                None => return Err("too many inputs wait for the driver"),
            }
        }
        taken.waiting.push_back(act);
        taken.wake.notify_one();
        Ok(())
    }
}

/// What the driver is asked for one input, but for what is typed: its tool and
/// the arguments, a scroll both ways being two calls. (cua-driver 0.87.0's
/// `click` calls what is held `modifier`, its `press_key` `modifiers`; `cmd` is
/// the one name of that key it knows on every system, and `del` that of the key
/// that deletes forward: its `delete` is a Mac's Backspace.)
fn calls_of(input: &CuaHumanInput, on: &Grounding, session: &str) -> Vec<(&'static str, Value)> {
    let mut calls = match input {
        CuaHumanInput::Click { x, y, button, count, modifiers } => {
            let (x, y) = on.pixel(*x, *y);
            let mut args = json!({ "x": x, "y": y, "button": button.as_str(), "count": count });
            if !modifiers.is_empty() {
                args["modifier"] = json!(modifiers);
            }
            vec![("click", args)]
        }
        CuaHumanInput::Drag { x1, y1, x2, y2 } => {
            let ((x1, y1), (x2, y2)) = (on.pixel(*x1, *y1), on.pixel(*x2, *y2));
            vec![("drag", json!({ "from_x": x1, "from_y": y1, "to_x": x2, "to_y": y2 }))]
        }
        CuaHumanInput::Scroll { x, y, dx, dy } => {
            let (x, y) = on.pixel(*x, *y);
            [(*dy, "down", "up"), (*dx, "right", "left")]
                .into_iter()
                .filter(|(by, ..)| *by != 0)
                .map(|(by, on, back)| ("scroll", json!({ "x": x, "y": y, "direction": if by > 0 { on } else { back }, "amount": by.unsigned_abs() })))
                .collect()
        }
        CuaHumanInput::PressKey { key, modifiers } => {
            let mut args = json!({ "key": if key == "delete" { "del" } else { key } });
            if !modifiers.is_empty() {
                args["modifiers"] = json!(modifiers);
            }
            vec![("press_key", args)]
        }
        CuaHumanInput::FocusTarget => {
            let Some((pid, window_id)) = on.of else { return Vec::new() };
            return vec![("bring_to_front", json!({ "pid": pid, "window_id": window_id, "session": session }))];
        }
        // Never made into a [`Value`]: `CuaRuntime::human_types`.
        CuaHumanInput::TypeText { .. } => Vec::new(),
    };
    for (_, args) in &mut calls {
        aim(args, on.of, session);
    }
    calls
}

/// Says in `args` what a call acts on, and in which session.
fn aim(args: &mut Value, of: Option<(u32, u32)>, session: &str) {
    args["session"] = json!(session);
    args["target"] = match of {
        Some((pid, window_id)) => json!({ "kind": "window", "pid": pid, "window_id": window_id }),
        None => json!({ "kind": "desktop", "display_id": "primary" }),
    };
}

/// How the driver's answer to an input reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Done {
    Sent,
    /// Refused with nothing sent, for want of the window being in front.
    WantsFront,
    Refused,
}

/// Reads the answer, looked through for its codes alone, and wipes it: it may
/// repeat what was typed.
fn outcome(answer: Result<Value, McpError>) -> Done {
    let mut result = match answer {
        Ok(result) => result,
        Err(McpError::Server { message, .. }) if WANTS_FRONT.iter().any(|code| message.contains(code)) => return Done::WantsFront,
        Err(_) => return Done::Refused,
    };
    let said = &result["structuredContent"];
    let is_code = |at: &Value| at.as_str().is_some_and(|code| WANTS_FRONT.contains(&code));
    let failed = result["isError"] == json!(true) || said["status"] == json!("refused") || said["effect"] == json!("refused");
    let done = match failed {
        false => Done::Sent,
        true if is_code(&said["code"]) || is_code(&said["refusal"]["code"]) => Done::WantsFront,
        true => Done::Refused,
    };
    wipe_json(&mut result);
    done
}

impl CuaRuntime {
    /// A person takes the desktop `thread` holds over, or hands it back.
    pub(super) fn take_over(self: &Arc<Self>, thread: &ThreadId, controller: CuaController) -> Result<(), String> {
        if controller == CuaController::Human && self.off_now() {
            return Err("computer use is turned off on this machine".into());
        }
        // Where the agent is now, before it is held back: what it is at since
        // moves nothing of the person's.
        let pin = locked(&self.pip).threads.get(thread).map(|of| Pin::of(of.target, of.works, of.app.clone())).unwrap_or_default();
        let changed = self.lease.takeover(thread, controller, now_ms())?;
        if controller == CuaController::Human && self.takeovers.session_of(thread).is_none() {
            let Some(hold) = self.hold_of(thread) else { return Err("this thread let the desktop go".into()) };
            let nth = self.takeovers.nth.fetch_add(1, Ordering::Relaxed) + 1;
            let session = format!("{}-{nth}", session_for(thread, hold, None).replacen("pill-", "pill-human-", 1));
            let wake = Arc::new(Notify::new());
            let taken = Taken { thread: thread.clone(), session: session.clone(), waiting: VecDeque::new(), wake: wake.clone(), pin, grounding: None };
            if let Some(before) = locked(&self.takeovers.now).replace(taken) {
                before.wake.notify_one();
            }
            tokio::spawn(drive(Arc::downgrade(self), thread.clone(), session, wake));
        }
        self.settle_takeover();
        if changed {
            tracing::info!(%thread, ?controller, "the desktop changed hands");
            // The picture at once: their first, or the agent's own again.
            self.pip_wake.notify_one();
        }
        Ok(())
    }

    /// Ends the takeover whose person drives no more: they handed the desktop
    /// back or left, or the thread let it go.
    pub(super) fn settle_takeover(&self) {
        let ended = locked(&self.takeovers.now).take_if(|taken| !self.lease.is_human(&taken.thread));
        if let Some(ended) = ended {
            ended.wake.notify_one();
        }
    }

    /// `thread` let the desktop go, and may have taken it again since: what
    /// a person did of that hold is over either way.
    pub(super) fn forget_takeover(&self, thread: &ThreadId) {
        if let Some(ended) = locked(&self.takeovers.now).take_if(|taken| taken.thread == *thread) {
            ended.wake.notify_one();
        }
    }

    /// Hands the desktop back from a person who left ([`super::lease`]).
    pub(super) fn expire_takeover(&self) {
        if let Some(thread) = self.lease.expire_human() {
            tracing::info!(%thread, "nobody drove the desktop for a while: it is its agent's again");
            self.settle_takeover();
            self.publish();
        }
    }

    /// How often a live frame is due while a person drives.
    pub(super) fn takeover_interval(&self) -> Duration {
        let fps = self.settings().fps().clamp(TAKEOVER_FPS_MIN, PIP_FPS_MAX);
        Duration::from_millis(1000 / u64::from(fps))
    }

    /// The hub passed on what the person who drives did: done in its turn.
    pub fn take_input(&self, order: CuaInputOrder) {
        let CuaInputOrder { thread, seq, event } = order;
        // As the hub weighed it, and again here: nothing else is let near the
        // driver.
        let taken = match event.check() {
            Ok(()) if self.lease.is_human(&thread) => {
                self.lease.touch_human(&thread);
                self.takeovers.queue(&thread, event)
            }
            Ok(()) => Err("nobody drives this desktop"),
            Err(why) => Err(why),
        };
        if let Err(why) = taken {
            tracing::debug!(%thread, seq, why, "a person's input was not done");
        }
    }

    /// Brings the window `thread` works in to the front, for the person who
    /// took it over.
    pub(super) async fn focus_target(self: &Arc<Self>, thread: &ThreadId) -> Result<(), String> {
        let session = self.takeovers.session_of(thread).filter(|_| self.lease.is_human(thread)).ok_or("nobody took this desktop over")?;
        self.lease.touch_human(thread);
        let done = self.human_acts(thread, &session, Act::Input(CuaHumanInput::FocusTarget)).await;
        self.pip_wake.notify_one();
        done
    }

    /// Does one input. Why it was not done is said with nothing of the input,
    /// nor of what the driver said of it.
    async fn human_acts(self: &Arc<Self>, thread: &ThreadId, session: &str, act: Act) -> Result<(), String> {
        // Neither a restart nor a reset ends the driver under it.
        let _gate = self.driver_gate.read().await;
        let still = || self.lease.is_human(thread) && self.takeovers.with(session, |_| ()).is_some() && !self.off_now();
        if !still() {
            return Err("nobody drives this desktop now".into());
        }
        let (generation, client) = self.supervisor.observer_started().await?;
        // It takes one call at a time.
        let _one = self.supervisor.observe().await;
        let on = self.grounded(thread, session, generation, &client, &act).await?;
        // Handed back, stopped or turned off while it waited: never sent.
        if !still() {
            return Err("nobody drives this desktop now".into());
        }
        let mut sent = Sent { abandoned: &self.abandoned_generation, generation, answered: true };
        let modes: &[Option<&str>] = if on.of.is_some() && !matches!(act, Act::Input(CuaHumanInput::FocusTarget)) { &[Some("background"), Some("foreground")] } else { &[None] };
        match act {
            Act::Text(text) => {
                let mut rest = json!({ "literal": true });
                aim(&mut rest, on.of, session);
                self.human_sends(&client, &mut sent, modes, "type_text", rest, Some(&text)).await
            }
            Act::Input(input) => {
                for (tool, args) in calls_of(&input, &on, session) {
                    self.human_sends(&client, &mut sent, modes, tool, args, None).await?;
                }
                Ok(())
            }
        }
    }

    /// One call of the driver's, behind the person's other windows first where
    /// that can be asked, then once in front where the driver says it needs
    /// to be. A driver still at the agent's last step, which nobody cancels, ran
    /// none of it: it is asked again for a while.
    async fn human_sends(&self, client: &McpClient, sent: &mut Sent<'_>, modes: &[Option<&str>], tool: &'static str, mut args: Value, text: Option<&str>) -> Result<(), String> {
        for (nth, mode) in modes.iter().enumerate() {
            if let Some(mode) = mode {
                args["delivery_mode"] = json!(mode);
            }
            let mut asks = 0;
            let answer = loop {
                sent.answered = false;
                let answer = match text {
                    Some(text) => {
                        let params = super::secret_fill::params_of(text, &args).ok_or("the text could not be sent")?;
                        client.request_secret("tools/call", &params, INPUT_WAIT, std::future::pending::<()>()).await
                    }
                    None => client.request("tools/call", json!({ "name": tool, "arguments": args }), INPUT_WAIT).await,
                };
                sent.answered = matches!(answer, Ok(_) | Err(McpError::Server { .. } | McpError::TooLong { .. }));
                if busy_refusal(&answer).is_none() || asks == BUSY_ASKS {
                    break answer;
                }
                asks += 1;
                tokio::time::sleep(self.call_waits.grace / BUSY_ASKS).await;
                // Handed back meanwhile: not wanted any more.
                let session = args["session"].as_str().unwrap_or_default();
                if self.takeovers.with(session, |_| ()).is_none() {
                    return Err("nobody drives this desktop now".into());
                }
            };
            match outcome(answer) {
                Done::Sent => return Ok(()),
                Done::WantsFront if nth + 1 < modes.len() => {}
                Done::WantsFront | Done::Refused => return Err(format!("the driver did not do a person's {tool}")),
            }
        }
        Ok(())
    }

    /// What an input acts on: what the picture the person sees is of. With
    /// none taken for them yet, or by a driver that ended since, one is taken
    /// now; where none can be, only what needs no point may still go to what
    /// they drive ([`Pin`]), and nothing but its coming to the front to a
    /// window that took its place, until they were shown it.
    async fn grounded(self: &Arc<Self>, thread: &ThreadId, session: &str, generation: u64, client: &McpClient, act: &Act) -> Result<Grounding, String> {
        let (pin, known) = self.takeovers.with(session, |taken| (taken.pin.clone(), taken.grounding.clone())).ok_or("nobody drives this desktop now")?;
        if let Some(known) = known.filter(|on| on.generation == generation && pin.is(on.of)) {
            return Ok(known);
        }
        let works = pin.works;
        let target = match (pin.target, works) {
            (None, Works::App(Some(pid))) => self.find_window(client, thread, pid, Some(session)).await,
            (target, _) => target,
        };
        // Meant for what was there before: never done to what took its place,
        // a password typed least of all. To bring it to the front harms nothing.
        if pin.unseen && !matches!(act, Act::Input(CuaHumanInput::FocusTarget)) {
            return Err("the person was shown no picture of this window yet".into());
        }
        if matches!(act, Act::Input(input) if input.points()) {
            let frame = match target {
                Some(window) => self.window_frame(client, thread, window, Some(session)).await,
                None if works == Works::Desktop => self.desktop_frame(client, Some(session)).await,
                None => None,
            };
            let frame = frame.ok_or("there is no picture of the desktop to point at")?;
            self.takeovers.ground(session, generation, target, &frame);
            return self.takeovers.with(session, |taken| taken.grounding.clone()).flatten().ok_or_else(|| "there is no picture of the desktop to point at".into());
        }
        if target.is_none() && works != Works::Desktop {
            return Err("the window to do it in is not known".into());
        }
        Ok(Grounding { of: target, width: 0, height: 0, generation })
    }

    /// Ends a takeover's session in the driver, once its last input is done.
    async fn end_human_session(&self, session: &str) {
        let Some(client) = self.supervisor.observer().await else { return };
        let _one = self.supervisor.observe().await;
        if let Err(err) = client.request("tools/call", json!({ "name": "end_session", "arguments": { "session": session } }), FRAME_WAIT).await {
            tracing::debug!(error = %err, "a takeover's driver session could not be ended");
        }
    }
}

/// Does a takeover's inputs, one after another, until it is over.
async fn drive(runtime: Weak<CuaRuntime>, thread: ThreadId, session: String, wake: Arc<Notify>) {
    loop {
        let Some(now) = runtime.upgrade() else { return };
        match now.takeovers.next(&session) {
            Next::Do(act) => {
                let tool = act.name();
                if let Err(why) = now.human_acts(&thread, &session, act).await {
                    tracing::debug!(%thread, tool, why, "a person's input was not done");
                }
                // What it did is shown at once.
                now.pip_wake.notify_one();
            }
            Next::Wait => {
                drop(now);
                wake.notified().await;
            }
            Next::Over => {
                now.end_human_session(&session).await;
                // The agent's own picture, due as the desktop changed hands,
                // is skipped while that is under way, and an agent that does
                // nothing has no other.
                return now.pip_wake.notify_one();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::cua::CuaMouseButton;

    const WINDOW: Grounding = Grounding { of: Some((42, 7)), width: 800, height: 480, generation: 1 };
    const DESKTOP: Grounding = Grounding { of: None, width: 960, height: 600, generation: 1 };

    fn click(x: f32, y: f32, modifiers: &[&str]) -> CuaHumanInput {
        CuaHumanInput::Click { x, y, button: CuaMouseButton::Right, count: 2, modifiers: modifiers.iter().map(|m| (*m).to_owned()).collect() }
    }

    #[test]
    fn a_point_is_a_pixel_of_the_picture_to_its_last_one() {
        for (at, pixel) in [((0.0, 0.0), (0, 0)), ((1.0, 1.0), (799, 479)), ((0.5, 0.5), (400, 240)), ((2.0, -1.0), (799, 0))] {
            assert_eq!(WINDOW.pixel(at.0, at.1), pixel, "{at:?}");
        }
        let empty = Grounding { width: 0, height: 0, ..WINDOW };
        assert_eq!(empty.pixel(1.0, 1.0), (0, 0));
    }

    /// As cua-driver 0.87.0 takes each, tried against it.
    #[test]
    fn each_input_is_the_drivers_own_call() {
        let window = json!({ "kind": "window", "pid": 42, "window_id": 7 });
        let desktop = json!({ "kind": "desktop", "display_id": "primary" });
        let one = |input: &CuaHumanInput, on: &Grounding| calls_of(input, on, "s");
        assert_eq!(
            one(&click(1.0, 0.0, &["cmd", "shift"]), &WINDOW),
            [("click", json!({ "x": 799, "y": 0, "button": "right", "count": 2, "modifier": ["cmd", "shift"], "session": "s", "target": window }))]
        );
        assert_eq!(one(&click(0.0, 0.0, &["cmd"]), &DESKTOP), [("click", json!({ "x": 0, "y": 0, "button": "right", "count": 2, "modifier": ["cmd"], "session": "s", "target": desktop }))]);
        assert_eq!(
            one(&CuaHumanInput::Drag { x1: 0.0, y1: 0.0, x2: 1.0, y2: 1.0 }, &WINDOW),
            [("drag", json!({ "from_x": 0, "from_y": 0, "to_x": 799, "to_y": 479, "session": "s", "target": window }))]
        );
        let scroll = |dx, dy| one(&CuaHumanInput::Scroll { x: 0.0, y: 0.0, dx, dy }, &WINDOW).into_iter().map(|(tool, args)| (tool, args["direction"].clone(), args["amount"].clone())).collect::<Vec<_>>();
        assert_eq!(scroll(0, 3), [("scroll", json!("down"), json!(3))]);
        assert_eq!(scroll(-2, -1), [("scroll", json!("up"), json!(1)), ("scroll", json!("left"), json!(2))]);
        assert!(scroll(0, 0).is_empty());
        assert_eq!(
            one(&CuaHumanInput::PressKey { key: "c".into(), modifiers: vec!["ctrl".into()] }, &WINDOW),
            [("press_key", json!({ "key": "c", "modifiers": ["ctrl"], "session": "s", "target": window }))]
        );
        assert_eq!(one(&CuaHumanInput::PressKey { key: "delete".into(), modifiers: vec![] }, &WINDOW)[0].1["key"], "del", "never a Mac's Backspace");
        assert_eq!(one(&CuaHumanInput::FocusTarget, &WINDOW), [("bring_to_front", json!({ "pid": 42, "window_id": 7, "session": "s" }))]);
        assert!(one(&CuaHumanInput::FocusTarget, &DESKTOP).is_empty(), "the desktop is always in front");
        assert!(one(&CuaHumanInput::TypeText { text: "x".into() }, &WINDOW).is_empty(), "never made into a value");
    }

    #[test]
    fn only_a_refusal_that_sent_nothing_is_asked_again_in_front() {
        let refused = |code: &str| Ok(json!({ "isError": true, "structuredContent": { "code": code } }));
        for code in WANTS_FRONT {
            assert_eq!(outcome(refused(code)), Done::WantsFront, "{code}");
            assert_eq!(outcome(Ok(json!({ "structuredContent": { "status": "refused", "refusal": { "code": code } } }))), Done::WantsFront, "{code}");
        }
        for code in ["foreground_partial_unknown", "session_ended", "window_not_found"] {
            assert_eq!(outcome(refused(code)), Done::Refused, "{code}");
        }
        assert_eq!(outcome(Ok(json!({ "content": [{ "type": "text", "text": "Typed background_unavailable" }] }))), Done::Sent, "what was typed is no code");
        assert_eq!(outcome(Ok(json!({ "isError": true, "content": [{ "type": "text", "text": "could not type background_unavailable" }] }))), Done::Refused);
        assert_eq!(outcome(Err(McpError::Timeout { method: "tools/call".into(), wait: INPUT_WAIT })), Done::Refused, "it may have been done");
    }

    fn taken() -> (Takeovers, ThreadId) {
        let thread = ThreadId::parse("thr_01M9ECNYV31QHP2887N7N10831").unwrap();
        let takeovers = Takeovers::default();
        *locked(&takeovers.now) = Some(Taken { thread: thread.clone(), session: "s".into(), waiting: VecDeque::new(), wake: Arc::default(), pin: Pin::of(Some((42, 7)), Works::App(Some(42)), None), grounding: None });
        (takeovers, thread)
    }

    #[test]
    fn inputs_wait_in_order_and_scrolls_run_together() {
        let (takeovers, thread) = taken();
        let scroll = |x: f32, dy: i32| CuaHumanInput::Scroll { x, y: 0.5, dx: 0, dy };
        for event in [scroll(0.5, 2), scroll(0.51, 3), scroll(0.9, 1), CuaHumanInput::TypeText { text: "a".into() }, scroll(0.9, 1)] {
            takeovers.queue(&thread, event).unwrap();
        }
        let mut order = Vec::new();
        while let Next::Do(act) = takeovers.next("s") {
            order.push(match &act {
                Act::Input(CuaHumanInput::Scroll { dy, .. }) => format!("scroll {dy}"),
                act => act.name().to_owned(),
            });
        }
        assert_eq!(order, ["scroll 5", "scroll 1", "type_text", "scroll 1"]);
        let other = ThreadId::parse("thr_01M9ECNYV31QHP2887N7N10832").unwrap();
        assert!(takeovers.queue(&other, CuaHumanInput::FocusTarget).is_err(), "another thread's");
        assert!(matches!(takeovers.next("another session"), Next::Over));
    }

    #[test]
    fn too_many_inputs_are_refused_and_a_scroll_gives_way() {
        let (takeovers, thread) = taken();
        let key = || CuaHumanInput::PressKey { key: "enter".into(), modifiers: vec![] };
        takeovers.queue(&thread, CuaHumanInput::Scroll { x: 0.1, y: 0.1, dx: 0, dy: 1 }).unwrap();
        for _ in 1..QUEUE_MOST {
            takeovers.queue(&thread, key()).unwrap();
        }
        takeovers.queue(&thread, key()).unwrap();
        assert!(takeovers.queue(&thread, key()).is_err());
        assert_eq!(locked(&takeovers.now).as_ref().unwrap().waiting.len(), QUEUE_MOST);
        assert!(matches!(takeovers.next("s"), Next::Do(Act::Input(CuaHumanInput::PressKey { .. }))), "the scroll went");
    }

    #[test]
    fn a_picture_of_no_size_is_none_to_point_at() {
        let (takeovers, _) = taken();
        let frame = |width, height| Frame { mime_type: "image/jpeg".into(), width, height, data_base64: "AA".into() };
        takeovers.ground("s", 1, Some((42, 7)), &frame(800, 480));
        assert_eq!(takeovers.with("s", |taken| taken.grounding.clone()).flatten(), Some(WINDOW));
        takeovers.ground("s", 1, Some((42, 7)), &frame(0, 0));
        assert_eq!(takeovers.with("s", |taken| taken.grounding.clone()).flatten(), None);
    }

    /// Nor is a picture of anything but what they drive, and none outlives its
    /// window.
    #[test]
    fn points_are_on_what_the_person_drives_alone() {
        let (takeovers, thread) = taken();
        let frame = Frame { mime_type: "image/jpeg".into(), width: 800, height: 480, data_base64: "AA".into() };
        let on = || takeovers.with("s", |taken| taken.grounding.clone()).flatten();
        assert!(takeovers.ground("s", 1, Some((42, 7)), &frame));
        for other in [Some((42, 8)), Some((43, 7)), None] {
            assert!(!takeovers.ground("s", 1, other, &frame), "{other:?}");
            assert_eq!(on(), Some(WINDOW), "{other:?}");
        }
        takeovers.pin_late("s", Some((50, 1)), Works::App(Some(50)), None);
        takeovers.lost("s", (50, 1));
        assert_eq!(on(), Some(WINDOW), "what is known stays, another's end or not");

        takeovers.lost("s", (42, 7));
        assert_eq!(on(), None);
        let pin = || takeovers.pinned(&thread).unwrap().1;
        assert_eq!(pin(), Pin { target: None, works: Works::App(Some(42)), app: None, unseen: true });
        assert!(!takeovers.ground("s", 1, Some((42, 7)), &frame) && !takeovers.ground("s", 1, None, &frame), "a late picture of it, nor the desktop's");
        assert_eq!(takeovers.found("s", 50, 1, None), None, "another app's");
        assert_eq!(takeovers.found("s", 42, 8, Some("Notes".into())), Some((42, 8)));
        assert!(pin().unseen, "no picture of it was sent yet");
        assert!(takeovers.ground("s", 1, Some((42, 8)), &frame));
        assert_eq!((pin().unseen, pin().app), (false, Some("Notes".into())));
    }

    #[test]
    fn a_held_back_call_says_who_has_the_screen() {
        assert!(waits("Clipboard_Read ", &json!({})) && !waits("get_window_state", &json!({})));
        for (tool, args, says) in [("clipboard_read", json!({}), "clipboard"), ("computer", json!({ "stop": true }), "it is not stopped"), ("computer", json!({ "actions": [{}] }), "held back"), ("click", json!({}), "held back")] {
            let said: Value = serde_json::from_str(refusal(tool, &args)).unwrap();
            assert_eq!(said["code"], "human_in_control");
            assert!(said["message"].as_str().unwrap().contains(says), "{tool}");
        }
    }
}
