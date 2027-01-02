//! A stand-in node for the client's own tests: it dials a real hub as a
//! paired node, takes the turns the hub starts on it, and streams the
//! pieces of a turn when it is told to, each stamped with the time it left.
//!
//! ```text
//! cargo run --release -p pill-sync --example stand_in_node -- --hub <addr> --node <id> --key <key>
//! ```
//!
//! `--hub` is the address in the hub's `nodes.addr`; `--node` and `--key`
//! are what `pill-hub pair` printed. `--carries` is the JSON of what it says
//! it carries in its hello (its harnesses, each installed and its version),
//! nothing when left out. `--capacity` is the JSON of its machine's memory
//! and CPUs (`{"total_ram_mb":32768,"total_cpus":10}`), unsaid when left
//! out. It answers every order of the hub that wants an answer as done,
//! and keeps nothing. A sign-in it is
//! ordered to do is a harness's own, played: the address to open (with a
//! code to check there) at once, then done after `PILL_STAND_IN_SIGN_IN_MS`
//! (3000 by default). `--changes` is a git folder: a read of a thread's
//! changes is answered with what that folder has not committed, from git
//! itself, the same for every thread (the demo's own repository).
//!
//! It reads one JSON object a line on its standard input and answers on its
//! standard output with one JSON object a line: `{"id": …, "ok": …}` or
//! `{"id": …, "error": "…"}`. The first line it writes is `{"ready": …}`.
//!
//! What it is asked (`op`):
//!
//! - `turn`: waits until the hub has started a turn in `thread` (other than
//!   the turn `after`, if given); the turn's id and its message.
//! - `stream`: a turn's pieces into `thread`: its start, then `count` pieces
//!   of text, one every `every_ms`, all of one block, then its end. Each
//!   piece's text is `t=<microseconds since 1970> ` as it left. Answers at
//!   once; `streamed` waits for the end.
//! - `say`: a turn told entry by entry: its start, each of `entries` (text and
//!   thinking streamed `chunk` characters at a time, `every_ms` apart), its
//!   end. `join`: written into the turn open in `thread` instead, if one is,
//!   with no start or end of its own (`joined` says which it was). `wait`:
//!   answered once all of it is sent, "not in time" after `within_ms` (60000
//!   by default; what was joining is then cut off, a turn of its own goes on);
//!   sent, not yet acknowledged. To wait for the hub: `streamed` after a turn
//!   of its own; after what joined, `last` until its `acked` reaches the
//!   `sent` it first gave (`streamed` would wait for the end of the turn it
//!   joined). Answers `{"started": …, "joined": …}`.
//! - `play`: a turn played piece by piece as a harness's node sends it: its
//!   start, then each of `steps` (`{"block": <name>, "open": …, "entry": …,
//!   "detail": …, "wait_ms": …}`; the pieces of one named block share its
//!   number, so an action is said running and then returned in one place),
//!   its end `hold_ms` after the last. Answers at once.
//! - `streamed`: waits until the stream into `thread` has ended and the hub
//!   has acknowledged its last piece; that piece's number.
//! - `last`: the last piece sent into `thread`, and the last acknowledged.
//! - `tool`: calls one of `thread`'s tools (`tool`, with `arguments`) as
//!   its harness would, and waits for the hub's answer: its `content`, or
//!   the hub's error.
//! - `totals`: pieces sent and acknowledged over every thread, turns taken
//!   (each once, however often the hub sent it), and streams going on.
//! - `settled`: waits until no stream is going on and the hub has
//!   acknowledged every piece sent into every thread; then `totals`.
//! - `taken`: the messages of the turns taken whose text starts with
//!   `prefix`, each once.
//! - `cua_call`: a remote computer-use call of `thread`'s (its turn open
//!   here) through the hub, to `target` (a machine's name or id) or the one
//!   machine the thread may drive: the hub's answer.
//! - `cua_hold`: (with `PILL_STAND_IN_CUA=1`) `thread` holds this machine's
//!   desktop: said in its computer-use status, and a live frame of it
//!   (`png_base64` or `jpeg_base64`, `width`, `height`) every `every_ms`
//!   while it holds it. `thread` may run on another place: the hub routes
//!   remote computer use (`pill_proto::remote_cua`). With no `thread`, it
//!   lets go. A person takes it over and hands it back
//!   (`pill_proto::cua::CuaControl::Takeover`), as on a real machine.
//! - `cua_inputs`: what a person did on the desktop they took over, in order.
//!
//! `stream`, `say` and `play` take the hub's turn they tell as `turn`: the id
//! the op `turn` answered (the hub's order to start it, not the shorter
//! `trn_…` of the thread's row). One that has ended since (stopped before it
//! was told), or is no longer the last the hub started in the thread, is not
//! told: `{"started": false}`. With no `turn` they always tell.
//!
//! `PILL_STAND_IN_CUA=1`: it says it runs computer use and takes it from
//! other places (`computer_use`, `remote_computer_use`), its driver
//! available and running with its permissions granted, under the settings
//! the hub sends. Unset, it says none of it, as before.
//!
//! `PILL_STAND_IN_VAULTS=1`: it says it keeps Bitwarden and OpenBao and opens
//! them per secret lease (`integration_vault_lease`), and answers the hub's
//! vault orders as a real machine does, so the hub's own flow runs whole: an
//! unlock taken (one whose credential starts with `wrong` refused at once,
//! with `hold` refused after [`VAULT_HOLD`]), one made-up item read per
//! unlock, the vault locked again after it. It keeps and prints no
//! credential; a job given secrets prints them, for the hub to hide. A profile's check passes; any other integration order is
//! refused. Unset, it says none of it, as before.
//!
//! `PILL_STAND_IN_LOGINS=<file>`: it says it syncs password managers
//! (`vault_sync`), each one the file names found ready, and answers a
//! source's pull with that manager's items (`{"bitwarden": [ExternalItem,
//! ...]}`), so the hub's own sync keeps them. It writes nothing back. The
//! file is read anew at each pull. Unset, it says none of it, as before.
//!
//! `--auto <count>:<every_ms>` streams every turn the hub starts on its own,
//! as soon as it is started: its start, `count` pieces of text one every
//! `every_ms` (at least 1), all of one block, its end. A turn the hub sends
//! again is streamed once. For load, where no one asks for each turn.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Jobs stopped (`StopJob`): a streaming one (`stand-in:stream`) prints no more.
static STOPPED_JOBS: std::sync::LazyLock<Mutex<std::collections::HashSet<pill_proto::JobId>>> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use pill_proto::wire::{
    ActionDetail, Applied, Carries, ChangedFile, ChangesFrame, EntryFrame, HubFrame, NodeFrame, ReadChanges, SignInEndedFrame, SignInLinkFrame, ToolCallFrame, TurnEnd, TurnMark,
    TurnOutcome, WIRE_VERSION,
};
use pill_proto::transcript::{ActionState, EntryBody, SubagentRun};
use pill_proto::{NodeId, ThreadId};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio::task::AbortHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

type Sink = Arc<AsyncMutex<SplitSink<WebSocketStream<TcpStream>, Message>>>;

/// A told turn's subagent calls still open, by block: each its last entry and its tool.
type OpenBlocks = BTreeMap<u64, (EntryBody, Option<String>)>;

fn now_micros() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

#[derive(Default)]
struct Threads {
    /// The last piece sent into each thread.
    sent: HashMap<ThreadId, u64>,
    /// The last piece the hub has acknowledged in each thread.
    acked: HashMap<ThreadId, u64>,
    /// The turns the hub started, by thread: their ids and messages.
    turns: HashMap<ThreadId, Vec<(String, String)>>,
    /// Streams going on, by thread.
    streaming: HashMap<ThreadId, bool>,
    /// The turns being told (`stream`, `say`, `play`), by thread: each its
    /// number and its task, so an interrupt stops them and a turn that ends
    /// clears only its own. A thread streams while any is left.
    telling: HashMap<ThreadId, Vec<(u64, AbortHandle)>>,
    /// The last turn's number given.
    told: u64,
    /// The subagent calls each played turn (`play`) has sent open and not
    /// yet closed, by the turn's number: each its last entry and its tool. A
    /// turn's end closes them as a node closes the calls that never returned
    /// (`entries.rs` `end_turn`): done when it completed, failed when it was
    /// stopped. A client reads a subagent call still running at a turn's end
    /// as one at work in the background, so none may be left open. Other
    /// calls and text are left as before, for the client to settle at the
    /// end (in the past tense, which only the node's own narrator says).
    open: HashMap<u64, OpenBlocks>,
    /// The threads with a turn the hub started (`StartTurn`) that no end has
    /// closed yet: told or not (a node with no one telling its turns keeps
    /// them running), an interrupt ends it.
    taken: std::collections::HashSet<ThreadId>,
    /// The hub's answers to tool calls, by call: the content, or the error.
    results: HashMap<String, (String, Option<String>)>,
    /// Tool calls made, for the next call's id.
    calls: u64,
    /// The turns streamed by themselves (`--auto`), so a turn sent again is
    /// streamed once.
    auto_turns: std::collections::HashSet<String>,
    /// The roles, models or projects each turn's message tags, by the turn's id.
    tags: HashMap<String, Value>,
    /// The hub's answers to remote computer-use calls (`cua_call`), by id.
    cua_replies: HashMap<String, Value>,
}

struct Node {
    sink: Sink,
    threads: Mutex<Threads>,
    /// Moves whenever something above changes.
    moved: watch::Sender<u64>,
    /// The folder a read of changes is answered from (`--changes`).
    changes: Option<std::path::PathBuf>,
    /// Every turn streamed by itself: how many pieces, how far apart.
    auto: Option<(u64, Duration)>,
    /// What it says of its Isolated VM (`--microvm`), kept as the hub's
    /// settings and stops change it.
    vm: Mutex<Option<pill_proto::vm::VmReport>>,
    /// What it says of its computer use (`PILL_STAND_IN_CUA=1`), and the
    /// thread holding its desktop with the live frame shown of it.
    cua: Option<Mutex<StandInCua>>,
}

/// A stand-in's computer use: said, never driven.
struct StandInCua {
    status: pill_proto::cua::ComputerUseStatus,
    /// The frame sent for the holder, as given.
    frame: Option<(String, String, u32, u32)>,
    /// One more each time the holder changes, so an old frame loop ends.
    hold: u64,
    /// What a person who took it over did, as it came.
    inputs: Vec<Value>,
}

/// What a stand-in says of its computer use: available and running, every
/// permission granted.
fn cua_status() -> pill_proto::cua::ComputerUseStatus {
    use pill_proto::cua::{CuaPermission, CuaPermissionState, CuaPermissions, permission};
    pill_proto::cua::ComputerUseStatus {
        available: true,
        running: true,
        driver_version: Some("0.73.7".into()),
        generation: 1,
        permissions: CuaPermissions {
            items: vec![
                CuaPermission { required: true, ..CuaPermission::new(permission::ACCESSIBILITY, CuaPermissionState::Granted) },
                CuaPermission { required: true, ..CuaPermission::new(permission::SCREEN_RECORDING, CuaPermissionState::Granted) },
            ],
            source: Some("stand-in".into()),
            checked_at: Some(1),
            extra: Value::Null,
        },
        takeover_supported: true,
        ..Default::default()
    }
}

impl Node {
    fn touch(&self) {
        self.moved.send_modify(|n| *n += 1);
    }

    async fn send(&self, frame: &NodeFrame) -> Result<(), String> {
        let text = serde_json::to_string(frame).map_err(|e| e.to_string())?;
        self.sink.lock().await.send(Message::Text(text)).await.map_err(|e| e.to_string())
    }

    /// Sends one piece of a thread's list, numbered as it is sent: the
    /// number is taken with the line held, so two senders of one thread
    /// never send their pieces out of order. Returns the number.
    async fn entry(&self, thread: &ThreadId, make: impl FnOnce(u64) -> EntryFrame) -> Result<u64, String> {
        let mut sink = self.sink.lock().await;
        self.entry_on(&mut sink, thread, make).await
    }

    /// [`Node::entry`] on the line already held.
    async fn entry_on(&self, sink: &mut SplitSink<WebSocketStream<TcpStream>, Message>, thread: &ThreadId, make: impl FnOnce(u64) -> EntryFrame) -> Result<u64, String> {
        let seq = self.next(thread);
        let text = serde_json::to_string(&NodeFrame::Entry(make(seq))).map_err(|e| e.to_string())?;
        sink.send(Message::Text(text)).await.map_err(|e| e.to_string())?;
        Ok(seq)
    }

    /// Starts telling a turn in a thread (`run` is given the turn's number),
    /// kept so an interrupt can stop it. Turns told at once in one thread all
    /// run, as before; the thread streams until the last of them ends.
    ///
    /// `of`: the hub's turn it tells, by its id. Nothing is told (`None`) once
    /// that turn has ended: a stop can land between the hub starting it and
    /// its telling, and its start, sent after its end, would open a turn of
    /// its own in a thread the member had just stopped.
    fn tell<F>(self: &Arc<Self>, thread: &ThreadId, of: Option<&str>, run: impl FnOnce(u64) -> F) -> Option<u64>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        // Held while it is spawned and kept: the turn's own end takes this
        // lock to find itself, so it never looks before it is kept. An
        // interrupt takes it too: it ends the turn before this looks, or
        // finds it kept here and stops it.
        let mut threads = self.threads.lock().unwrap();
        if of.is_some_and(|of| !Node::taken_open(&threads, thread, of)) {
            return None;
        }
        threads.told += 1;
        let told = threads.told;
        threads.streaming.insert(thread.clone(), true);
        let task = tokio::spawn(run(told)).abort_handle();
        threads.telling.entry(thread.clone()).or_default().push((told, task));
        Some(told)
    }

    /// Whether `turn` is the last the hub started in a thread, and no end has closed it yet.
    fn taken_open(threads: &Threads, thread: &ThreadId, turn: &str) -> bool {
        threads.taken.contains(thread) && threads.turns.get(thread).and_then(|turns| turns.last()).is_some_and(|(id, _)| id == turn)
    }

    /// Whether a turn is open in a thread here: one the hub started that no
    /// end has closed yet, or one being told.
    fn turn_open(threads: &Threads, thread: &ThreadId) -> bool {
        threads.taken.contains(thread) || threads.telling.get(thread).is_some_and(|told| !told.is_empty())
    }

    /// A told turn's end: its end mark sent, unless an interrupt ended it
    /// first. Decided with the line held, as an interrupt decides, so a turn
    /// is ended once, by one of them. It clears the thread's streaming only
    /// when no other turn is still told there.
    async fn told_end(&self, thread: &ThreadId, told: u64) {
        let mut sink = self.sink.lock().await;
        let mine = {
            let mut threads = self.threads.lock().unwrap();
            let left = threads.telling.entry(thread.clone()).or_default();
            let was = left.len();
            left.retain(|(n, _)| *n != told);
            let mine = left.len() < was;
            if left.is_empty() {
                threads.telling.remove(thread);
                if mine {
                    threads.streaming.insert(thread.clone(), false);
                    threads.taken.remove(thread);
                }
            }
            mine
        };
        let open = self.threads.lock().unwrap().open.remove(&told).unwrap_or_default();
        if mine {
            self.close_open(&mut sink, thread, open, ActionState::Done).await;
            let ended = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
            let _ = self.entry_on(&mut sink, thread, |seq| EntryFrame { turn: Some(ended), ..piece(thread, seq, 0, false) }).await;
        }
        drop(sink);
        self.touch();
    }

    /// The hub's interrupt for a thread: every turn told there stopped, and
    /// the turn ended as a harness's stopped turn ends; a turn the hub started
    /// that nothing tells is ended too. With the line held, so no stopped turn
    /// is cut between taking a piece's number and sending it. Says whether
    /// there was one to stop.
    async fn interrupt(&self, thread: &ThreadId) -> bool {
        let mut sink = self.sink.lock().await;
        let (stopped, taken, open) = {
            let mut threads = self.threads.lock().unwrap();
            let stopped = threads.telling.remove(thread).unwrap_or_default();
            let taken = threads.taken.remove(thread);
            if !stopped.is_empty() || taken {
                threads.streaming.insert(thread.clone(), false);
            }
            let open: Vec<_> = stopped.iter().filter_map(|(told, _)| threads.open.remove(told)).collect();
            (stopped, taken, open)
        };
        for (_, task) in &stopped {
            task.abort();
        }
        let ends = !stopped.is_empty() || taken;
        if ends {
            // What the stopped turns left open is closed first, failed, as a
            // node closes a stopped turn's calls that never returned.
            for blocks in open {
                self.close_open(&mut sink, thread, blocks, ActionState::Failed).await;
            }
            let ended = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("it was stopped".into()), how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false, turn_id: None };
            let _ = self.entry_on(&mut sink, thread, |seq| EntryFrame { turn: Some(ended), ..piece(thread, seq, 0, false) }).await;
        }
        drop(sink);
        self.touch();
        ends
    }

    /// A turn's subagent calls still open, each said again closed with its last
    /// entry, on the line already held: a call still running stands as
    /// `state` (its nested subagents still running with it), with the node's
    /// mark that the turn's end closed it, as `entries.rs` `close_action`
    /// says it.
    async fn close_open(&self, sink: &mut SplitSink<WebSocketStream<TcpStream>, Message>, thread: &ThreadId, open: OpenBlocks, state: ActionState) {
        for (block, (entry, tool)) in open {
            let (entry, detail) = closed(entry, tool, state);
            if self.entry_on(sink, thread, |seq| EntryFrame { entry: Some(entry), detail, ..piece(thread, seq, block, false) }).await.is_err() {
                return;
            }
        }
    }

    /// The next number in a thread, taken.
    fn next(&self, thread: &ThreadId) -> u64 {
        let mut threads = self.threads.lock().unwrap();
        let seq = threads.sent.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    async fn wait_for<T>(&self, within: Duration, mut test: impl FnMut(&Threads) -> Option<T>) -> Result<T, String> {
        let mut moved = self.moved.subscribe();
        let deadline = tokio::time::Instant::now() + within;
        loop {
            if let Some(found) = test(&self.threads.lock().unwrap()) {
                return Ok(found);
            }
            match tokio::time::timeout_at(deadline, moved.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Err("the node stopped".into()),
                Err(_) => return Err("not in time".into()),
            }
        }
    }
}

fn piece(thread: &ThreadId, seq: u64, block: u64, open: bool) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at: (now_micros() / 1000) as _,
        block,
        open,
        entry: None,
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

/// An open subagent call's last entry as its turn's end closes it: still
/// running, it stands as `state`, and so does each subagent under it still
/// running; its detail says the node closed it. Anything else is said again
/// as it was, closed.
fn closed(entry: EntryBody, tool: Option<String>, state: ActionState) -> (EntryBody, Option<ActionDetail>) {
    fn settle(run: &mut SubagentRun, state: ActionState) {
        for child in &mut run.children {
            if child.state.is_none_or(|was| was == ActionState::Running) {
                child.state = Some(state);
            }
            settle(child, state);
        }
    }
    match entry {
        EntryBody::Action { label, state: ActionState::Running, output, job, mut subagent, category, tool_id, visibility, integration, row_hint, .. } => {
            if let Some(run) = subagent.as_mut() {
                settle(run, state);
            }
            let detail = ActionDetail { tool: tool.unwrap_or_else(|| "stand_in".into()), closed_by_node: true, ..ActionDetail::default() };
            (EntryBody::Action { label, state, output, job, subagent, category, tool_id, visibility, integration, row_hint, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }, Some(detail))
        }
        entry => (entry, None),
    }
}

/// A turn's pieces: `block` is the text's block, or with none the number of
/// its first piece of text.
async fn stream(node: Arc<Node>, thread: ThreadId, told: u64, count: u64, every: Duration, block: Option<u64>) {
    let started = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
    let first = node.entry(&thread, |seq| EntryFrame { turn: Some(started), ..piece(&thread, seq, 0, false) }).await.unwrap_or(0);
    let block = block.unwrap_or(first + 1);
    // An interval of nothing is no interval: one a millisecond at most.
    let mut tick = tokio::time::interval(every.max(Duration::from_millis(1)));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    for n in 0..count {
        tick.tick().await;
        let text = format!("t={} ", now_micros());
        if node.entry(&thread, |seq| EntryFrame { entry: Some(EntryBody::Text { text }), ..piece(&thread, seq, block, n + 1 < count) }).await.is_err() {
            break;
        }
    }
    node.told_end(&thread, told).await;
}

/// A turn told entry by entry, as a harness would: its start, each entry
/// (the words of a text or a thought streamed a few characters at a time in
/// one block), its end. For a client to draw something that reads like work.
async fn say(node: Arc<Node>, thread: ThreadId, told: u64, entries: Vec<EntryBody>, every: Duration, chunk: usize) {
    let started = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
    let _ = node.entry(&thread, |seq| EntryFrame { turn: Some(started), ..piece(&thread, seq, 0, false) }).await;
    if say_entries(&node, &thread, entries, every, chunk).await {
        node.told_end(&thread, told).await;
    }
}

/// Entries written into the turn open in a thread (`say` with `join`), as a
/// node writes a line's message that comes in while its harness works: no
/// start or end of their own, so they never end a turn they are not.
async fn say_into(node: Arc<Node>, thread: ThreadId, entries: Vec<EntryBody>, every: Duration, chunk: usize) {
    say_entries(&node, &thread, entries, every, chunk).await;
    node.touch();
}

/// Each entry sent, text and thinking streamed `chunk` characters at a time,
/// `every` apart. False once the line is gone.
async fn say_entries(node: &Arc<Node>, thread: &ThreadId, entries: Vec<EntryBody>, every: Duration, chunk: usize) -> bool {
    let thread = thread.clone();
    for entry in entries {
        let streamed = match &entry {
            EntryBody::Text { text } | EntryBody::Thinking { text } => Some((matches!(entry, EntryBody::Text { .. }), text.clone())),
            _ => None,
        };
        match streamed {
            Some((is_text, text)) => {
                let chars: Vec<char> = text.chars().collect();
                let parts: Vec<String> = chars.chunks(chunk.max(1)).map(|c| c.iter().collect()).collect();
                let mut block = None;
                for (n, part) in parts.iter().enumerate() {
                    let body = if is_text { EntryBody::Text { text: part.clone() } } else { EntryBody::Thinking { text: part.clone() } };
                    let open = n + 1 < parts.len();
                    let sent = node.entry(&thread, |seq| EntryFrame { entry: Some(body), ..piece(&thread, seq, *block.get_or_insert(seq), open) }).await;
                    if sent.is_err() {
                        return false;
                    }
                    tokio::time::sleep(every).await;
                }
            }
            None => {
                // An action carries what it was given and what it returned beside the transcript, as a harness's
                // does: a client opens it to read them (`detail`).
                let detail = match &entry {
                    EntryBody::Action { label, .. } => Some(ActionDetail {
                        tool: "stand_in".into(),
                        input: Some(json!({ "question": label })),
                        output: Some(format!("Done: {label}.")),
                        exit_code: Some(0),
                        closed_by_node: false,
                        ..ActionDetail::default()
                    }),
                    _ => None,
                };
                if node.entry(&thread, |seq| EntryFrame { entry: Some(entry), detail, ..piece(&thread, seq, seq, false) }).await.is_err() {
                    return false;
                }
                tokio::time::sleep(every * 10).await;
            }
        }
    }
    true
}

/// One piece of a played turn.
#[derive(serde::Deserialize)]
struct Step {
    /// Its block by name: the first piece of a name gives the block its number.
    #[serde(default)]
    block: Option<String>,
    #[serde(default)]
    open: bool,
    entry: EntryBody,
    #[serde(default)]
    detail: Option<ActionDetail>,
    /// How long after the piece before it.
    #[serde(default)]
    wait_ms: u64,
}

/// A turn played piece by piece (`play`): what a node sends while a harness works.
async fn play(node: Arc<Node>, thread: ThreadId, told: u64, steps: Vec<Step>, hold: Duration) {
    let started = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
    let _ = node.entry(&thread, |seq| EntryFrame { turn: Some(started), ..piece(&thread, seq, 0, false) }).await;
    let mut blocks: HashMap<String, u64> = HashMap::new();
    let mut tools: HashMap<u64, String> = HashMap::new();
    for step in steps {
        tokio::time::sleep(Duration::from_millis(step.wait_ms)).await;
        let name = step.block.clone();
        let sent = node
            .entry(&thread, |seq| {
                let block = match name {
                    Some(name) => *blocks.entry(name).or_insert(seq),
                    None => seq,
                };
                if let Some(detail) = &step.detail {
                    tools.insert(block, detail.tool.clone());
                }
                // Kept as it is sent, with the line held: an interrupt, which
                // holds the line too, finds every block left open.
                let mut threads = node.threads.lock().unwrap();
                let open = threads.open.entry(told).or_default();
                if step.open && matches!(&step.entry, EntryBody::Action { subagent: Some(_), .. }) {
                    open.insert(block, (step.entry.clone(), tools.get(&block).cloned()));
                } else {
                    open.remove(&block);
                }
                drop(threads);
                EntryFrame { entry: Some(step.entry), detail: step.detail, ..piece(&thread, seq, block, step.open) }
            })
            .await;
        if sent.is_err() {
            return;
        }
    }
    tokio::time::sleep(hold).await;
    node.told_end(&thread, told).await;
}

/// A long history told at once: `turns` turns, each its start, the entries
/// given (whole, not streamed) and its end. For measuring a client on a
/// thread of thousands of entries.
async fn history(node: Arc<Node>, thread: ThreadId, entries: Vec<EntryBody>, turns: u64) {
    for _ in 0..turns {
        let started = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
        if node.entry(&thread, |seq| EntryFrame { turn: Some(started), ..piece(&thread, seq, 0, false) }).await.is_err() {
            return;
        }
        for entry in &entries {
            if node.entry(&thread, |seq| EntryFrame { entry: Some(entry.clone()), ..piece(&thread, seq, seq, false) }).await.is_err() {
                return;
            }
        }
        let ended = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
        let _ = node.entry(&thread, |seq| EntryFrame { turn: Some(ended), ..piece(&thread, seq, 0, false) }).await;
    }
    node.threads.lock().unwrap().streaming.insert(thread, false);
    node.touch();
}

/// The words that mark a message whose turn the node takes only after a while.
const SLOW_TURN: &str = "(slow turn)";

/// How long the node waits before it takes a turn whose message says [`SLOW_TURN`] (`PILL_STAND_IN_TURN_MS`):
/// none, at once. Every other turn is taken at once, so none holds a slot longer than it would.
fn turn_wait(turn: &pill_proto::wire::StartTurn) -> Option<Duration> {
    if !turn.message.text.contains(SLOW_TURN) {
        return None;
    }
    std::env::var("PILL_STAND_IN_TURN_MS").ok().and_then(|v| v.parse().ok()).map(Duration::from_millis)
}

/// A turn the hub started, taken: told by the demo from here, or streamed where `--auto` says.
fn take_turn(node: &Arc<Node>, turn: &pill_proto::wire::StartTurn) {
    let auto = {
        let mut threads = node.threads.lock().unwrap();
        threads.turns.entry(turn.thread.clone()).or_default().push((turn.id.clone(), turn.message.text.clone()));
        threads.taken.insert(turn.thread.clone());
        if !turn.message.mentions.is_empty() {
            threads.tags.insert(turn.id.clone(), serde_json::to_value(&turn.message.mentions).unwrap_or_default());
        }
        node.auto.filter(|_| threads.auto_turns.insert(turn.id.clone()))
    };
    if let Some((count, every)) = auto {
        let thread = turn.thread.clone();
        // Named: a stop can land once the lock above is let go (a slow turn is taken beside the reader), and a turn
        // stopped by then is not streamed.
        node.tell(&turn.thread, Some(turn.id.as_str()), |told| stream(node.clone(), thread, told, count, every, None));
    }
}

/// Reads what the hub sends: acknowledgements, turns, and orders it
/// answers as done.
async fn read(node: Arc<Node>, mut incoming: futures_util::stream::SplitStream<WebSocketStream<TcpStream>>) {
    while let Some(Ok(message)) = incoming.next().await {
        let Message::Text(text) = message else { continue };
        let Ok(frame) = serde_json::from_str::<HubFrame>(&text) else { continue };
        match &frame {
            HubFrame::Ack(ack) => {
                let mut threads = node.threads.lock().unwrap();
                let acked = threads.acked.entry(ack.thread.clone()).or_insert(0);
                *acked = (*acked).max(ack.seq);
            }
            // Files on this machine, read as a node reads them.
            HubFrame::ListFolder(order) => {
                // A member's own listing, as the node reads it: anything there.
                let page = if order.unrestricted { pill_files::list_unrestricted(order) } else { pill_files::list(order) };
                let _ = node.send(&NodeFrame::FolderPage(page)).await;
            }
            HubFrame::ReadFile(order) => {
                let piece = if order.unrestricted { pill_files::read_unrestricted(order) } else { pill_files::read(order) };
                let _ = node.send(&NodeFrame::FilePiece(piece)).await;
            }
            // A stand-in keeps no checkpoints: a rewind is of the conversation alone.
            HubFrame::ReadRewind(order) => {
                let frame = pill_proto::wire::RewindFrame::to(order.id.clone(), order.thread.clone());
                let _ = node.send(&NodeFrame::Rewind(frame)).await;
            }
            HubFrame::Rewind(order) => {
                let frame = pill_proto::wire::RewindFrame::to(order.id.clone(), order.thread.clone());
                let _ = node.send(&NodeFrame::Rewind(frame)).await;
            }
            HubFrame::ReadChanges(order) => {
                let (folder, order) = (node.changes.clone(), order.clone());
                let frame = tokio::task::spawn_blocking(move || changes_in(folder.as_deref(), &order)).await;
                if let Ok(frame) = frame {
                    let _ = node.send(&NodeFrame::Changes(frame)).await;
                }
            }
            // A harness's own sign-in: its address, then how it ended. It is
            // answered by those frames, not as an order done.
            HubFrame::SignIn(order) => {
                let link = format!("https://accounts.example/sign-in?account={}", order.account.replace(' ', "+"));
                let started = SignInLinkFrame { id: order.id.clone(), account: order.account.clone(), link, code: Some("WXYZ-1234".into()) };
                let _ = node.send(&NodeFrame::SignInLink(started)).await;
                let after = std::env::var("PILL_STAND_IN_SIGN_IN_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
                let (node, id, account) = (node.clone(), order.id.clone(), order.account.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(after)).await;
                    let _ = node.send(&NodeFrame::SignInEnded(SignInEndedFrame { id, account, failed: None })).await;
                });
            }
            // A thread the hub made from another's conversation (a fork): what it says
            // here is numbered after the copy the hub holds, as a node does.
            HubFrame::CreateThread(create) if create.base > 0 => {
                let mut threads = node.threads.lock().unwrap();
                let sent = threads.sent.entry(create.thread.clone()).or_insert(0);
                *sent = (*sent).max(create.base);
                let acked = threads.acked.entry(create.thread.clone()).or_insert(0);
                *acked = (*acked).max(create.base);
            }
            // The member's settings for its Isolated VM: off stops its VMs.
            HubFrame::Settings(settings) => {
                // Its computer use runs under the member's settings, said back.
                let cua = node.cua.as_ref().map(|cua| {
                    let mut cua = cua.lock().unwrap();
                    cua.status.settings = settings.computer_use();
                    cua.status.clone()
                });
                if let Some(status) = cua {
                    let _ = node.send(&NodeFrame::Cua(status)).await;
                }
                let report = {
                    let mut vm = node.vm.lock().unwrap();
                    vm.as_mut().map(|vm| {
                        vm.settings = settings.vm.unwrap_or_default();
                        if !vm.settings.enabled {
                            vm.active.clear();
                        }
                        vm.clone()
                    })
                };
                if let Some(report) = report {
                    let _ = node.send(&NodeFrame::Vm(report)).await;
                }
            }
            HubFrame::VmStop(order) => {
                let report = node.vm.lock().unwrap().as_mut().map(|vm| {
                    vm.active.retain(|v| v.id != order.vm);
                    vm.clone()
                });
                if let Some(report) = report {
                    let _ = node.send(&NodeFrame::Vm(report)).await;
                }
            }
            // `stand-in:stream [parts]`: a long-running job printing pieces of
            // every size (a line to a few dozen) a few times a second until it
            // has printed them all or is stopped, as a build or a test run
            // prints, for the tests that follow a job's output as it streams.
            HubFrame::RunJob(order) if order.command.starts_with("stand-in:stream") => {
                use pill_proto::wire::{JobOut, JobOutKind, JobStream};
                let parts: usize = order.command.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(600);
                let (node, job) = (node.clone(), order.job.clone());
                tokio::spawn(async move {
                    let say = |out: JobOutKind| NodeFrame::JobOut(JobOut { job: job.clone(), out });
                    let _ = node.send(&say(JobOutKind::Started)).await;
                    let mut line = 0usize;
                    for part in 0..parts {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if STOPPED_JOBS.lock().unwrap().contains(&job) {
                            return;
                        }
                        let lines = [1usize, 2, 4, 24, 1, 3, 2, 1, 6, 2][part % 10];
                        let mut text = String::new();
                        for _ in 0..lines {
                            line += 1;
                            text.push_str(&format!("\u{1b}[2m{line:>6}\u{1b}[0m compiling crate-{} v0.{}.{} ({} of {parts})\n", line % 97, line % 13, line % 7, part + 1));
                        }
                        let stream = if part % 17 == 16 { JobStream::Stderr } else { JobStream::Stdout };
                        let _ = node.send(&say(JobOutKind::Printed { stream, text })).await;
                    }
                    let _ = node.send(&say(JobOutKind::Ended { exit_code: Some(0), stopped: false })).await;
                });
            }
            // `stand-in:fail [silent]`: a job cut by its machine's own stop, for a reason longer than a phone's line:
            // after it printed, or (`silent`) with nothing printed.
            HubFrame::RunJob(order) if order.command.starts_with("stand-in:fail") => {
                use pill_proto::wire::{JobOut, JobOutKind, JobStream, job_stopped_reason};
                let say = |out: JobOutKind| NodeFrame::JobOut(JobOut { job: order.job.clone(), out });
                let _ = node.send(&say(JobOutKind::Started)).await;
                if !order.command.ends_with("silent") {
                    let _ = node.send(&say(JobOutKind::Printed { stream: JobStream::Stdout, text: "compiling\n".into() })).await;
                }
                let _ = node.send(&say(JobOutKind::Failed { reason: job_stopped_reason("the node is restarting on version 0.1.1-redpill.40") })).await;
            }
            // A command run for a thread: said as run, never run (the stand-in runs nothing),
            // in colour on stdout and a line on stderr, then done.
            HubFrame::RunJob(order) => {
                use pill_proto::wire::{JobOut, JobOutKind, JobStream};
                let job = order.job.clone();
                let say = |out: JobOutKind| NodeFrame::JobOut(JobOut { job: job.clone(), out });
                let _ = node.send(&say(JobOutKind::Started)).await;
                let _ = node.send(&say(JobOutKind::Printed { stream: JobStream::Stdout, text: format!("\u{1b}[32mran\u{1b}[0m {}\n", order.command) })).await;
                // With its vaults, what a job is given is printed whole, as a
                // careless command might: the hub hides each value.
                if vaults() && !order.env.is_empty() {
                    let text: String = order.env.iter().map(|(name, value)| format!("{name}={value}\n")).collect();
                    let _ = node.send(&say(JobOutKind::Printed { stream: JobStream::Stdout, text })).await;
                }
                let _ = node.send(&say(JobOutKind::Printed { stream: JobStream::Stderr, text: "a line on stderr\n".into() })).await;
                let _ = node.send(&say(JobOutKind::Ended { exit_code: Some(0), stopped: false })).await;
            }
            HubFrame::StopJob(order) => {
                use pill_proto::wire::{JobOut, JobOutKind};
                STOPPED_JOBS.lock().unwrap().insert(order.job.clone());
                let _ = node.send(&NodeFrame::JobOut(JobOut { job: order.job.clone(), out: JobOutKind::Ended { exit_code: None, stopped: true } })).await;
            }
            HubFrame::Integration(order) if vaults() => {
                let (node, order) = (node.clone(), order.clone());
                tokio::spawn(async move {
                    let result = vault_answer(&order.op).await;
                    let _ = node.send(&NodeFrame::IntegrationAnswer(pill_proto::integrations_exec::IntegrationAnswer { id: order.id, result })).await;
                });
                continue;
            }
            HubFrame::Integration(order) if plugins().is_some() => {
                let result = plugin_answer(&order.op);
                let _ = node.send(&NodeFrame::IntegrationAnswer(pill_proto::integrations_exec::IntegrationAnswer { id: order.id.clone(), result })).await;
                continue;
            }
            HubFrame::VaultSyncProbe(order) if logins().is_some() => {
                use pill_proto::vault::{ProbeState, ProviderProbe};
                let found = logins().unwrap_or_default().into_keys().filter(|p| order.provider.is_none_or(|only| only == *p)).map(|provider| ProviderProbe { provider, state: ProbeState::Ready, detail: None, supports_writeback: true, node: None }).collect();
                let _ = node.send(&NodeFrame::VaultSyncProbed(pill_proto::wire::VaultSyncProbed { id: order.id.clone(), ok: true, found, error: None })).await;
                continue;
            }
            HubFrame::VaultSyncPull(order) if logins().is_some() => {
                let items = logins().and_then(|mut all| all.remove(&order.provider)).unwrap_or_default();
                let _ = node.send(&NodeFrame::VaultSyncBatch(pill_proto::wire::VaultSyncBatch { id: order.id.clone(), ok: true, items, complete: true, supports_writeback: true, truncated: false, error: None, detail: None, not_kept: None })).await;
                continue;
            }
            HubFrame::ToolResult(result) => {
                node.threads.lock().unwrap().results.insert(result.call.clone(), (result.content.clone(), result.error.clone()));
            }
            // Taken only after a while where `turn_wait` says, as a node waking a stopped harness takes a turn: until
            // then the thread runs with its message still in the queue. The rest is read meanwhile.
            HubFrame::StartTurn(turn) if turn_wait(turn).is_some() => {
                let (node, turn, id) = (node.clone(), turn.clone(), serde_json::from_str::<Value>(&text).ok().and_then(|v| v["id"].as_str().map(str::to_owned)));
                tokio::spawn(async move {
                    tokio::time::sleep(turn_wait(&turn).unwrap_or_default()).await;
                    take_turn(&node, &turn);
                    if let Some(id) = id {
                        let _ = node.send(&NodeFrame::Applied(Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
                    }
                    node.touch();
                });
                continue;
            }
            HubFrame::StartTurn(turn) => take_turn(&node, turn),
            // A stop, as a node stops a harness's turn: what it was telling there cut off, the turn ended as
            // stopped, then the order answered as done (below).
            HubFrame::Interrupt(order) => {
                node.interrupt(&order.thread).await;
            }
            // The answer to a remote computer-use call of this node's thread.
            HubFrame::CuaRpcReply(reply) => {
                node.threads.lock().unwrap().cua_replies.insert(reply.req_id.clone(), serde_json::to_value(reply).unwrap_or_default());
                node.touch();
                continue;
            }
            // The member's stop or release lets go of the desktop.
            HubFrame::Cua(order) => {
                use pill_proto::cua::CuaControl;
                let status = node.cua.as_ref().and_then(|cua| {
                    let mut cua = cua.lock().unwrap();
                    if let CuaControl::Takeover { thread, controller } = &order.control {
                        if cua.status.lease.holder.as_ref() != Some(thread) {
                            return None;
                        }
                        cua.status.lease.controller = *controller;
                        cua.status.lease.human_since = (!controller.is_agent()).then_some(now_micros() as i64 / 1000);
                        return Some(cua.status.clone());
                    }
                    let lets_go = match &order.control {
                        CuaControl::StopThread { thread } => cua.status.lease.holder.as_ref() == Some(thread),
                        CuaControl::ReleaseLease => true,
                        _ => false,
                    };
                    lets_go.then(|| {
                        cua.status.lease = Default::default();
                        cua.hold += 1;
                        cua.status.clone()
                    })
                });
                if let Some(status) = status {
                    let _ = node.send(&NodeFrame::Cua(status)).await;
                }
            }
            // What the person who took the desktop over does on it.
            HubFrame::CuaInput(order) => {
                if let Some(cua) = node.cua.as_ref() {
                    cua.lock().unwrap().inputs.push(serde_json::to_value(&order.event).unwrap_or_default());
                }
            }
            // A remote call is answered as the driver would, done.
            HubFrame::CuaRpcReq(req) => {
                let result = match &req.op {
                    pill_proto::remote_cua::CuaRpcOp::ListTools => json!({ "tools": [] }),
                    pill_proto::remote_cua::CuaRpcOp::Call { name, .. } => json!({ "content": [{ "type": "text", "text": format!("{name} done") }] }),
                };
                let _ = node.send(&NodeFrame::CuaRpcReply(pill_proto::remote_cua::CuaRpcReply::done(req.req_id.clone(), result))).await;
                continue;
            }
            _ => {}
        }
        // Every order with an id is answered as done.
        let id = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["id"].as_str().map(str::to_owned));
        let answers = !matches!(
            frame,
            HubFrame::Ack(_)
                | HubFrame::Welcome(_)
                | HubFrame::ToolResult(_)
                | HubFrame::ListFolder(_)
                | HubFrame::ReadFile(_)
                | HubFrame::ReadChanges(_)
                | HubFrame::ReadRewind(_)
                | HubFrame::Rewind(_)
                | HubFrame::SignIn(_)
                | HubFrame::CuaTargets(_)
                | HubFrame::CuaWatch(_)
                | HubFrame::CuaInput(_)
                | HubFrame::CuaRpcCancel(_)
                | HubFrame::CuaRpcReply(_)
                | HubFrame::CuaEntry(_)
                | HubFrame::CuaRemoteTurnEnded(_)
                | HubFrame::Unknown
        );
        if let (Some(id), true) = (id, answers) {
            let _ = node.send(&NodeFrame::Applied(Applied { id, ok: true, error: None, stopped: false, rotated: false })).await;
        }
        node.touch();
    }
    node.moved.send_modify(|n| *n += 1);
    eprintln!("the hub closed the line");
    std::process::exit(3);
}

/// Whether it keeps vaults (`PILL_STAND_IN_VAULTS=1`).
fn vaults() -> bool {
    std::env::var("PILL_STAND_IN_VAULTS").is_ok_and(|v| v == "1")
}

/// Whether it reads plugin files (`PILL_STAND_IN_PLUGINS=1`), and holds a
/// call from another machine in a sandbox (`=unconfined`: it reads them and
/// holds none). None where it is unset.
fn plugins() -> Option<bool> {
    std::env::var("PILL_STAND_IN_PLUGINS").ok().filter(|v| !v.is_empty()).map(|v| v != "unconfined")
}

/// Why a real machine refuses a plugin file for what it says, before the hub
/// reads it: in its own words (`plugin_check`, crates/node/src/integrations.rs),
/// so a screen here meets the sentence it meets there. Its icon is not looked at.
fn plugin_text_wrong(text: &str) -> Option<String> {
    use pill_proto::integrations_exec::{is_reserved_built_in_id, reserved_id_refused, PLUGIN_FILE};
    let manifest: Value = match serde_json::from_str(text) {
        Ok(manifest) => manifest,
        Err(err) => return Some(format!("{PLUGIN_FILE} is not JSON: {err}")),
    };
    let Some(fields) = manifest.as_object() else { return Some(format!("{PLUGIN_FILE} is not a JSON object")) };
    if fields.get("kind").and_then(Value::as_str) != Some("integration") {
        return Some(format!("{PLUGIN_FILE} is not an integration's manifest (\"kind\": \"integration\")"));
    }
    let Some(id) = fields.get("id").and_then(Value::as_str) else { return Some(format!("{PLUGIN_FILE} names no id")) };
    match pill_proto::integration_id_check(id) {
        Ok(id) => is_reserved_built_in_id(&id).then(reserved_id_refused),
        Err(why) => Some(why),
    }
}

/// A plugin file read as a real machine reads it: as it is on this one, by
/// its real path. Nothing else of an integration's is done here.
fn plugin_answer(op: &pill_proto::integrations_exec::IntegrationOp) -> pill_proto::integrations_exec::IntegrationResult {
    use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult};
    let IntegrationOp::PluginCheck { file } = op else { return IntegrationResult::Refused { reason: "the stand-in only reads plugin files".into() } };
    let read = std::fs::canonicalize(file).and_then(|path| std::fs::read_to_string(&path).map(|text| (path, text)));
    match read {
        Ok((_, manifest_json)) if plugin_text_wrong(&manifest_json).is_some() => IntegrationResult::Refused { reason: plugin_text_wrong(&manifest_json).unwrap_or_default() },
        Ok((path, manifest_json)) => IntegrationResult::PluginChecked { manifest_json, canonical_file: path.to_string_lossy().into_owned(), icon_svg: None },
        Err(why) => IntegrationResult::Refused { reason: format!("no file at {file}: {why}") },
    }
}

/// The made-up logins it syncs, by manager (`PILL_STAND_IN_LOGINS`): none
/// where it is unset, or its file cannot be read.
fn logins() -> Option<HashMap<pill_proto::vault::VaultProvider, Vec<pill_proto::vault::ExternalItem>>> {
    serde_json::from_slice(&std::fs::read(std::env::var_os("PILL_STAND_IN_LOGINS")?).ok()?).ok()
}

/// How long an unlock whose credential starts with `hold` is thought about.
const VAULT_HOLD: Duration = Duration::from_secs(8);

/// The vaults opened here, by integration and profile: nothing of what
/// opened them.
static OPEN_VAULTS: std::sync::LazyLock<Mutex<std::collections::HashSet<(String, String)>>> = std::sync::LazyLock::new(Default::default);

/// A vault order answered as a real machine answers it.
async fn vault_answer(op: &pill_proto::integrations_exec::IntegrationOp) -> pill_proto::integrations_exec::IntegrationResult {
    use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec, SecretString};
    let key = |run: &IntegrationRunSpec| (run.integration_id.clone(), run.profile.clone());
    let refused = |reason: &str| IntegrationResult::Refused { reason: reason.into() };
    match op {
        IntegrationOp::VaultUnlock { run, credential, ttl_secs, .. } => {
            let held = credential.expose().starts_with("hold");
            if held {
                tokio::time::sleep(VAULT_HOLD).await;
            }
            if held || credential.expose().starts_with("wrong") {
                return refused("Bitwarden did not unlock: check the master password");
            }
            OPEN_VAULTS.lock().unwrap().insert(key(run));
            IntegrationResult::VaultUnlocked { expires_in_secs: *ttl_secs }
        }
        IntegrationOp::VaultFetchItem { run, .. } => match OPEN_VAULTS.lock().unwrap().remove(&key(run)) {
            true => IntegrationResult::VaultItem { value: SecretString::new("stand-in-leased-value") },
            false => refused("the vault is locked: unlock it in Inbox first"),
        },
        IntegrationOp::VaultLock { run, .. } => {
            OPEN_VAULTS.lock().unwrap().remove(&key(run));
            IntegrationResult::VaultLocked
        }
        IntegrationOp::Probe { .. } => IntegrationResult::Probed { found: true, ok: true, reason: None },
        _ => refused("the stand-in runs no integration"),
    }
}

/// What a folder has not committed, as a node answers a read of changes:
/// each file with its git status, its counts and its own patch.
fn changes_in(folder: Option<&std::path::Path>, order: &ReadChanges) -> ChangesFrame {
    let base = ChangesFrame::to(order.id.clone(), order.thread.clone());
    let Some(folder) = folder else {
        return ChangesFrame { error: Some("this node keeps no changes".into()), ..base };
    };
    let git = |args: &[&str]| -> Result<String, String> {
        let out = std::process::Command::new("git").arg("-C").arg(folder).args(args).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let read = || -> Result<ChangesFrame, String> {
        let statuses = git(&["diff", "HEAD", "-M", "--name-status"])?;
        let patch = git(&["diff", "HEAD", "-M"])?;
        let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|b| b.trim().to_owned()).filter(|b| !b.is_empty() && b != "HEAD");
        // The patch cut into each file's, by the path after ` b/`.
        let mut patches: HashMap<String, String> = HashMap::new();
        let mut current: Option<String> = None;
        for line in patch.split_inclusive('\n') {
            if let Some(rest) = line.strip_prefix("diff --git ") {
                let path = rest.trim_end().rsplit_once(" b/").map(|(_, path)| path.to_owned()).unwrap_or_default();
                patches.insert(path.clone(), String::new());
                current = Some(path);
            }
            if let Some(text) = current.as_ref().and_then(|path| patches.get_mut(path)) {
                text.push_str(line);
            }
        }
        let mut files = Vec::new();
        for line in statuses.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let (Some(code), Some(last)) = (parts.first(), parts.last()) else { continue };
            let status = match code.chars().next() {
                Some('A') => "added",
                Some('D') => "deleted",
                Some('R') => "renamed",
                Some('C') => "copied",
                _ => "modified",
            };
            let path = (*last).to_owned();
            let text = patches.remove(&path).unwrap_or_default();
            let binary = text.lines().any(|l| l.starts_with("Binary files "));
            let body = text.lines().skip_while(|l| !l.starts_with("@@"));
            let (mut additions, mut deletions) = (0u32, 0u32);
            for l in body {
                if l.starts_with('+') {
                    additions += 1;
                } else if l.starts_with('-') {
                    deletions += 1;
                }
            }
            let old_path = (parts.len() == 3).then(|| parts[1].to_owned());
            files.push(ChangedFile { path, old_path, status: status.into(), additions, deletions, binary, patch: if binary { String::new() } else { text } });
        }
        let additions = files.iter().map(|f| f.additions).sum();
        let deletions = files.iter().map(|f| f.deletions).sum();
        Ok(ChangesFrame { branch, files, additions, deletions, ..base.clone() })
    };
    read().unwrap_or_else(|why| ChangesFrame { error: Some(why), ..base })
}

fn arg(name: &str) -> Option<String> {
    std::env::args().skip_while(|arg| arg != name).nth(1)
}

/// `--auto <count>:<every_ms>`. A millisecond at least between pieces.
fn auto_of(text: &str) -> (u64, Duration) {
    let (count, every) = text.split_once(':').expect("--auto is <count>:<every_ms>");
    let every: u64 = every.parse().expect("--auto: milliseconds");
    (count.parse().expect("--auto: a count"), Duration::from_millis(every.max(1)))
}

/// Pieces sent and acknowledged over every thread, the turns taken (each
/// once, however often the hub sent it), and the streams going on.
fn totals(threads: &Threads) -> Value {
    let sent: u64 = threads.sent.values().sum();
    let acked: u64 = threads.acked.values().sum();
    let turns: std::collections::HashSet<&str> = threads.turns.values().flatten().map(|(id, _)| id.as_str()).collect();
    let streaming = threads.streaming.values().filter(|on| **on).count();
    json!({ "sent": sent, "acked": acked, "turns": turns.len(), "threads": threads.sent.len(), "streaming": streaming })
}

fn thread_arg(request: &Value) -> Result<ThreadId, String> {
    ThreadId::parse(request["thread"].as_str().ok_or("no `thread`")?).map_err(|e| e.to_string())
}

async fn handle(node: &Arc<Node>, request: &Value) -> Result<Value, String> {
    let num = |name: &str, default: u64| request[name].as_u64().unwrap_or(default);
    match request["op"].as_str().ok_or("no `op`")? {
        "turn" => {
            let thread = thread_arg(request)?;
            let after = request["after"].as_str().map(str::to_owned);
            let (id, text) = node
                .wait_for(Duration::from_millis(num("within_ms", 20_000)), |t| {
                    t.turns.get(&thread).and_then(|turns| turns.last().cloned()).filter(|(id, _)| Some(id) != after.as_ref())
                })
                .await?;
            let tags = node.threads.lock().unwrap().tags.get(&id).cloned().unwrap_or_else(|| json!([]));
            Ok(json!({ "turn": id, "text": text, "mentions": tags }))
        }
        "stream" => {
            let thread = thread_arg(request)?;
            let every = Duration::from_millis(num("every_ms", 20));
            let (count, block) = (num("count", 100), num("block", 1));
            let told = node.tell(&thread, request["turn"].as_str(), |told| stream(node.clone(), thread.clone(), told, count, every, Some(block)));
            Ok(json!({ "started": told.is_some() }))
        }
        "say" => {
            // `join`: written as a node writes what comes in from outside its
            // turns (a line's message, an older node's): into the turn open
            // in the thread, if one is, with no start or end of its own. A turn
            // of its own told beside the hub's would end the hub's turn with
            // its own end (an end names no turn), and the hub's own end would
            // then end the next turn the hub starts before it is told, its
            // message taken from the queue and never written. With no turn
            // open it is a turn of its own, as before. Given the `turn` it is
            // for, it joins that one alone, never one the hub started since.
            // `wait`: answered once all of it is sent on the line, not once
            // the hub has acknowledged or applied it. A turn of its own is let
            // go of (`told_end`) just before its end mark is sent, so this may
            // answer a moment before that mark leaves. To wait for the hub,
            // read it or a client, or ask here: `streamed` after a turn of its
            // own; after what joined, `last` until its `acked` reaches the
            // `sent` it first gave. `streamed` would wait for the whole turn it
            // joined, and in vain (120 s) for one no one tells.
            let thread = thread_arg(request)?;
            let entries: Vec<EntryBody> = serde_json::from_value(request["entries"].clone()).map_err(|e| format!("`entries`: {e}"))?;
            let every = Duration::from_millis(num("every_ms", 30));
            let chunk = num("chunk", 6) as usize;
            let (join, wait) = (request["join"].as_bool().unwrap_or(false), request["wait"].as_bool().unwrap_or(false));
            let (of, within) = (request["turn"].as_str(), Duration::from_millis(num("within_ms", 60_000)));
            let open = join && {
                let threads = node.threads.lock().unwrap();
                Node::turn_open(&threads, &thread) && of.is_none_or(|of| Node::taken_open(&threads, &thread, of))
            };
            if open {
                // Not kept in `telling`: a line's message comes from outside
                // the harness, so a stop of its turn does not cut it. The turn
                // may end between the look above and the first piece: harmless,
                // as what joins sends no turn marks.
                let mut task = tokio::spawn(say_into(node.clone(), thread.clone(), entries, every, chunk));
                if wait {
                    match tokio::time::timeout(within, &mut task).await {
                        Ok(done) => done.map_err(|e| e.to_string())?,
                        Err(_) => {
                            // Cut with the line held, as an interrupt cuts: never
                            // between taking a piece's number and sending it. A
                            // piece stuck on a line the hub no longer reads holds
                            // it for as long as that lasts, so the cut is a task of
                            // its own, waited for a second at most. Past that it is
                            // let go of, not aborted: it still cuts, line in hand,
                            // if the line ever moves again.
                            let node = node.clone();
                            let cut = tokio::spawn(async move {
                                let _line = node.sink.lock().await;
                                task.abort();
                                let _ = task.await;
                            });
                            let _ = tokio::time::timeout(Duration::from_secs(1), cut).await;
                            return Err("not in time".into());
                        }
                    }
                }
                return Ok(json!({ "started": true, "joined": true }));
            }
            // A turn the hub starts here while this one is told would be ended
            // by this one's end. With `join`, none was open at the look above;
            // without it, no one looked. Only for a caller that sends to the
            // thread meanwhile: with `wait`, one that does one thing after
            // another does not, unless it was answered "not in time": this turn
            // is then still told, and what it sends next can meet it.
            let Some(told) = node.tell(&thread, of, |told| say(node.clone(), thread.clone(), told, entries, every, chunk)) else {
                return Ok(json!({ "started": false, "joined": false }));
            };
            if wait {
                node.wait_for(within, |t| (!t.telling.get(&thread).is_some_and(|left| left.iter().any(|(n, _)| *n == told))).then_some(())).await?;
            }
            Ok(json!({ "started": true, "joined": false }))
        }
        "play" => {
            let thread = thread_arg(request)?;
            let steps: Vec<Step> = serde_json::from_value(request["steps"].clone()).map_err(|e| format!("`steps`: {e}"))?;
            let hold = Duration::from_millis(num("hold_ms", 0));
            let told = node.tell(&thread, request["turn"].as_str(), |told| play(node.clone(), thread.clone(), told, steps, hold));
            Ok(json!({ "started": told.is_some() }))
        }
        "history" => {
            let thread = thread_arg(request)?;
            let entries: Vec<EntryBody> = serde_json::from_value(request["entries"].clone()).map_err(|e| format!("`entries`: {e}"))?;
            node.threads.lock().unwrap().streaming.insert(thread.clone(), true);
            tokio::spawn(history(node.clone(), thread, entries, num("turns", 100)));
            Ok(json!({ "started": true }))
        }
        "cua_call" => {
            // A thread here drives another machine through the hub, as a
            // harness's `pill_cua` call does: the hub checks it, passes it to
            // the machine (`target`, or the one this thread may drive), and
            // answers. Needs the thread's turn open here.
            let thread = thread_arg(request)?;
            let id = {
                let mut threads = node.threads.lock().unwrap();
                threads.calls += 1;
                format!("cua-{}", threads.calls)
            };
            let req = pill_proto::remote_cua::CuaRpcReq {
                req_id: id.clone(),
                thread,
                target: request["target"].as_str().map(str::to_owned),
                turn_mark: None,
                op: pill_proto::remote_cua::CuaRpcOp::Call { name: request["name"].as_str().unwrap_or("get_window_state").to_owned(), arguments: request.get("arguments").cloned().unwrap_or_else(|| json!({})) },
            };
            node.send(&NodeFrame::CuaRpcReq(req)).await?;
            node.wait_for(Duration::from_millis(num("within_ms", 20_000)), |t| t.cua_replies.get(&id).cloned()).await
        }
        "cua_inputs" => {
            let Some(cua) = node.cua.as_ref() else { return Err("computer use is off here: start it with PILL_STAND_IN_CUA=1".into()) };
            Ok(json!({ "inputs": cua.lock().unwrap().inputs }))
        }
        "cua_hold" => {
            let Some(cua) = node.cua.as_ref() else { return Err("computer use is off here: start it with PILL_STAND_IN_CUA=1".into()) };
            let holder = request["thread"].as_str().map(ThreadId::parse).transpose().map_err(|e| format!("`thread`: {e}"))?;
            let frame = match (request["png_base64"].as_str(), request["jpeg_base64"].as_str()) {
                (Some(data), _) => Some(("image/png".to_owned(), data.to_owned())),
                (None, Some(data)) => Some(("image/jpeg".to_owned(), data.to_owned())),
                _ => None,
            };
            let (status, hold) = {
                let mut cua = cua.lock().unwrap();
                cua.hold += 1;
                cua.status.lease = pill_proto::cua::CuaLeaseSummary { holder: holder.clone(), since: holder.as_ref().map(|_| now_micros() as i64 / 1000), queued: Vec::new(), ..Default::default() };
                cua.frame = frame.map(|(mime, data)| (mime, data, num("width", 960) as u32, num("height", 600) as u32));
                (cua.status.clone(), cua.hold)
            };
            node.send(&NodeFrame::Cua(status)).await?;
            if let Some(thread) = holder {
                let (node, every) = (node.clone(), Duration::from_millis(num("every_ms", 700)));
                tokio::spawn(async move {
                    let mut seq = 0;
                    loop {
                        let frame = {
                            let cua = node.cua.as_ref().unwrap().lock().unwrap();
                            if cua.hold != hold {
                                return;
                            }
                            cua.frame.clone()
                        };
                        if let Some((mime_type, data_base64, width, height)) = frame {
                            seq += 1;
                            let pip = pill_proto::cua::CuaPipFrameEvent { thread_id: thread.clone(), seq, timestamp_ms: now_micros() as i64 / 1000, mime_type, width, height, data_base64, active_app: Some("Safari".into()), last_action_label: Some("Clicked \"Book\" in Safari".into()), cursor: None, target_kind: Some(pill_proto::cua::CuaTargetKind::Window) };
                            if node.send(&NodeFrame::CuaPip(pip)).await.is_err() {
                                return;
                            }
                        }
                        tokio::time::sleep(every).await;
                    }
                });
            }
            Ok(json!({ "held": true }))
        }
        "streamed" => {
            let thread = thread_arg(request)?;
            let last = node
                .wait_for(Duration::from_millis(num("within_ms", 120_000)), |t| {
                    let sent = *t.sent.get(&thread)?;
                    (t.streaming.get(&thread) == Some(&false) && t.acked.get(&thread).copied().unwrap_or(0) >= sent).then_some(sent)
                })
                .await?;
            Ok(json!({ "last": last }))
        }
        "last" => {
            let thread = thread_arg(request)?;
            let threads = node.threads.lock().unwrap();
            Ok(json!({ "sent": threads.sent.get(&thread).copied().unwrap_or(0), "acked": threads.acked.get(&thread).copied().unwrap_or(0) }))
        }
        "tool" => {
            let thread = thread_arg(request)?;
            let tool = request["tool"].as_str().ok_or("no `tool`")?.to_owned();
            let call = {
                let mut threads = node.threads.lock().unwrap();
                threads.calls += 1;
                format!("stand-in-{}-{}", now_micros(), threads.calls)
            };
            let frame = ToolCallFrame { call: call.clone(), thread, tool, arguments: request["arguments"].clone(), at: (now_micros() / 1000) as _ };
            node.send(&NodeFrame::ToolCall(frame)).await?;
            let (content, error) = node.wait_for(Duration::from_millis(num("within_ms", 20_000)), |t| t.results.get(&call).cloned()).await?;
            node.threads.lock().unwrap().results.remove(&call);
            match error {
                Some(error) => Err(error),
                None => Ok(json!({ "content": content })),
            }
        }
        "totals" => Ok(totals(&node.threads.lock().unwrap())),
        "settled" => {
            node.wait_for(Duration::from_millis(num("within_ms", 120_000)), |t| {
                let streaming = t.streaming.values().any(|on| *on);
                let unacked = t.sent.iter().any(|(thread, sent)| t.acked.get(thread).copied().unwrap_or(0) < *sent);
                (!streaming && !unacked).then_some(())
            })
            .await?;
            Ok(totals(&node.threads.lock().unwrap()))
        }
        "taken" => {
            let prefix = request["prefix"].as_str().unwrap_or("");
            let threads = node.threads.lock().unwrap();
            let texts: std::collections::BTreeSet<&str> =
                threads.turns.values().flatten().map(|(_, text)| text.as_str()).filter(|text| text.starts_with(prefix)).collect();
            Ok(json!(texts))
        }
        other => Err(format!("no op `{other}`")),
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let (Some(hub), Some(node_id), Some(key)) = (arg("--hub"), arg("--node"), arg("--key")) else {
        eprintln!("usage: stand_in_node --hub <addr> --node <id> --key <key> [--carries <json>] [--auto <count>:<every_ms>]");
        std::process::exit(2);
    };
    let node_id = NodeId::parse(&node_id).expect("a node's id");
    let tcp = TcpStream::connect(&hub).await.expect("the hub's port for nodes");
    let _ = tcp.set_nodelay(true);
    let (mut socket, _) = tokio_tungstenite::client_async(format!("ws://{hub}/"), tcp).await.expect("the WebSocket opens");
    // `--microvm '<json>'`: what it says of its Isolated VM, as a real node
    // says it (`{"available":true,"driver":"virtualization_framework","active_vms":[...]}`).
    let microvm: Option<pill_proto::vm::VmReport> = arg("--microvm").map(|text| serde_json::from_str(&text).expect("--microvm is the JSON of a VM report"));
    let legacy = std::env::args().any(|a| a == "--legacy-hello");
    // `PILL_STAND_IN_CUA=1`: it runs computer use, and takes it from other places.
    let cua = std::env::var("PILL_STAND_IN_CUA").is_ok_and(|v| v == "1");
    let hello = NodeFrame::Hello(pill_proto::wire::Hello {
        wire: WIRE_VERSION,
        min_version: None,
        max_version: None,
        // As a node of this release says: a turn's file descriptors apart from
        // its words, a thread made numbered after a fork's copy, a command
        // run for another machine's thread (remote commands), and
        // (`--microvm`) an Isolated VM.
        features: [pill_proto::wire::ATTACHMENT_NOTES_FEATURE, pill_proto::wire::CREATE_BASE_FEATURE, pill_proto::wire::REMOTE_JOB_FEATURE]
            .into_iter()
            .map(str::to_owned)
            .chain(microvm.is_some().then(|| "microvm".to_owned()))
            .chain(
                vaults()
                    .then(|| {
                        use pill_proto::integrations_exec as exec;
                        [exec::INTEGRATION_EXEC_FEATURE, exec::INTEGRATION_PROFILES_V2_FEATURE, exec::INTEGRATION_RUNTIME_V3_FEATURE, exec::INTEGRATION_VAULT_LEASE_FEATURE, pill_proto::wire::JOB_ENV_FEATURE].map(str::to_owned)
                    })
                    .into_iter()
                    .flatten(),
            )
            .chain(plugins().into_iter().flat_map(|holds| {
                use pill_proto::integrations_exec as exec;
                let reads = [exec::INTEGRATION_EXEC_FEATURE, exec::INTEGRATION_PROFILES_V2_FEATURE, exec::INTEGRATION_CUSTOM_PLUGINS_FEATURE];
                let confines = [exec::INTEGRATION_SANDBOX_FEATURE, exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE];
                reads.into_iter().chain(confines.into_iter().filter(move |_| holds)).map(str::to_owned)
            }))
            .chain(logins().is_some().then(|| pill_proto::vault::VAULT_SYNC_FEATURE.to_owned()))
            .chain(cua.then(|| [pill_proto::cua::CUA_FEATURE.to_owned(), pill_proto::remote_cua::REMOTE_CUA_FEATURE.to_owned(), pill_proto::cua::CUA_TAKEOVER_FEATURE.to_owned()]).into_iter().flatten())
            .collect(),
        node: node_id.clone(),
        key,
        engine: "stand-in".into(),
        // A node of this release, as a real one says; or, for the mixed-
        // version fleet tests, another release (`--binary-version`).
        version: arg("--binary-version").unwrap_or_else(|| env!("CARGO_PKG_VERSION").into()),
        carries: arg("--carries").map(|text| serde_json::from_str::<Carries>(&text).expect("--carries is the JSON of what the node carries")).unwrap_or_default(),
        live: None,
        sends_bodies: false,
        // A machine joining with a token: its name and system, as it says.
        join: arg("--join"),
        machine: arg("--machine"),
        os: arg("--os"),
        microvm: microvm.clone(),
        computer_use: cua.then(cua_status),
        // `--capacity '<json>'`: its memory and CPUs, as a real node reads them
        // (`{"total_ram_mb":32768,"total_cpus":10}`).
        capacity: arg("--capacity").map(|text| serde_json::from_str(&text).expect("--capacity is the JSON of a machine's memory and CPUs")),
        sandbox: arg("--sandbox"),
        jobs: Vec::new(),
        // `--legacy-hello`: a node from before Slice D2, which says none of
        // the handshake's new fields; the hub reads the older ones.
        binary_version: if legacy { None } else { Some(arg("--binary-version").unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())) },
        protocol_version: if legacy { None } else { Some(WIRE_VERSION) },
        capabilities: if legacy { Vec::new() } else { arg("--capabilities").map(|c| c.split(',').filter(|c| !c.is_empty()).map(str::to_owned).collect()).unwrap_or_default() },
        arch: if legacy { None } else { Some(std::env::consts::ARCH.into()) },
        update: None,
        tool_catalogs: Vec::new(),
        boot_id: None,
        threads_dir: None,
        home: None,
    });
    socket.send(Message::Text(serde_json::to_string(&hello).unwrap())).await.expect("the hello is sent");
    let welcome = loop {
        match tokio::time::timeout(Duration::from_secs(20), socket.next()).await.expect("an answer to the hello") {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(welcome)) => break welcome,
                other => panic!("the first frame is not a welcome: {other:?}"),
            },
            Some(Ok(Message::Close(frame))) => panic!("not welcomed: {frame:?}"),
            Some(Ok(_)) => continue,
            other => panic!("the line broke: {other:?}"),
        }
    };
    let mut threads = Threads::default();
    for ack in welcome.have {
        threads.sent.insert(ack.thread.clone(), ack.seq);
        threads.acked.insert(ack.thread, ack.seq);
    }
    let (sink, stream) = socket.split();
    let node = Arc::new(Node { sink: Arc::new(AsyncMutex::new(sink)), threads: Mutex::new(threads), moved: watch::channel(0).0, changes: arg("--changes").map(std::path::PathBuf::from), auto: arg("--auto").map(|text| auto_of(&text)), vm: Mutex::new(microvm), cua: cua.then(|| Mutex::new(StandInCua { status: cua_status(), frame: None, hold: 0, inputs: Vec::new() })) });
    tokio::spawn(read(node.clone(), stream));

    let out = Arc::new(AsyncMutex::new(tokio::io::stdout()));
    let say = |out: Arc<AsyncMutex<tokio::io::Stdout>>, value: Value| async move {
        let mut out = out.lock().await;
        out.write_all(format!("{value}\n").as_bytes()).await.ok();
        out.flush().await.ok();
    };
    say(out.clone(), json!({ "ready": { "node": node_id } })).await;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(e) => {
                say(out.clone(), json!({ "error": format!("not JSON: {e}") })).await;
                continue;
            }
        };
        // Each request is answered on its own, so a wait does not hold up the rest.
        let (node, out) = (node.clone(), out.clone());
        tokio::spawn(async move {
            let id = request.get("id").cloned().unwrap_or(Value::Null);
            let answer = match handle(&node, &request).await {
                Ok(ok) => json!({ "id": id, "ok": ok }),
                Err(error) => json!({ "id": id, "error": error }),
            };
            say(out, answer).await;
        });
    }
}
