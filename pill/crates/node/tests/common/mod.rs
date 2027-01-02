//! What the node's tests share: a stand-in hub, the node as a process, and a
//! plain client for the engine's local socket.
//!
//! The stand-in hub accepts one node, answers its hello with what it holds,
//! keeps each thread's list with repeats dropped, acknowledges, and sends the
//! frames a test gives it. It is not the hub: it holds nothing on disk, and
//! what it decides is what the test told it to (whether a helper may start,
//! what a call of one of its tools comes to).

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::{
    Ack, AnswerOrder, Applied, AskAnswer, AskBefore, AskDetail, AskState, Carries, ContextFrame, CreateThread, EndedFrame, EntryFrame,
    Heartbeat, HeldFrame, HelperFrame, HelperGrant, HelperQueued, HelperRefusal, HelperWithdrawn, Hello, HubFrame, NodeFrame, QuietFrame,
    SessionPage, SessionRow, Settings, SourceHave, SourceStateFrame, StartTurn, StateFrame, Steer, ThreadOrder, ToolCallFrame, ToolResult,
    ToolSpec, ToolsOrder, TurnMark, TurnMessage, TurnOutcome, WIRE_VERSION, Welcome,
};
use pill_proto::{AskId, IdGen, MemberId, ThreadId};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

/// The loopback ports tests are given and how one is seen to be free: the
/// hub's, shared, so the hub's and the node's tests, run side by side, give
/// ports by one rule. The node's workspace is never built apart from the
/// rest of `pill/crates` (it takes `pill-proto`, `pill-files` and more by
/// path), so the hub's tests are always beside it.
#[path = "../../../hub/tests/common/ports.rs"]
pub mod ports;

// Not every test binary takes each of these.
#[allow(unused_imports)]
pub use ports::{EPHEMERAL_LOW_AT_LEAST, fixed_ports, ports_below};

mod files;
#[allow(unused_imports)] // Not every test binary writes an executable.
pub use files::write_executable;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// --- the stand-in hub --------------------------------------------------------

/// Everything the stand-in hub has been sent.
#[derive(Default)]
pub struct Seen {
    /// What the node made of the files of its orders
    /// ([`NodeFrame::PreviewsMade`]), in order, each with whether that order
    /// was answered already as it came.
    pub previews_made: Vec<(pill_proto::wire::PreviewsMade, bool)>,
    /// Every read of a file the hub keeps, in order.
    pub attachment_reads: Vec<pill_proto::wire::ReadAttachment>,
    /// Every read of a file of the hub's skills, in order.
    pub skill_reads: Vec<pill_proto::ReadSkillBlob>,
    /// Every read of a whole skill's archive, in order.
    pub bundle_reads: Vec<pill_proto::ReadSkillBundle>,
    /// What the node said of its own skill folders, in order.
    pub local_skills: Vec<pill_proto::LocalSkillsDetected>,
    /// What the node said of its machine's telemetry, in order.
    pub telemetry: Vec<pill_proto::wire::MachineTelemetryFrame>,
    /// What jobs the hub ran printed and how they ended, in order.
    pub job_out: Vec<pill_proto::wire::JobOut>,
    /// Routines' frames (watch events and states, script results), in order.
    pub routines: Vec<NodeFrame>,
    /// Answers to system jobs the hub asked of a harness.
    pub harness_answers: Vec<pill_proto::wire::HarnessAnswer>,
    pub hellos: Vec<Hello>,
    /// When each hello was answered.
    pub welcomed: Vec<Instant>,
    /// Each thread's list as the hub holds it: in order, repeats dropped.
    pub lists: HashMap<ThreadId, Vec<EntryFrame>>,
    /// When each piece of each list arrived, by this machine's clock.
    pub arrived: HashMap<ThreadId, Vec<i64>>,
    /// Every piece that arrived, repeats included.
    pub received: u64,
    pub repeats: u64,
    /// When the last piece that was not a repeat arrived.
    pub last_new: Option<Instant>,
    /// What must never happen: a piece ahead of the one before it, or a
    /// repeat that differs from the piece it repeats.
    pub faults: Vec<String>,
    pub states: Vec<StateFrame>,
    /// Every question whether a thread may start, as often as it was asked.
    pub helpers: Vec<HelperFrame>,
    /// The id this hub gave each thread it allowed, by the id it was asked under.
    pub granted: HashMap<ThreadId, ThreadId>,
    /// The token this hub gave each thread it allowed, by the thread's id.
    pub helper_tokens: HashMap<ThreadId, String>,
    pub contexts: Vec<ContextFrame>,
    pub quiets: Vec<QuietFrame>,
    pub heartbeats: Vec<Heartbeat>,
    pub applied: HashMap<String, Applied>,
    pub carries: Vec<Carries>,
    /// What the node said it holds for a thread, each time it said so.
    pub helds: Vec<HeldFrame>,
    /// What the node said it ended after a turn was stopped.
    pub ended_after_stop: Vec<EndedFrame>,
    /// Questions about a helper the node said it asks no longer.
    pub withdrawn: Vec<HelperWithdrawn>,
    /// Every call of one of the hub's tools, as often as it was sent.
    pub calls: Vec<ToolCallFrame>,
    /// Every call the node said it no longer waits for.
    pub cancelled_calls: Vec<pill_proto::wire::CancelToolCall>,
    /// Every frame in the order it arrived, as one line, with when.
    pub log: Vec<(Instant, String)>,
    /// How each source of past sessions stood, each time the node said.
    pub sources: Vec<SourceStateFrame>,
    /// Each source's sessions as the hub holds them: the latest row for each
    /// id, a removed one included.
    pub sessions: HashMap<String, HashMap<String, SessionRow>>,
    /// Every row as it arrived, with when, repeats included.
    pub session_rows: Vec<(Instant, String, SessionRow)>,
    /// Every part of a session's entries as it arrived, with its source.
    pub session_bodies: Vec<(String, pill_proto::wire::SessionBody)>,
    /// Frames of rows that came without entries, as a node from before sends.
    pub rows_without_bodies: usize,
    /// Frames of rows lost as if with the line.
    pub lost: usize,
    /// Pages of past sessions, by the id of the read they answer.
    pub pages: HashMap<String, SessionPage>,
    /// What the node found on its machine, by the id it answers.
    pub found: HashMap<String, pill_proto::wire::FoundFrame>,
    /// How installs went, every frame in order.
    pub installing: Vec<pill_proto::wire::InstallingFrame>,
    /// A harness's own sign-ins: the addresses given, and how each ended.
    pub sign_in_links: Vec<pill_proto::wire::SignInLinkFrame>,
    pub sign_ins_ended: Vec<pill_proto::wire::SignInEndedFrame>,
    /// Answers about files, by the id of what they answer.
    pub folder_pages: HashMap<String, pill_proto::wire::FolderPage>,
    pub volumes_pages: HashMap<String, pill_proto::wire::VolumesPage>,
    /// What the node said of its catchers of sign-ins' returns, in order.
    pub oauth_capture_states: Vec<pill_proto::wire::OauthCaptureStateFrame>,
    pub oauth_caught: Vec<pill_proto::wire::OauthCaptureCaughtFrame>,
    /// What it said came of the returns it was given to hand on, in order.
    pub oauth_delivered: Vec<pill_proto::wire::OauthCaptureDeliveredFrame>,
    pub harness_sign_ins: HashMap<String, pill_proto::wire::HarnessSignInStateFrame>,
    /// The harnesses' model lists the node sent, in order.
    pub harness_models: Vec<pill_proto::wire::HarnessModelsFrame>,
    pub harness_updates: HashMap<String, pill_proto::wire::HarnessUpdatesState>,
    pub files_found: HashMap<String, pill_proto::wire::FilesFound>,
    pub recent_pages: HashMap<String, pill_proto::wire::RecentFilesPage>,
    pub revealed: HashMap<String, pill_proto::wire::FileRevealed>,
    /// Answers to saves of files (`file_write`), by the order's id.
    pub file_writes: HashMap<String, NodeFrame>,
    /// Answers to branch handoffs' orders (`git_handoff`), by the order's id.
    pub git_handoffs: HashMap<String, NodeFrame>,
    pub file_pieces: HashMap<String, pill_proto::wire::FilePiece>,
    /// A search's frames, in order.
    pub searches: HashMap<String, Vec<pill_proto::wire::SearchFound>>,
    /// What a thread's turn changed, by the id of the read.
    pub changes: HashMap<String, pill_proto::wire::ChangesFrame>,
    /// What a rewind would do, or did, by the id of the read or order.
    pub rewinds: HashMap<String, pill_proto::wire::RewindFrame>,
    /// What a forge's tool answered, by the id of the order.
    pub forge: HashMap<String, pill_proto::wire::ForgeFrame>,
    /// Connection checks' answers, by id.
    pub connections: HashMap<String, pill_proto::wire::ConnectionCheckFrame>,
    /// Card fills' answers (VC-4), by id.
    pub vault_fills: HashMap<String, pill_proto::wire::VaultCardFilled>,
    /// Login fills' answers (VS-1), by id.
    pub login_fills: HashMap<String, pill_proto::wire::VaultLoginFilled>,
    /// Password managers' probes' answers (VS-1), by id.
    pub vault_probes: HashMap<String, pill_proto::wire::VaultSyncProbed>,
    /// Pulls' answers (VS-1), by id.
    pub vault_batches: HashMap<String, pill_proto::wire::VaultSyncBatch>,
    /// Write-backs' answers (VS-1), by id.
    pub vault_pushes: HashMap<String, pill_proto::wire::VaultSyncPushed>,
    pub vault_jit_fetches: HashMap<String, pill_proto::wire::VaultSyncJitFetched>,
    /// Every batch of usage the node sent, in order.
    pub usage: Vec<pill_proto::wire::UsageFrame>,
    /// How each update the hub ordered went, every report in order.
    pub updates: Vec<pill_proto::fleet::UpdateReport>,
    /// What the node said of its Isolated VM, in order.
    pub vm_reports: Vec<pill_proto::vm::VmReport>,
    /// What the node said of its computer use.
    pub cua_reports: Vec<pill_proto::cua::ComputerUseStatus>,
    /// Live computer-use frames, as the node sent them.
    pub cua_pips: Vec<pill_proto::cua::CuaPipFrameEvent>,
    pub verifications: Vec<pill_proto::verification::VerificationRequiredFrame>,
    /// Remote computer use's frames, as they came.
    pub cua_remote: Vec<NodeFrame>,
    /// Every draining slot the node said is done, lost or kept (NH-3).
    pub slot_drained: Vec<pill_proto::wire::SlotDrained>,
    /// Every set of slots still draining the node said after a welcome.
    pub draining_said: Vec<pill_proto::wire::DrainingSlots>,
    /// Every OS permission the node said is blocked, or resolved.
    pub permissions_blocked: Vec<pill_proto::wire::OsPermissionAlert>,
    /// Standalone terminals' answers and events, in order.
    pub terminals: Vec<pill_proto::terminal::NodeTerminalFrame>,
    /// Every look the node sent at its disk, logs and stores.
    pub diagnostics: Vec<pill_proto::node_diag::NodeDiagnostics>,
    /// What this hub holds of the node's usage queue: its epoch and the
    /// last batch, as a hub keeps them.
    pub usage_held: (String, u64),
}

impl Seen {
    /// A session's entries as the parts sent of its latest version say
    /// them, a part that goes on from another version's entries included,
    /// and whether they are all in. None when a part does not follow on.
    pub fn body(&self, source: &str, id: &str) -> Option<(u64, Vec<pill_proto::wire::PastEntry>, bool)> {
        let mut versions: HashMap<u64, (Vec<pill_proto::wire::PastEntry>, bool)> = HashMap::new();
        let mut latest = None;
        for (_, body) in self.session_bodies.iter().filter(|(at, body)| at == source && body.id == id) {
            latest = latest.max(Some(body.version));
            let start = match body.base {
                _ if body.from == 0 => Vec::new(),
                Some(base) => {
                    let (had, _) = versions.get(&base)?;
                    if had.len() < body.from as usize {
                        return None;
                    }
                    had[..body.from as usize].to_vec()
                }
                None => {
                    let (had, _) = versions.get(&body.version)?;
                    if had.len() != body.from as usize {
                        return None;
                    }
                    had.clone()
                }
            };
            let mut entries = start;
            entries.extend(body.entries.iter().cloned());
            versions.insert(body.version, (entries, body.done && body.error.is_none()));
        }
        let version = latest?;
        let (entries, done) = versions.remove(&version)?;
        Some((version, entries, done))
    }

    /// The last version of a source the hub holds whole, as a hub says it:
    /// up to just before the first session whose entries are not all in.
    fn held_whole(&self, source: &str) -> u64 {
        let Some(rows) = self.sessions.get(source) else { return 0 };
        let top = rows.values().map(|row| row.version).max().unwrap_or(0);
        let pending = rows
            .values()
            .filter(|row| !row.removed && self.body(source, &row.id).is_none_or(|(version, _, done)| version != row.version || !done))
            .map(|row| row.version)
            .min();
        pending.map_or(top, |pending| top.min(pending - 1))
    }

    pub fn list(&self, thread: &ThreadId) -> &[EntryFrame] {
        self.lists.get(thread).map(Vec::as_slice).unwrap_or_default()
    }

    /// The outcomes of the turns of `thread` that have ended, in order.
    pub fn ended(&self, thread: &ThreadId) -> Vec<TurnOutcome> {
        self.list(thread)
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Ended { outcome, .. }) => Some(*outcome),
                _ => None,
            })
            .collect()
    }

    /// The messages the node last said it holds for `thread`.
    pub fn held(&self, thread: &ThreadId) -> Vec<String> {
        self.helds.iter().rev().find(|frame| &frame.thread == thread).map(|frame| frame.messages.clone()).unwrap_or_default()
    }

    pub fn state(&self, thread: &ThreadId) -> Option<pill_proto::wire::LiveState> {
        self.states.iter().rev().find(|frame| &frame.thread == thread).map(|frame| frame.state)
    }

    /// The asks of `thread` as the list now shows them: each ask's id and
    /// its latest piece.
    pub fn asks(&self, thread: &ThreadId) -> Vec<(AskId, AskDetail)> {
        let mut asks: Vec<(u64, AskId, AskDetail)> = Vec::new();
        for piece in self.list(thread) {
            if let (Some(EntryBody::Ask { ask }), Some(detail)) = (&piece.entry, &piece.ask) {
                match asks.iter_mut().find(|(block, _, _)| *block == piece.block) {
                    Some(known) => known.2 = detail.clone(),
                    None => asks.push((piece.block, ask.clone(), detail.clone())),
                }
            }
        }
        asks.into_iter().map(|(_, ask, detail)| (ask, detail)).collect()
    }
}

/// What the stand-in hub says when it is asked whether a thread may start.
#[derive(Clone, Debug)]
pub enum Leave {
    /// It may, under an id of the hub's own and with a token of its own.
    Grant,
    Refuse(String),
    /// The hub says nothing.
    Silent,
    /// The hub has the question and the thread must wait for room.
    Queue,
}

/// What the stand-in hub makes of a call of one of its tools.
#[derive(Clone, Debug)]
pub enum Outcome {
    /// The tool returns this.
    Content(String),
    /// The call fails, with this reason.
    Error(String),
    /// The hub is busy the first time a call comes, and returns this when
    /// the same call comes again, both under one id
    /// (`tool-result:<thread>:<call>`), as a hub from before
    /// itm_01MAG1TKSCJ538VP4VX1DKNATX answers.
    BusyFirst(String),
    /// The hub says nothing.
    Silent,
}

/// A tool the stand-in hub offers. It takes one word.
pub fn tool(name: &str, what_for: &str) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: what_for.to_owned(),
        input: json!({ "type": "object", "properties": { "word": { "type": "string" } }, "required": ["word"] }),
        ..ToolSpec::default()
    }
}

/// Files kept by (id, variant).
type KeptFiles = HashMap<(String, Option<String>), Vec<u8>>;

struct Shared {
    seen: Mutex<Seen>,
    changed: Notify,
    out: Mutex<Option<mpsc::UnboundedSender<String>>>,
    acks: AtomicBool,
    /// The next welcome says nothing of what the hub holds.
    silent_welcome: AtomicBool,
    /// The hub takes usage read from transcripts (`usage_import`).
    takes_usage: AtomicBool,
    takes_cancels: AtomicBool,
    /// Whether the hub takes harnesses' model lists (`harness_models`).
    takes_harness_models: AtomicBool,
    /// Whether the hub reads what a node made of a file (`previews_made`).
    takes_previews_made: AtomicBool,
    /// Whether the hub takes the node's looks at itself (`node_diagnostics`).
    takes_diagnostics: AtomicBool,
    /// Drop the connection when a part of this session comes that is not
    /// its last.
    cut_in_parts: Mutex<Option<String>>,
    /// Cut so: what else comes on that connection is not heard.
    deaf: AtomicBool,
    /// Lose the next frame with entries of this session, and all that come
    /// after it on that connection, as a line that drops would.
    lose_next: Mutex<Option<String>>,
    cut: watch::Sender<u64>,
    ids: Mutex<IdGen>,
    orders: AtomicU64,
    leave: Mutex<Leave>,
    /// The token a thread the hub allows is given, when the test names one.
    grant_token: Mutex<Option<String>>,
    /// Whether the leave says the thread only reads (`HelperGrant::reads_only`).
    grant_reads_only: Mutex<Option<bool>>,
    /// The threads this hub made or allowed.
    threads: Mutex<std::collections::HashSet<ThreadId>>,
    /// The tools a thread the hub allows is given.
    helper_tools: Mutex<Vec<ToolSpec>>,
    /// What a call of each tool comes to, by the tool's name. A tool with
    /// nothing here is not answered.
    outcomes: Mutex<HashMap<String, Outcome>>,
    /// The calls this hub has done, by the call's id: a call that comes
    /// again is answered as it was the first time and done no second time.
    done: Mutex<HashMap<String, (String, Option<String>)>>,
    /// How many calls this hub has done, repeats left out.
    calls_done: AtomicU64,
    /// The files this hub keeps, by id and variant, that a node may read.
    kept_files: Mutex<KeptFiles>,
    /// Reads of kept files go unanswered.
    silent_reads: AtomicBool,
    /// Nothing the node sends is read for now: its line backs up, as a slow
    /// link's does.
    reads_held: AtomicBool,
    /// The files of the hub's skills this hub serves, by their hash.
    skill_blobs: Mutex<HashMap<String, Vec<u8>>>,
    /// The archives of whole skills it sends, by their bundle's hash; none:
    /// a hub from before them, whose welcome names no such thing.
    skill_bundles: Mutex<Option<HashMap<String, Vec<u8>>>>,
}

pub struct Hub {
    pub port: u16,
    /// The socket file, when this hub listens the way a hub does for a node
    /// on its own machine.
    local: Option<PathBuf>,
    shared: Arc<Shared>,
    accept: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Hub {
    pub async fn start() -> Hub {
        // A port of its own, never the system's pick: the system hands a
        // `:0` port out again once it is let go, and `go_offline` lets it go
        // for `come_back` to take back, while the node keeps connecting.
        let (listener, port) = loop {
            let port = free_port();
            if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
                break (listener, port);
            }
        };
        let shared = Self::shared();
        let accept = tokio::spawn(accept(listener, shared.clone()));
        Hub { port, local: None, shared, accept: Mutex::new(Some(accept)) }
    }

    /// A hub that listens for the node of its own machine: on a socket
    /// file that is its user's alone, and to that user's processes only.
    #[cfg(unix)]
    pub async fn start_local(path: &Path) -> Hub {
        use std::os::unix::fs::PermissionsExt;
        let folder = path.parent().expect("the socket's folder");
        std::fs::create_dir_all(folder).expect("the socket's folder");
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).expect("the folder is the user's alone");
        let listener = tokio::net::UnixListener::bind(path).expect("the stand-in hub's socket");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("the socket is the user's alone");
        let shared = Self::shared();
        let accept = tokio::spawn(accept_local(listener, shared.clone()));
        Hub { port: 0, local: Some(path.to_owned()), shared, accept: Mutex::new(Some(accept)) }
    }

    fn shared() -> Arc<Shared> {
        Arc::new(Shared {
            seen: Mutex::new(Seen::default()),
            changed: Notify::new(),
            out: Mutex::new(None),
            acks: AtomicBool::new(true),
            silent_welcome: AtomicBool::new(false),
            takes_usage: AtomicBool::new(false),
            takes_cancels: AtomicBool::new(false),
            takes_harness_models: AtomicBool::new(false),
            takes_previews_made: AtomicBool::new(false),
            takes_diagnostics: AtomicBool::new(false),
            cut_in_parts: Mutex::new(None),
            deaf: AtomicBool::new(false),
            lose_next: Mutex::new(None),
            cut: watch::channel(0).0,
            ids: Mutex::new(IdGen::new()),
            orders: AtomicU64::new(0),
            leave: Mutex::new(Leave::Grant),
            grant_token: Mutex::new(None),
            grant_reads_only: Mutex::new(None),
            threads: Mutex::new(std::collections::HashSet::new()),
            helper_tools: Mutex::new(Vec::new()),
            outcomes: Mutex::new(HashMap::new()),
            done: Mutex::new(HashMap::new()),
            calls_done: AtomicU64::new(0),
            kept_files: Mutex::new(HashMap::new()),
            silent_reads: AtomicBool::new(false),
            reads_held: AtomicBool::new(false),
            skill_blobs: Mutex::new(HashMap::new()),
            skill_bundles: Mutex::new(None),
        })
    }

    /// Serves `bytes` as a file of the hub's skills, by its hash; gives the hash.
    pub fn keep_skill_blob(&self, bytes: &[u8]) -> String {
        let sha = pill_proto::sha256_hex(bytes);
        self.shared.skill_blobs.lock().unwrap().insert(sha.clone(), bytes.to_vec());
        sha
    }

    /// Sends skills whole from its next welcome on, `archives` by their
    /// bundle's hash.
    pub fn sends_bundles(&self, archives: HashMap<String, Vec<u8>>) {
        *self.shared.skill_bundles.lock().unwrap() = Some(archives);
    }

    /// Keeps a file a node may read by its id (`variant` `preview` its
    /// preview), as a hub keeps one a turn names.
    pub fn keep_file(&self, id: &pill_proto::AttachmentId, variant: Option<&str>, bytes: &[u8]) {
        self.shared.kept_files.lock().unwrap().insert((id.to_string(), variant.map(str::to_owned)), bytes.to_vec());
    }

    /// Reads of kept files go unanswered from now on, or are answered again.
    pub fn silent_reads(&self, silent: bool) {
        self.shared.silent_reads.store(silent, Ordering::Release);
    }

    /// Nothing the node sends is read from now on (its line backs up, as a
    /// slow link's does), or it is read again.
    pub fn hold_reads(&self, held: bool) {
        self.shared.reads_held.store(held, Ordering::Release);
    }

    pub fn address(&self) -> String {
        match &self.local {
            Some(path) => format!("unix:{}", path.display()),
            None => format!("ws://127.0.0.1:{}", self.port),
        }
    }

    /// Whether this hub takes usage read from transcripts, said in its
    /// next welcome.
    pub fn takes_usage(&self, on: bool) {
        self.shared.takes_usage.store(on, Ordering::Release);
    }

    /// Whether this hub takes a node's cancel of a tool call
    /// (`cancel_tool_call`), said in its next welcome.
    pub fn takes_cancels(&self, on: bool) {
        self.shared.takes_cancels.store(on, Ordering::Release);
    }

    /// Whether this hub takes harnesses' model lists (`harness_models`),
    /// said in its next welcome.
    pub fn takes_harness_models(&self, on: bool) {
        self.shared.takes_harness_models.store(on, Ordering::Release);
    }

    /// Whether this hub reads what a node made of a file (`previews_made`),
    /// said in its next welcome.
    pub fn takes_previews_made(&self, on: bool) {
        self.shared.takes_previews_made.store(on, Ordering::Release);
    }

    /// Whether this hub takes the node's looks at itself
    /// (`node_diagnostics`), said in its next welcome.
    pub fn takes_diagnostics(&self, on: bool) {
        self.shared.takes_diagnostics.store(on, Ordering::Release);
    }

    /// Whether pieces are acknowledged as they arrive.
    pub fn acks(&self, on: bool) {
        self.shared.acks.store(on, Ordering::Release);
    }

    /// What the hub says from now on when asked whether a thread may start.
    pub fn leave(&self, leave: Leave) {
        *self.shared.leave.lock().unwrap() = leave;
    }

    /// The token every thread the hub allows from now on is given. Without
    /// one, each gets a made-up token of its own.
    pub fn grant_with(&self, token: &str) {
        *self.shared.grant_token.lock().unwrap() = Some(token.to_owned());
    }

    /// What every leave from now on says of whether the thread only reads
    /// (None: nothing, as an older hub).
    pub fn grant_reads_only(&self, reads_only: Option<bool>) {
        *self.shared.grant_reads_only.lock().unwrap() = reads_only;
    }

    /// The tools every thread the hub allows from now on is given.
    pub fn helpers_get(&self, tools: Vec<ToolSpec>) {
        *self.shared.helper_tools.lock().unwrap() = tools;
    }

    /// What a call of the tool `name` comes to from now on.
    pub fn tool_gives(&self, name: &str, outcome: Outcome) {
        self.shared.outcomes.lock().unwrap().insert(name.to_owned(), outcome);
    }

    /// How many calls the hub has done. A call sent twice is done once.
    pub fn calls_done(&self) -> u64 {
        self.shared.calls_done.load(Ordering::Acquire)
    }

    /// Answer the next hello without saying what the hub holds, as a hub
    /// may: the node then sends again everything it has no acknowledgement for.
    pub fn forget_what_it_holds_at_the_next_hello(&self) {
        self.shared.silent_welcome.store(true, Ordering::Release);
    }

    /// Drop the connection when the next part of session `id` comes that
    /// is not its last.
    pub fn cut_in_parts_of(&self, id: &str) {
        *self.shared.cut_in_parts.lock().unwrap() = Some(id.to_owned());
    }

    /// Lose the next frame that carries entries of session `id`, and all
    /// after it until the next hello, as if the line dropped with them.
    pub fn lose_next_of(&self, id: &str) {
        *self.shared.lose_next.lock().unwrap() = Some(id.to_owned());
    }

    /// Put the hub back to an earlier copy of its record, as `pill-watchdog`
    /// does when a probation fails: of `thread` it holds the first `keep`
    /// pieces and nothing after, and its next welcome says so.
    pub fn roll_back(&self, thread: &ThreadId, keep: usize) {
        let mut seen = self.shared.seen.lock().unwrap();
        if let Some(list) = seen.lists.get_mut(thread) {
            list.truncate(keep);
        }
        if let Some(arrived) = seen.arrived.get_mut(thread) {
            arrived.truncate(keep);
        }
    }

    /// Drop the connection, with no goodbye. The hub still accepts.
    pub fn cut(&self) {
        self.shared.cut.send_modify(|n| *n += 1);
    }

    /// Stop answering altogether: no connection, and none accepted.
    pub fn go_offline(&self) {
        if let Some(task) = self.accept.lock().unwrap().take() {
            task.abort();
        }
        self.cut();
    }

    /// Accept again, on the same port.
    pub async fn come_back(&self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let listener = loop {
            match TcpListener::bind(("127.0.0.1", self.port)).await {
                Ok(listener) => break listener,
                Err(err) if Instant::now() < deadline => {
                    let _ = err;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(err) => panic!("the stand-in hub could not take its port back: {err}"),
            }
        };
        *self.accept.lock().unwrap() = Some(tokio::spawn(accept(listener, self.shared.clone())));
    }

    pub fn connected(&self) -> bool {
        self.shared.out.lock().unwrap().as_ref().is_some_and(|tx| !tx.is_closed())
    }

    /// Send the node a frame. `false` when there is no connection.
    pub fn send(&self, frame: &HubFrame) -> bool {
        self.send_text(serde_json::to_string(frame).expect("a frame as JSON"))
    }

    /// Send a frame as written: one a newer hub writes, say, with fields
    /// this build's frames do not have.
    pub fn send_text(&self, text: String) -> bool {
        self.shared.out.lock().unwrap().as_ref().is_some_and(|tx| tx.send(text).is_ok())
    }

    pub fn seen<T>(&self, read: impl FnOnce(&Seen) -> T) -> T {
        read(&self.shared.seen.lock().unwrap())
    }

    /// Change what the hub has seen: forget an answer, so the next one for
    /// the same id is waited for.
    pub fn seen_mut<T>(&self, change: impl FnOnce(&mut Seen) -> T) -> T {
        change(&mut self.shared.seen.lock().unwrap())
    }

    /// Wait until `read` gives something. Panics with `what` when it does
    /// not within `limit`.
    pub async fn wait<T>(&self, what: &str, limit: Duration, mut read: impl FnMut(&Seen) -> Option<T>) -> T {
        let deadline = Instant::now() + limit;
        loop {
            let changed = self.shared.changed.notified();
            if let Some(found) = read(&self.shared.seen.lock().unwrap()) {
                return found;
            }
            if Instant::now() >= deadline {
                panic!("the hub waited {limit:?} for {what}; it holds: {}", self.summary());
            }
            let _ = tokio::time::timeout(Duration::from_millis(100), changed).await;
        }
    }

    pub fn summary(&self) -> String {
        self.seen(|seen| {
            let lists: Vec<String> = seen
                .lists
                .iter()
                .map(|(thread, list)| format!("{thread}: {} pieces [{}]", list.len(), kinds(list).join(", ")))
                .collect();
            format!(
                "hellos={} received={} repeats={} faults={:?} states={:?} helpers={} quiets={} applied={:?}\n{}",
                seen.hellos.len(),
                seen.received,
                seen.repeats,
                seen.faults,
                seen.states.iter().map(|s| format!("{:?}@{}", s.state, s.last_seq)).collect::<Vec<_>>(),
                seen.helpers.len(),
                seen.quiets.len(),
                seen.applied,
                lists.join("\n")
            )
        })
    }

    pub fn new_thread_id(&self) -> ThreadId {
        self.shared.ids.lock().unwrap().id(now_ms())
    }

    fn order_id(&self, what: &str) -> String {
        format!("{what}-{}", self.shared.orders.fetch_add(1, Ordering::AcqRel) + 1)
    }

    /// Send a frame that asks for something and wait for what it came to.
    /// Forget the answer to `id`, so the same frame sent again is waited
    /// for anew.
    pub fn forget_applied(&self, id: &str) {
        self.shared.seen.lock().unwrap().applied.remove(id);
    }

    pub async fn order(&self, id: &str, frame: &HubFrame) -> Applied {
        assert!(self.send(frame), "no node is connected to take {id}");
        let id = id.to_owned();
        self.wait(&format!("the answer to {id}"), Duration::from_secs(60), |seen| seen.applied.get(&id).cloned()).await
    }

    /// Create a thread whose harness asks nothing before it acts.
    pub async fn create(&self, title: &str, harness: &str) -> ThreadId {
        self.create_asking(title, harness, AskBefore::Nothing).await
    }

    pub async fn create_asking(&self, title: &str, harness: &str, ask_before: AskBefore) -> ThreadId {
        self.create_with(title, harness, ask_before, Vec::new()).await
    }

    /// Ask for a thread to be created, and say what that came to.
    pub async fn try_create(&self, title: &str, harness: &str, ask_before: AskBefore) -> (ThreadId, Applied) {
        let thread = self.new_thread_id();
        self.shared.threads.lock().unwrap().insert(thread.clone());
        let id = self.order_id("create");
        let frame = HubFrame::CreateThread(CreateThread {
            id: id.clone(),
            thread: thread.clone(),
            title: title.to_owned(),
            harness: harness.to_owned(),
            model: None,
            folder: None,
            ask_before,
            worktree: false,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        });
        let applied = self.order(&id, &frame).await;
        (thread, applied)
    }

    /// Create a thread whose harness may call `tools`.
    pub async fn create_with(&self, title: &str, harness: &str, ask_before: AskBefore, tools: Vec<ToolSpec>) -> ThreadId {
        let (thread, applied) = self.try_create(title, harness, ask_before).await;
        assert!(applied.ok, "the thread was not created: {:?}", applied.error);
        if !tools.is_empty() {
            self.tools(&thread, tools).await;
        }
        thread
    }

    /// Send settings that hold nothing but how the node is to behave.
    pub async fn behave(&self, quiet_after_ms: Option<u64>, helper_wait_ms: Option<u64>) {
        let id = self.order_id("settings");
        let settings = Settings { id: id.clone(), quiet_after_ms, helper_wait_ms, ..Settings::default() };
        let applied = self.order(&id, &HubFrame::Settings(settings)).await;
        assert!(applied.ok, "the settings were refused: {:?}", applied.error);
    }

    /// Send settings that say only how long the node waits for the hub's
    /// answer to a call of one of its tools.
    pub async fn tools_wait(&self, tool_wait_ms: u64) {
        let id = self.order_id("settings");
        let settings = Settings { id: id.clone(), tool_wait_ms: Some(tool_wait_ms), ..Settings::default() };
        let applied = self.order(&id, &HubFrame::Settings(settings)).await;
        assert!(applied.ok, "the settings were refused: {:?}", applied.error);
    }

    /// Answer what a thread's harness asked, and say what the node
    /// made of the answer.
    pub async fn answer(&self, thread: &ThreadId, ask: &AskId, answers: Vec<AskAnswer>) -> Applied {
        let id = self.order_id("answer");
        let order = AnswerOrder { id: id.clone(), thread: thread.clone(), ask: ask.clone(), answers };
        self.order(&id, &HubFrame::Answer(order)).await
    }

    /// Wait for an ask of `thread` in `state`: its id and what it holds.
    pub async fn ask(&self, thread: &ThreadId, state: AskState, limit: Duration) -> (AskId, AskDetail) {
        self.wait(&format!("an ask of {thread} that is {state:?}"), limit, |seen| {
            seen.asks(thread).into_iter().find(|(_, detail)| detail.state == state)
        })
        .await
    }

    pub fn turn_frame(&self, thread: &ThreadId, text: &str, quiet_after_ms: Option<u64>) -> (String, HubFrame) {
        let id = self.order_id("turn");
        let member: MemberId = self.shared.ids.lock().unwrap().id(now_ms());
        let frame = HubFrame::StartTurn(StartTurn {
            id: id.clone(),
            thread: thread.clone(),
            message: TurnMessage { id: format!("message-{id}"), from: MessageFrom::Member { member }, text: text.to_owned(), attachments: Vec::new(), mentions: Vec::new(), context: None, attachment_notes: None, files: Vec::new(), staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None, silent: false },
            opening: None,
            turn_rules: Vec::new(),
            harness: None,
            model: None,
            token: "a-token-for-the-test".into(),
            quiet_after_ms,
            isolated: None,
            fork: None,
            auth: None,
            api_models: Vec::new(),
            effort: None,
            model_options: serde_json::Map::new(),
            ask_before: None,
            reads_only: None,
            project: None,
            keep_warm: pill_proto::wire::KeepWarm::Off,
            idle_priority: pill_proto::wire::IdlePriority::Normal,
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            host_access: false,
            slot_id: None, generation: None, handoff: None,
            fresh_session: false,
            rotation_brief: None,
            rotation_kind: None,
            folder_threads: None,
            compact: None,
        });
        (id, frame)
    }

    /// Start a turn and wait until the node has taken it.
    pub async fn start_turn(&self, thread: &ThreadId, text: &str) -> String {
        let (id, frame) = self.turn_frame(thread, text, None);
        let applied = self.order(&id, &frame).await;
        assert!(applied.ok, "the turn was not started: {:?}", applied.error);
        id
    }

    /// Ask again for a turn that has ended, as a hub does for one that was
    /// cut: a frame of its own for the same message. `first` is what
    /// [`Hub::start_turn`] gave for it.
    pub async fn start_turn_again(&self, thread: &ThreadId, first: &str, text: &str) -> String {
        let (id, mut frame) = self.turn_frame(thread, text, None);
        if let HubFrame::StartTurn(order) = &mut frame {
            order.message.id = format!("message-{first}");
        }
        let applied = self.order(&id, &frame).await;
        assert!(applied.ok, "the turn was not started again: {:?}", applied.error);
        id
    }

    /// Give a thread's harness another list of tools.
    pub async fn tools(&self, thread: &ThreadId, tools: Vec<ToolSpec>) {
        let id = self.order_id("tools");
        let applied = self.order(&id, &HubFrame::Tools(ToolsOrder { id: id.clone(), thread: thread.clone(), tools })).await;
        assert!(applied.ok, "the tools were not taken: {:?}", applied.error);
    }

    /// Send a message into a thread's running turn. Gives the message's id.
    pub async fn steer(&self, thread: &ThreadId, text: &str) -> String {
        let id = self.order_id("steer");
        let member: MemberId = self.shared.ids.lock().unwrap().id(now_ms());
        let message = TurnMessage { id: format!("message-{id}"), from: MessageFrom::Member { member }, text: text.to_owned(), attachments: Vec::new(), mentions: Vec::new(), context: None, attachment_notes: None, files: Vec::new(), staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None, silent: false };
        let applied = self.order(&id, &HubFrame::Steer(Steer { id: id.clone(), thread: thread.clone(), message, ephemeral: Some(false), only_running: false })).await;
        assert!(applied.ok, "the message was not taken: {:?}", applied.error);
        format!("message-{id}")
    }

    /// Send a message of the hub's own into a thread's running turn, as a
    /// nudge or a wake is: from the thread itself, and, as a hub from before
    /// sent it, not saying whether it is only for that turn. Gives the
    /// message's id.
    pub async fn nudge(&self, thread: &ThreadId, text: &str) -> String {
        self.hubs_steer(thread, text, None).await
    }

    /// A message of the hub's own into a thread's running turn, saying
    /// whether it is only for that turn (`Some(true)`, a reminder) or lasts
    /// (`Some(false)`, an ask's answer or a wake). Gives the message's id;
    /// its frame's answer may come only once it is given or has missed its
    /// turn ([`Hub::answer_to`] waits for it).
    pub async fn hubs_steer(&self, thread: &ThreadId, text: &str, ephemeral: Option<bool>) -> String {
        let id = self.order_id("nudge");
        let message = TurnMessage { id: format!("message-{id}"), from: MessageFrom::Thread { thread: thread.clone() }, text: text.to_owned(), attachments: Vec::new(), mentions: Vec::new(), context: None, attachment_notes: None, files: Vec::new(), staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None, silent: false };
        assert!(self.send(&HubFrame::Steer(Steer { id: id.clone(), thread: thread.clone(), message, ephemeral, only_running: false })), "no node is connected to take {id}");
        format!("message-{id}")
    }

    /// A message from another thread (`from`) into a thread's turn, as the
    /// hub sends a question that thread asked: `Some(true)`, only for the
    /// turn it was asked in, or `Some(false)`, one that lasts. Gives the
    /// message's id; [`Hub::answer_to`] waits for its frame's answer.
    pub async fn peers_steer(&self, thread: &ThreadId, from: &ThreadId, text: &str, ephemeral: Option<bool>) -> String {
        let id = self.order_id("peer");
        let message = TurnMessage { id: format!("message-{id}"), from: MessageFrom::Thread { thread: from.clone() }, text: text.to_owned(), attachments: Vec::new(), mentions: Vec::new(), context: None, attachment_notes: None, files: Vec::new(), staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None, silent: false };
        assert!(self.send(&HubFrame::Steer(Steer { id: id.clone(), thread: thread.clone(), message, ephemeral, only_running: false })), "no node is connected to take {id}");
        format!("message-{id}")
    }

    /// What the node answered for the frame that carried `message` (as
    /// [`Hub::hubs_steer`] named it), once it has.
    pub async fn answer_to(&self, message: &str) -> Applied {
        let id = message.strip_prefix("message-").unwrap_or(message).to_owned();
        self.wait(&format!("the answer to {id}"), Duration::from_secs(60), |seen| seen.applied.get(&id).cloned()).await
    }

    /// Whether the node has answered the frame that carried `message`.
    pub fn answered(&self, message: &str) -> Option<Applied> {
        let id = message.strip_prefix("message-").unwrap_or(message).to_owned();
        self.seen(|seen| seen.applied.get(&id).cloned())
    }

    pub async fn interrupt(&self, thread: &ThreadId) {
        let id = self.order_id("interrupt");
        let applied = self.order(&id, &HubFrame::Interrupt(ThreadOrder { id: id.clone(), thread: thread.clone() })).await;
        assert!(applied.ok, "the turn was not interrupted: {:?}", applied.error);
    }

    pub async fn end_thread(&self, thread: &ThreadId) {
        let id = self.order_id("end");
        let applied = self.order(&id, &HubFrame::EndThread(ThreadOrder { id: id.clone(), thread: thread.clone() })).await;
        assert!(applied.ok, "the thread's processes were not ended: {:?}", applied.error);
    }

    /// Wait until `count` turns of `thread` have ended; give the outcomes.
    pub async fn turns_ended(&self, thread: &ThreadId, count: usize, limit: Duration) -> Vec<TurnOutcome> {
        self.wait(&format!("{count} ended turn(s) of {thread}"), limit, |seen| {
            let ended = seen.ended(thread);
            (ended.len() >= count).then_some(ended)
        })
        .await
    }

    /// Wait until the node is connected and has said hello `count` times.
    pub async fn hellos(&self, count: usize, limit: Duration) {
        self.wait(&format!("hello number {count}"), limit, |seen| (seen.hellos.len() >= count).then_some(())).await;
    }
}

async fn accept(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        // As the hub does.
        let _ = stream.set_nodelay(true);
        let shared = shared.clone();
        tokio::spawn(async move {
            let _ = serve(stream, shared).await;
        });
    }
}

/// As a hub does on its local socket: a connection from another user's
/// process is closed before anything is read from it.
#[cfg(unix)]
async fn accept_local(listener: tokio::net::UnixListener, shared: Arc<Shared>) {
    // SAFETY: takes nothing and cannot fail.
    let me = unsafe { libc::geteuid() };
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        if stream.peer_cred().map(|peer| peer.uid()).ok() != Some(me) {
            continue;
        }
        let shared = shared.clone();
        tokio::spawn(async move {
            let _ = serve(stream, shared).await;
        });
    }
}

async fn serve<S>(stream: S, shared: Arc<Shared>) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let socket = tokio_tungstenite::accept_async(stream).await?;
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let mut cut = shared.cut.subscribe();
    loop {
        tokio::select! {
            _ = cut.changed() => return Ok(()),
            Some(text) = rx.recv() => sink.send(Message::Text(text)).await?,
            // Reads held: looked at again in a moment.
            _ = tokio::time::sleep(Duration::from_millis(10)), if shared.reads_held.load(Ordering::Acquire) => {}
            message = stream.next(), if !shared.reads_held.load(Ordering::Acquire) => {
                let Some(message) = message else { return Ok(()) };
                match message? {
                    Message::Text(text) => {
                        let frame: NodeFrame = serde_json::from_str(&text)?;
                        if matches!(frame, NodeFrame::Hello(_)) {
                            // One node: the newest connection is the one frames go to.
                            *shared.out.lock().unwrap() = Some(tx.clone());
                        }
                        for reply in shared.take(frame) {
                            sink.send(Message::Text(serde_json::to_string(&reply)?)).await?;
                        }
                    }
                    Message::Close(_) => return Ok(()),
                    _ => {}
                }
            }
        }
    }
}

impl Shared {
    fn take(&self, frame: NodeFrame) -> Vec<HubFrame> {
        match &frame {
            NodeFrame::Hello(_) => self.deaf.store(false, Ordering::Release),
            _ if self.deaf.load(Ordering::Acquire) => return Vec::new(),
            _ => {}
        }
        let mut seen = self.seen.lock().unwrap();
        let mut replies = Vec::new();
        let line = line_for(&frame);
        if !line.is_empty() {
            seen.log.push((Instant::now(), line));
        }
        match frame {
            NodeFrame::Hello(hello) => {
                seen.hellos.push(hello);
                seen.welcomed.push(Instant::now());
                let silent = self.silent_welcome.swap(false, Ordering::AcqRel);
                let have = if silent {
                    Vec::new()
                } else {
                    seen.lists.iter().map(|(thread, list)| Ack { thread: thread.clone(), seq: list.len() as u64 }).collect()
                };
                // What it holds of each source's index, as a hub says it.
                let sources = if silent {
                    Vec::new()
                } else {
                    seen.sessions.keys().map(|source| SourceHave { source: source.clone(), version: seen.held_whole(source) }).collect()
                };
                let mut features = if self.takes_usage.load(Ordering::Acquire) { vec!["usage_import".to_owned()] } else { Vec::new() };
                if self.takes_cancels.load(Ordering::Acquire) {
                    features.push(pill_proto::wire::CANCEL_TOOL_CALL_FEATURE.to_owned());
                }
                if self.takes_harness_models.load(Ordering::Acquire) {
                    features.push(pill_proto::wire::HARNESS_MODELS_FEATURE.to_owned());
                }
                if self.takes_previews_made.load(Ordering::Acquire) {
                    features.push(pill_proto::wire::PREVIEWS_MADE_FEATURE.to_owned());
                }
                if self.skill_bundles.lock().unwrap().is_some() {
                    features.push(pill_proto::wire::SKILL_BUNDLES_FEATURE.to_owned());
                }
                if self.takes_diagnostics.load(Ordering::Acquire) {
                    features.push(pill_proto::wire::NODE_DIAGNOSTICS_FEATURE.to_owned());
                }
                let (usage_epoch, usage) = if silent { (String::new(), 0) } else { seen.usage_held.clone() };
                replies.push(HubFrame::Welcome(Welcome { wire: WIRE_VERSION, features, have, sources, retry: Vec::new(), usage, usage_epoch, restored: None }));
            }
            NodeFrame::Entry(piece) => {
                seen.received += 1;
                let have = seen.list(&piece.thread).len() as u64;
                if piece.seq <= have {
                    seen.repeats += 1;
                    if seen.list(&piece.thread)[piece.seq as usize - 1] != piece {
                        seen.faults.push(format!("{} piece {} came again and was different", piece.thread, piece.seq));
                    }
                } else if piece.seq == have + 1 {
                    seen.last_new = Some(Instant::now());
                    seen.arrived.entry(piece.thread.clone()).or_default().push(now_ms());
                    seen.lists.entry(piece.thread.clone()).or_default().push(piece.clone());
                } else {
                    seen.faults.push(format!("{} piece {} came when {} was next", piece.thread, piece.seq, have + 1));
                }
                if self.acks.load(Ordering::Acquire) {
                    let seq = seen.list(&piece.thread).len() as u64;
                    replies.push(HubFrame::Ack(Ack { thread: piece.thread, seq }));
                }
            }
            NodeFrame::State(state) => seen.states.push(state),
            NodeFrame::Context(context) => seen.contexts.push(context),
            NodeFrame::Helper(helper) => {
                let order = format!("leave-{}", self.orders.fetch_add(1, Ordering::AcqRel) + 1);
                match self.leave.lock().unwrap().clone() {
                    Leave::Grant => {
                        // A thread the hub already has keeps its id; a new
                        // one gets an id of the hub's, not the one proposed.
                        let known = self.threads.lock().unwrap().contains(&helper.thread);
                        let thread = if known {
                            helper.thread.clone()
                        } else {
                            let minted: ThreadId = self.ids.lock().unwrap().id(now_ms());
                            seen.granted.entry(helper.thread.clone()).or_insert(minted).clone()
                        };
                        self.threads.lock().unwrap().insert(thread.clone());
                        let token = self.grant_token.lock().unwrap().clone().unwrap_or_else(|| format!("a-token-of-its-own-{order}"));
                        seen.helper_tokens.insert(thread.clone(), token.clone());
                        replies.push(HubFrame::HelperGranted(HelperGrant {
                            id: order.clone(),
                            helper: helper.thread.clone(),
                            thread: thread.clone(),
                            token,
                            model: None,
                            harness: None,
                            quiet_after_ms: None,
                            reads_only: *self.grant_reads_only.lock().unwrap(),
                        }));
                        // The tools it may call come right behind its leave.
                        let tools = self.helper_tools.lock().unwrap().clone();
                        if !tools.is_empty() {
                            replies.push(HubFrame::Tools(ToolsOrder { id: format!("tools-{order}"), thread, tools }));
                        }
                    }
                    Leave::Refuse(reason) => {
                        replies.push(HubFrame::HelperRefused(HelperRefusal { id: order, helper: helper.thread.clone(), reason }));
                    }
                    Leave::Silent => {}
                    Leave::Queue => {
                        let reason = "its role has no room".to_owned();
                        replies.push(HubFrame::HelperQueued(HelperQueued { id: order, helper: helper.thread.clone(), reason }));
                    }
                }
                seen.helpers.push(helper);
            }
            NodeFrame::Held(held) => seen.helds.push(held),
            NodeFrame::Ended(ended) => seen.ended_after_stop.push(ended),
            NodeFrame::HelperWithdrawn(withdrawn) => seen.withdrawn.push(withdrawn),
            NodeFrame::ToolCall(call) => {
                let mut order = format!("result-{}", self.orders.fetch_add(1, Ordering::AcqRel) + 1);
                let mut outcome = self.outcomes.lock().unwrap().get(&call.tool).cloned().unwrap_or(Outcome::Silent);
                let mut busy = false;
                if let Outcome::BusyFirst(text) = outcome {
                    order = format!("tool-result:{}:{}", call.thread, call.call);
                    busy = !seen.calls.iter().any(|before| before.call == call.call);
                    outcome = Outcome::Content(text);
                }
                let mut done = self.done.lock().unwrap();
                let answer = match done.get(&call.call).cloned() {
                    Some(before) => Some(before),
                    // Turned away: nothing of it is done or kept.
                    None if busy => Some((String::new(), Some(json!({ "error": "hub_busy", "retry_after_ms": 250 }).to_string()))),
                    None => {
                        let word = call.arguments.get("word").and_then(Value::as_str).unwrap_or_default();
                        let fresh = match outcome {
                            Outcome::Content(text) => Some((text.replace("{word}", word), None)),
                            Outcome::Error(reason) => Some((String::new(), Some(reason))),
                            Outcome::BusyFirst(_) | Outcome::Silent => None,
                        };
                        if let Some(fresh) = &fresh {
                            done.insert(call.call.clone(), fresh.clone());
                            self.calls_done.fetch_add(1, Ordering::AcqRel);
                        }
                        fresh
                    }
                };
                if let Some((content, error)) = answer {
                    replies.push(HubFrame::ToolResult(ToolResult { id: order, call: call.call.clone(), thread: call.thread.clone(), content, error, images: Vec::new() }));
                }
                seen.calls.push(call);
            }
            NodeFrame::ReadAttachment(read) => {
                let kept = self.kept_files.lock().unwrap().get(&(read.attachment.to_string(), read.variant.clone())).cloned();
                let piece = match kept {
                    Some(bytes) => {
                        let start = (read.offset as usize).min(bytes.len());
                        let end = (start + read.length.unwrap_or(1 << 20).clamp(1, 1 << 20) as usize).min(bytes.len());
                        pill_proto::wire::AttachmentPiece {
                            id: read.id.clone(),
                            offset: start as u64,
                            size: bytes.len() as u64,
                            length: (end - start) as u64,
                            base64: Some(pill_proto::sandbox_tunnel::b64_encode(&bytes[start..end])),
                            sha256: None,
                            error: None,
                            busy: false,
                        }
                    }
                    None => pill_proto::wire::AttachmentPiece { id: read.id.clone(), error: Some("the hub keeps no such file for this thread".into()), ..Default::default() },
                };
                if !self.silent_reads.load(Ordering::Acquire) {
                    replies.push(HubFrame::AttachmentPiece(piece));
                }
                seen.attachment_reads.push(read);
            }
            NodeFrame::ReadSkillBlob(read) => {
                let kept = self.skill_blobs.lock().unwrap().get(&read.sha256).cloned();
                let piece = match kept {
                    Some(bytes) => {
                        let start = (read.offset as usize).min(bytes.len());
                        let most = if read.length == 0 { pill_proto::SKILL_BLOB_PIECE_MOST } else { read.length.min(pill_proto::SKILL_BLOB_PIECE_MOST) };
                        let end = (start + most as usize).min(bytes.len());
                        pill_proto::SkillBlobPiece {
                            id: read.id.clone(),
                            sha256: read.sha256.clone(),
                            offset: start as u64,
                            size: bytes.len() as u64,
                            length: (end - start) as u64,
                            base64: pill_proto::sandbox_tunnel::b64_encode(&bytes[start..end]),
                            error: None,
                            busy: false,
                        }
                    }
                    None => pill_proto::SkillBlobPiece { id: read.id.clone(), sha256: read.sha256.clone(), offset: read.offset, error: Some("no skill given to a turn on this machine holds that file".into()), ..Default::default() },
                };
                replies.push(HubFrame::SkillBlobPiece(piece));
                seen.skill_reads.push(read);
            }
            NodeFrame::ReadSkillBundle(read) => {
                // A hub from before them passes the frame over.
                if let Some(archives) = self.skill_bundles.lock().unwrap().as_ref() {
                    let piece = match archives.get(&read.bundle_hash) {
                        Some(bytes) => {
                            let start = (read.offset as usize).min(bytes.len());
                            let end = (start + read.length.clamp(1, pill_proto::SKILL_BLOB_PIECE_MOST) as usize).min(bytes.len());
                            pill_proto::SkillBundlePiece {
                                id: read.id.clone(),
                                bundle_hash: read.bundle_hash.clone(),
                                offset: start as u64,
                                size: bytes.len() as u64,
                                length: (end - start) as u64,
                                base64: pill_proto::sandbox_tunnel::b64_encode(&bytes[start..end]),
                                error: None,
                                busy: false,
                            }
                        }
                        None => pill_proto::SkillBundlePiece { id: read.id.clone(), bundle_hash: read.bundle_hash.clone(), offset: read.offset, error: Some("no skill given to a turn on this machine holds that file".into()), ..Default::default() },
                    };
                    replies.push(HubFrame::SkillBundlePiece(piece));
                }
                seen.bundle_reads.push(read);
            }
            NodeFrame::LocalSkillsDetected(found) => seen.local_skills.push(found),
            NodeFrame::MachineTelemetry(said) => seen.telemetry.push(said),
            // The hub's MCP servers: nothing a stand-in hub carries.
            NodeFrame::McpProxyReq(_) | NodeFrame::McpProxyReply(_) | NodeFrame::McpProxyCancel(_) | NodeFrame::McpProxyClose(_) | NodeFrame::McpProxyServerNotice(_) | NodeFrame::McpTestResult(_) => {}
            NodeFrame::Quiet(quiet) => seen.quiets.push(quiet),
            NodeFrame::Heartbeat(beat) => seen.heartbeats.push(beat),
            NodeFrame::Applied(applied) => {
                seen.applied.insert(applied.id.clone(), applied);
            }
            NodeFrame::Carries(carries) => seen.carries.push(carries),
            NodeFrame::SourceState(state) => seen.sources.push(state),
            NodeFrame::Sessions(frame) => {
                let mut lose_next = self.lose_next.lock().unwrap();
                if frame.bodies.iter().flatten().any(|body| lose_next.as_deref() == Some(body.id.as_str())) {
                    *lose_next = None;
                    self.deaf.store(true, Ordering::Release);
                    seen.lost += 1;
                    return replies;
                }
                drop(lose_next);
                let now = Instant::now();
                for row in frame.rows {
                    let held = seen.sessions.entry(frame.source.clone()).or_default();
                    if held.get(&row.id).is_none_or(|before| before.version < row.version) {
                        held.insert(row.id.clone(), row.clone());
                    }
                    seen.session_rows.push((now, frame.source.clone(), row));
                }
                match frame.bodies {
                    Some(bodies) => {
                        let mut cut_in_parts = self.cut_in_parts.lock().unwrap();
                        if bodies.iter().any(|body| !body.done && cut_in_parts.as_deref() == Some(body.id.as_str())) {
                            *cut_in_parts = None;
                            self.deaf.store(true, Ordering::Release);
                            self.cut.send_modify(|n| *n += 1);
                        }
                        drop(cut_in_parts);
                        seen.session_bodies.extend(bodies.into_iter().map(|body| (frame.source.clone(), body)));
                    }
                    None => seen.rows_without_bodies += 1,
                }
            }
            NodeFrame::SessionPage(page) => {
                seen.pages.insert(page.id.clone(), page);
            }
            NodeFrame::Found(found) => {
                seen.found.insert(found.id.clone(), found);
            }
            NodeFrame::Installing(installing) => seen.installing.push(installing),
            NodeFrame::FolderPage(page) => {
                seen.folder_pages.insert(page.id.clone(), page);
            }
            NodeFrame::FilePiece(piece) => {
                seen.file_pieces.insert(piece.id.clone(), piece);
            }
            NodeFrame::SearchFound(found) => seen.searches.entry(found.id.clone()).or_default().push(found),
            NodeFrame::VolumesPage(page) => {
                seen.volumes_pages.insert(page.id.clone(), page);
            }
            NodeFrame::FilesFound(found) => {
                seen.files_found.insert(found.id.clone(), found);
            }
            NodeFrame::RecentFilesPage(page) => {
                seen.recent_pages.insert(page.id.clone(), page);
            }
            NodeFrame::FileRevealed(shown) => {
                seen.revealed.insert(shown.id.clone(), shown);
            }
            frame @ (NodeFrame::FileStatResult(_) | NodeFrame::FileStageResult(_) | NodeFrame::FileCommitResult(_) | NodeFrame::FileHistoryResult(_) | NodeFrame::FileRestoreResult(_) | NodeFrame::FileStagesAborted(_) | NodeFrame::FileEditResult(_) | NodeFrame::FileMkdirResult(_) | NodeFrame::FileMoveResult(_) | NodeFrame::FileDeleteResult(_)) => {
                if let Some(id) = file_write_id(&frame) {
                    seen.file_writes.insert(id, frame);
                }
            }
            frame @ (NodeFrame::GitBundleExported(_) | NodeFrame::GitBundlePiece(_) | NodeFrame::GitBundleBaseChecked(_) | NodeFrame::GitBundleStaged(_) | NodeFrame::GitBundleApplied(_) | NodeFrame::GitCheckpointBranchesResult(_)) => {
                if let Some(id) = git_handoff_id(&frame) {
                    seen.git_handoffs.insert(id, frame);
                }
            }
            NodeFrame::SignInLink(link) => seen.sign_in_links.push(link),
            NodeFrame::HarnessSignInState(state) => {
                seen.harness_sign_ins.insert(state.id.clone(), state);
            }
            NodeFrame::OauthCaptureState(state) => seen.oauth_capture_states.push(state),
            NodeFrame::OauthCaptureCaught(caught) => seen.oauth_caught.push(caught),
            NodeFrame::OauthCaptureDelivered(delivered) => seen.oauth_delivered.push(delivered),
            NodeFrame::HarnessUpdatesState(state) => {
                seen.harness_updates.insert(state.id.clone(), state);
            }
            NodeFrame::SignInEnded(ended) => seen.sign_ins_ended.push(ended),
            NodeFrame::Changes(changes) => {
                seen.changes.insert(changes.id.clone(), changes);
            }
            NodeFrame::Rewind(rewind) => {
                seen.rewinds.insert(rewind.id.clone(), rewind);
            }
            NodeFrame::Forge(forge) => {
                seen.forge.insert(forge.id.clone(), forge);
            }
            NodeFrame::ConnectionChecked(checked) => {
                seen.connections.insert(checked.id.clone(), checked);
            }
            // A reader's run is answered under its own id; no test here
            // waits on one.
            NodeFrame::ReaderRunResult(_) => {}
            // An integration's answer is under its own id; no test here
            // waits on one.
            NodeFrame::IntegrationAnswer(_) => {}
            // Kept as a hub keeps them: the last batch held, of the epoch
            // the node's queue counts in; another epoch starts from none.
            NodeFrame::Usage(frame) => {
                if seen.usage_held.0 != frame.epoch {
                    seen.usage_held = (frame.epoch.clone(), 0);
                }
                seen.usage_held.1 = seen.usage_held.1.max(frame.upto);
                if self.acks.load(Ordering::Acquire) {
                    replies.push(HubFrame::UsageAck(pill_proto::wire::UsageAck { upto: seen.usage_held.1, epoch: frame.epoch.clone() }));
                }
                seen.usage.push(frame);
            }
            NodeFrame::Vm(report) => seen.vm_reports.push(report),
            NodeFrame::JobOut(out) => seen.job_out.push(out),
            NodeFrame::HarnessAnswer(answer) => seen.harness_answers.push(answer),
            NodeFrame::UpdateState(report) => seen.updates.push(report),
            NodeFrame::GatewayHttpReq(_) | NodeFrame::GatewayHttpReqChunk(_) | NodeFrame::GatewayHttpReqEnd(_) | NodeFrame::GatewayHttpCancel(_) => {}
            NodeFrame::CancelToolCall(cancel) => seen.cancelled_calls.push(cancel),
            frame @ (NodeFrame::RoutineWatchEvent(_) | NodeFrame::RoutineWatchState(_) | NodeFrame::RoutineScriptResult(_)) => seen.routines.push(frame),
            NodeFrame::PageActionResult(_) => {}
            NodeFrame::Cua(status) => seen.cua_reports.push(status),
            NodeFrame::CuaPip(frame) => seen.cua_pips.push(frame),
            NodeFrame::VerificationRequired(frame) => seen.verifications.push(frame),
            frame @ (NodeFrame::CuaRpcReq(_) | NodeFrame::CuaRpcCancel(_) | NodeFrame::CuaRpcReply(_) | NodeFrame::CuaEntry(_)) => seen.cua_remote.push(frame),
            NodeFrame::HarnessModels(frame) => seen.harness_models.push(frame),
            NodeFrame::CodexSecurityScan(_) => {}
            NodeFrame::SlotDrained(frame) => seen.slot_drained.push(frame),
            NodeFrame::DrainingSlots(frame) => seen.draining_said.push(frame),
            NodeFrame::PermissionBlocked(alert) => seen.permissions_blocked.push(alert),
            NodeFrame::Storage(_) => {}
            NodeFrame::Spotlight(_) => {}
            NodeFrame::Terminal(frame) => seen.terminals.push(frame),
            NodeFrame::Diagnostics(look) => seen.diagnostics.push(look),
            NodeFrame::VaultCardFilled(filled) => {
                seen.vault_fills.insert(filled.id.clone(), filled);
            }
            NodeFrame::VaultLoginFilled(filled) => {
                seen.login_fills.insert(filled.id.clone(), filled);
            }
            NodeFrame::VaultSyncProbed(probed) => {
                seen.vault_probes.insert(probed.id.clone(), probed);
            }
            NodeFrame::VaultSyncBatch(batch) => {
                seen.vault_batches.insert(batch.id.clone(), batch);
            }
            NodeFrame::VaultSyncPushed(pushed) => {
                seen.vault_pushes.insert(pushed.id.clone(), pushed);
            }
            NodeFrame::VaultSyncJitFetched(fetched) => {
                seen.vault_jit_fetches.insert(fetched.id.clone(), fetched);
            }
            NodeFrame::PreviewsMade(said) => {
                let answered = seen.applied.contains_key(&said.id);
                seen.previews_made.push((said, answered));
            }
            // No hub here says it answers who asks for a run, so none is asked.
            NodeFrame::AskerCheck(_) | NodeFrame::Unknown => {}
        }
        drop(seen);
        self.changed.notify_waiters();
        replies
    }
}

/// One line for a frame, for a timeline. Nothing of a hello but that it came.
fn line_for(frame: &NodeFrame) -> String {
    let short = |text: &str| -> String {
        let flat = text.replace('\n', " ");
        if flat.chars().count() > 90 { format!("{}...", flat.chars().take(90).collect::<String>()) } else { flat }
    };
    let tail = |thread: &ThreadId| -> String {
        let text = thread.to_string();
        text[text.len().saturating_sub(6)..].to_owned()
    };
    match frame {
        NodeFrame::Hello(_) => "hello".to_owned(),
        NodeFrame::Entry(piece) => {
            let what = match (&piece.entry, &piece.turn) {
                (Some(EntryBody::Message { text, .. }), _) => format!("message: {}", short(text)),
                (Some(EntryBody::Text { text }), _) => format!("text{}: {}", if piece.open { "+" } else { "" }, short(text)),
                (Some(EntryBody::Thinking { text }), _) => format!("thinking{}: {}", if piece.open { "+" } else { "" }, short(text)),
                (Some(EntryBody::Action { label, state, .. }), _) => {
                    let detail = piece.detail.as_ref();
                    let by_node = if detail.is_some_and(|d| d.closed_by_node) { " (marked returned by the node)" } else { "" };
                    let output = detail.and_then(|d| d.output.as_deref()).map(|o| format!(" -> {}", short(o))).unwrap_or_default();
                    format!("action {state:?}: {}{by_node}{output}", short(label))
                }
                (Some(EntryBody::Helper { thread, state }), _) => format!("helper {} {state:?}", tail(thread)),
                (Some(EntryBody::Ask { .. }), _) => match &piece.ask {
                    Some(ask) => {
                        let asked: Vec<String> = ask.questions.iter().map(|q| format!("{} [{}]", short(&q.text), q.options.join("|"))).collect();
                        let answered: Vec<String> = ask.answers.iter().map(|a| a.labels.join("+")).collect();
                        let answer = if answered.is_empty() { String::new() } else { format!(" -> {}", answered.join(", ")) };
                        format!("ask {:?} {:?}: {}{answer}", ask.kind, ask.state, asked.join(" / "))
                    }
                    None => "ask".to_owned(),
                },
                (Some(EntryBody::Compaction { before, after, .. }), _) => format!("compaction: {before} -> {after}"),
                (Some(_), _) => "entry".to_owned(),
                (None, Some(TurnMark::Started { harness, model, .. })) => {
                    format!("turn started ({} {})", harness.as_deref().unwrap_or("-"), model.as_deref().unwrap_or("-"))
                }
                (None, Some(TurnMark::Ended { outcome, error, .. })) => {
                    format!("turn ended {outcome:?}{}", error.as_deref().map(|e| format!(": {}", short(e))).unwrap_or_default())
                }
                (None, None) => "empty".to_owned(),
            };
            format!("{} #{} {what}", tail(&piece.thread), piece.seq)
        }
        NodeFrame::State(state) => format!("{} state {:?}", tail(&state.thread), state.state),
        NodeFrame::Helper(helper) => {
            format!("may {} start, asks {} ({} \"{}\")", tail(&helper.thread), tail(&helper.parent), helper.harness, short(&helper.title))
        }
        NodeFrame::Context(context) => {
            let number = |n: Option<u64>| n.map_or("?".to_owned(), |n| n.to_string());
            format!("{} context {} of {}", tail(&context.thread), number(context.used), number(context.limit))
        }
        NodeFrame::Quiet(quiet) => format!("{} quiet for {} ms", tail(&quiet.thread), quiet.quiet_ms),
        NodeFrame::Applied(applied) => {
            format!("applied {} {}", applied.id, if applied.ok { "ok".to_owned() } else { format!("refused: {}", short(applied.error.as_deref().unwrap_or(""))) })
        }
        NodeFrame::Carries(_) => "carries".to_owned(),
        NodeFrame::Held(held) => format!("{} holds {} message(s)", tail(&held.thread), held.messages.len()),
        NodeFrame::Ended(ended) => {
            let processes = if ended.processes { ", and the thread's processes" } else { "" };
            format!("{} ended after the stop: {}{processes}", tail(&ended.thread), short(&ended.what.join("; ")))
        }
        NodeFrame::HelperWithdrawn(withdrawn) => format!("{} asks for {} no longer: {}", tail(&withdrawn.parent), tail(&withdrawn.helper), short(&withdrawn.reason)),
        NodeFrame::ToolCall(call) => format!("{} calls {} {}", tail(&call.thread), call.tool, short(&call.arguments.to_string())),
        NodeFrame::SourceState(state) => format!("source {} {:?}: {} sessions", state.source, state.state, state.sessions),
        NodeFrame::Sessions(frame) => format!("source {}: {} row(s)", frame.source, frame.rows.len()),
        NodeFrame::SessionPage(page) => format!("page {} of {}: {} entries", page.id, page.session, page.entries.len()),
        NodeFrame::Found(found) => {
            let each: Vec<String> = found
                .harnesses
                .iter()
                .map(|harness| {
                    let sessions = harness.sessions.as_ref().map(|folder| format!(", {} sessions", folder.count)).unwrap_or_default();
                    let how = if harness.installed { harness.version.clone().unwrap_or_else(|| "installed".into()) } else { "not installed".into() };
                    format!("{} {how}{sessions}", harness.harness)
                })
                .collect();
            format!("found for {}: {}", found.id, each.join("; "))
        }
        NodeFrame::FolderPage(page) => format!("folder {}: {} entries", page.id, page.entries.len()),
        NodeFrame::FilePiece(piece) => format!("file {}: {} bytes", piece.id, piece.length),
        NodeFrame::SearchFound(found) => format!("search {}: {} matches{}", found.id, found.matches.len(), if found.end.is_some() { ", the end" } else { "" }),
        NodeFrame::VolumesPage(page) => format!("volumes {}: {}", page.id, page.volumes.len()),
        NodeFrame::FilesFound(found) => format!("found {}: {} hits", found.id, found.hits.len()),
        NodeFrame::RecentFilesPage(page) => format!("recent {}: {} threads, {} files", page.id, page.threads.len(), page.files.len()),
        NodeFrame::FileRevealed(shown) => format!("revealed {}: {}", shown.id, shown.error.as_deref().or(shown.path.as_deref()).unwrap_or("")),
        NodeFrame::FileStatResult(_) | NodeFrame::FileStageResult(_) | NodeFrame::FileCommitResult(_) | NodeFrame::FileHistoryResult(_) | NodeFrame::FileRestoreResult(_) | NodeFrame::FileStagesAborted(_) | NodeFrame::FileEditResult(_) | NodeFrame::FileMkdirResult(_) | NodeFrame::FileMoveResult(_) | NodeFrame::FileDeleteResult(_) => format!("file write {}", file_write_id(frame).unwrap_or_default()),
        NodeFrame::Installing(installing) => format!(
            "installing {} {:?}: {}{}{}",
            installing.harness,
            installing.state,
            short(&installing.lines.join(" | ")),
            installing.version.as_deref().map(|version| format!(" version {version}")).unwrap_or_default(),
            installing.error.as_deref().map(|error| format!(" error {}", short(error))).unwrap_or_default()
        ),
        NodeFrame::SignInLink(link) => format!("sign-in {} for {}: an address", link.id, link.account),
        NodeFrame::HarnessSignInState(state) => format!("harness sign-in {} for {}: {}", state.id, state.harness, state.state),
        NodeFrame::OauthCaptureState(state) => format!("oauth capture {}: {}", state.id, state.state),
        NodeFrame::OauthCaptureCaught(caught) => format!("oauth capture {}: caught", caught.id),
        NodeFrame::OauthCaptureDelivered(delivered) => format!("oauth return for {}: {}", delivered.id, delivered.reason.as_deref().unwrap_or("delivered")),
        NodeFrame::HarnessUpdatesState(state) => format!("harness updates {} for {}: {}", state.id, state.harness, state.state),
        NodeFrame::SignInEnded(ended) => format!("sign-in {} for {}: {}", ended.id, ended.account, ended.failed.as_deref().unwrap_or("done")),
        NodeFrame::Changes(changes) => format!("changes {}: {} files{}", changes.id, changes.files.len(), changes.error.as_deref().map(|error| format!(" error {}", short(error))).unwrap_or_default()),
        NodeFrame::Rewind(rewind) => format!("rewind {}: {} files{}", rewind.id, rewind.affected_files.len(), rewind.error.as_deref().map(|error| format!(" error {}", short(error))).unwrap_or_default()),
        NodeFrame::Forge(forge) => format!("forge {}: {} items{}", forge.id, forge.items.len(), forge.error.as_deref().map(|error| format!(" error {}", short(error))).unwrap_or_default()),
        NodeFrame::ReaderRunResult(ran) => format!("reader run {}: {:?}, {} records", ran.id, ran.outcome, ran.records.len()),
        NodeFrame::IntegrationAnswer(answer) => format!("integration {}: {:?}", answer.id, answer.result),
        NodeFrame::ConnectionChecked(checked) => format!("connection check {}: {:?}{}", checked.id, checked.outcome, checked.reason.as_deref().map(|reason| format!(" {}", short(reason))).unwrap_or_default()),
        NodeFrame::Usage(usage) => format!("usage {}: {} turns", usage.upto, usage.events.len()),
        NodeFrame::Vm(report) => format!("vm: {} available, {} VMs", if report.available { "is" } else { "not" }, report.active.len()),
        NodeFrame::JobOut(out) => format!("job {}: {:?}", out.job, out.out),
        NodeFrame::HarnessAnswer(answer) => format!("system job {}: {}", answer.id, match (&answer.text, &answer.error) { (Some(text), _) => short(text), (None, Some(error)) => format!("failed: {}", short(error)), (None, None) => "nothing".to_owned() }),
        NodeFrame::UpdateState(report) => format!("update {} to {}: {:?}{}", report.id, report.version, report.state, report.error.as_deref().map(|error| format!(" {}", short(error))).unwrap_or_default()),
        NodeFrame::GatewayHttpReq(req) => format!("gateway {} {} {}", req.req_id, req.method, req.path_and_query),
        NodeFrame::GatewayHttpReqChunk(_) | NodeFrame::GatewayHttpReqEnd(_) => String::new(),
        NodeFrame::GatewayHttpCancel(cancel) => format!("gateway {} cancelled", cancel.req_id),
        NodeFrame::ReadAttachment(read) => format!("read attachment {} at {}", read.attachment, read.offset),
        NodeFrame::ReadSkillBlob(read) => format!("read skill file {} at {}", &read.sha256[..read.sha256.len().min(12)], read.offset),
        NodeFrame::ReadSkillBundle(read) => format!("read skill bundle {} at {}", read.bundle_hash, read.offset),
        NodeFrame::LocalSkillsDetected(found) => format!("local skills {}: {} found", found.id, found.skills.len()),
        NodeFrame::MachineTelemetry(said) => format!("telemetry {}: {}", said.id, if said.telemetry.is_some() { "sampled" } else { "none" }),
        NodeFrame::McpProxyReq(req) => format!("mcp call {} of {}", req.call_id, req.server),
        NodeFrame::McpProxyReply(reply) => format!("mcp answer {}", reply.call_id),
        NodeFrame::McpProxyCancel(cancel) => format!("mcp cancel {}", cancel.call_id),
        NodeFrame::McpProxyClose(close) => format!("mcp close {}", close.server),
        NodeFrame::McpProxyServerNotice(notice) => format!("mcp notice of {}", notice.server),
        NodeFrame::McpTestResult(result) => format!("mcp test {} {:?}", result.id, result.status),
        NodeFrame::CancelToolCall(cancel) => format!("cancel call {} of {}", cancel.call, cancel.thread),
        NodeFrame::RoutineWatchEvent(event) => format!("routine {} watch event {}: {} line(s)", event.routine, event.seq, event.payloads.len()),
        NodeFrame::RoutineWatchState(state) => format!("routine {} watcher {:?}", state.routine, state.report),
        NodeFrame::RoutineScriptResult(result) => format!("routine {} run {}: exit {:?}", result.routine, result.run, result.exit_code),
        NodeFrame::PageActionResult(ran) => format!("page action {}: ok {}", ran.id, ran.ok),
        NodeFrame::Cua(status) => format!("computer use: {} available, generation {}", if status.available { "is" } else { "not" }, status.generation),
        NodeFrame::CuaPip(frame) => format!("live frame {} of {}", frame.seq, frame.thread_id),
        NodeFrame::VerificationRequired(frame) => format!("{frame:?}"),
        NodeFrame::CuaRpcReq(req) => format!("remote computer use {} of {}", req.req_id, req.thread),
        NodeFrame::CuaRpcCancel(cancel) => format!("remote computer use {} cancelled", cancel.req_id),
        NodeFrame::CuaRpcReply(reply) => format!("remote computer use {} answered: {}", reply.req_id, reply.ok),
        NodeFrame::CuaEntry(entry) => format!("remote computer use entry {} of {}", entry.key, entry.thread),
        NodeFrame::HarnessModels(frame) => format!("harness models of {}: {}", frame.harness, frame.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", ")),
        NodeFrame::GitBundleExported(_) | NodeFrame::GitBundlePiece(_) | NodeFrame::GitBundleBaseChecked(_) | NodeFrame::GitBundleStaged(_) | NodeFrame::GitBundleApplied(_) | NodeFrame::GitCheckpointBranchesResult(_) => format!("branch handoff {}", git_handoff_id(frame).unwrap_or_default()),
        NodeFrame::CodexSecurityScan(scan) => format!("codex security scan {} of {}: {}", scan.run_id, scan.thread, scan.status),
        NodeFrame::SlotDrained(drained) => format!("slot {} of {} drained (lost: {}, kept: {})", drained.slot_id, drained.thread, drained.lost, drained.kept),
        NodeFrame::DrainingSlots(said) => format!("{} slots still draining", said.slots.len()),
        NodeFrame::PreviewsMade(said) => format!("{} smaller copies told of {}", said.made.len(), said.id),
        NodeFrame::PermissionBlocked(alert) => format!("OS permission {} {}", alert.key, if alert.active { "blocked" } else { "resolved" }),
        NodeFrame::Diagnostics(look) => format!("diagnostics: {} logs, {} stores", look.logs.len(), look.stores.len()),
        NodeFrame::VaultCardFilled(filled) => format!("vault card fill {}: {}", filled.id, if filled.ok { "filled" } else { "not filled" }),
        // Never a value: an id, whether it went, a count.
        NodeFrame::VaultLoginFilled(filled) => format!("vault login fill {}: {}", filled.id, if filled.ok { "filled" } else { "not filled" }),
        NodeFrame::VaultSyncProbed(probed) => format!("vault probe {}: {} managers", probed.id, probed.found.len()),
        NodeFrame::VaultSyncBatch(batch) => format!("vault pull {}: {} items", batch.id, batch.items.len()),
        NodeFrame::VaultSyncPushed(pushed) => format!("vault push {}: {}", pushed.id, if pushed.ok { "answered" } else { "refused" }),
        NodeFrame::VaultSyncJitFetched(fetched) => format!("vault live fetch {}: {}", fetched.id, if fetched.ok { "answered" } else { "refused" }),
        NodeFrame::Terminal(pill_proto::terminal::NodeTerminalFrame::Reply { req, .. }) => format!("terminal answer {req}"),
        NodeFrame::Terminal(pill_proto::terminal::NodeTerminalFrame::Event { terminal_id, .. }) => format!("terminal {terminal_id} event"),
        NodeFrame::Terminal(pill_proto::terminal::NodeTerminalFrame::Replay { req, terminal_id, .. }) => format!("terminal {terminal_id} replay for {req}"),
        NodeFrame::Terminal(pill_proto::terminal::NodeTerminalFrame::Unknown) => String::new(),
        NodeFrame::Storage(report) => format!("storage {} bytes, {} reclaimable", report.total_bytes, report.reclaimable_bytes),
        NodeFrame::Spotlight(report) => format!("spotlight {}, {} excluded", if report.enabled { "on" } else { "off" }, report.managed_count),
        NodeFrame::AskerCheck(asked) => format!("may {} still ask for a run in {}", asked.parent, asked.thread),
        NodeFrame::Heartbeat(_) | NodeFrame::Unknown => String::new(),
    }
}

// --- reading a list ----------------------------------------------------------

/// One word for each piece, for comparing lists and for messages.
pub fn kinds(pieces: &[EntryFrame]) -> Vec<String> {
    pieces
        .iter()
        .map(|piece| match (&piece.entry, &piece.turn) {
            (Some(EntryBody::Message { .. }), _) => "message".to_owned(),
            (Some(EntryBody::Text { .. }), _) => if piece.open { "text+" } else { "text" }.to_owned(),
            (Some(EntryBody::Thinking { .. }), _) => if piece.open { "thinking+" } else { "thinking" }.to_owned(),
            (Some(EntryBody::Action { state, .. }), _) => format!("action:{state:?}"),
            (Some(EntryBody::Helper { state, .. }), _) => format!("helper:{state:?}"),
            (Some(EntryBody::Ask { .. }), _) => format!("ask:{:?}", piece.ask.as_ref().map(|ask| ask.state).unwrap_or_default()),
            (Some(EntryBody::Compaction { .. }), _) => "compaction".to_owned(),
            (Some(_), _) => "entry".to_owned(),
            (None, Some(TurnMark::Started { .. })) => "started".to_owned(),
            (None, Some(TurnMark::Ended { outcome, .. })) => format!("ended:{outcome:?}"),
            (None, None) => "empty".to_owned(),
        })
        .collect()
}

/// A list with the pieces of each block joined: what was said and done,
/// whatever way the text happened to be cut.
pub fn joined(pieces: &[EntryFrame]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open_text: Option<(u64, usize)> = None;
    for piece in pieces {
        match (&piece.entry, &piece.turn) {
            (Some(EntryBody::Text { text }), _) | (Some(EntryBody::Thinking { text }), _) => {
                let word = if matches!(piece.entry, Some(EntryBody::Text { .. })) { "text" } else { "thinking" };
                match open_text {
                    Some((block, at)) if block == piece.block => out[at].push_str(text),
                    _ => {
                        out.push(format!("{word}:{text}"));
                        open_text = Some((piece.block, out.len() - 1));
                    }
                }
            }
            (Some(EntryBody::Message { text, .. }), _) => out.push(format!("message:{text}")),
            (Some(EntryBody::Action { label, state, .. }), _) => out.push(format!("action:{label}:{state:?}")),
            (Some(EntryBody::Helper { state, .. }), _) => out.push(format!("helper:{state:?}")),
            (Some(_), _) => out.push("entry".to_owned()),
            (None, Some(TurnMark::Started { .. })) => out.push("started".to_owned()),
            (None, Some(TurnMark::Ended { outcome, .. })) => out.push(format!("ended:{outcome:?}")),
            (None, None) => out.push("empty".to_owned()),
        }
    }
    out
}

/// Check a list as the hub holds it: numbered from one with no gap, and no
/// block left open once its turn has ended.
pub fn assert_whole(pieces: &[EntryFrame]) {
    for (at, piece) in pieces.iter().enumerate() {
        assert_eq!(piece.seq, at as u64 + 1, "the list has a gap or a repeat at place {at}");
    }
    let mut open: HashMap<u64, usize> = HashMap::new();
    for (at, piece) in pieces.iter().enumerate() {
        if piece.block != 0 {
            if piece.open {
                open.insert(piece.block, at);
            } else {
                open.remove(&piece.block);
            }
        }
        if matches!(piece.turn, Some(TurnMark::Ended { .. })) {
            assert!(open.is_empty(), "blocks {open:?} were still open when the turn ended at piece {}", piece.seq);
        }
    }
}

// --- the node, as a process ----------------------------------------------------

/// A folder for one test, removed when the test passes.
pub struct Scratch {
    pub dir: PathBuf,
}

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("pill-node-{name}-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).expect("a folder for the test");
        Scratch { dir }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.dir);
        } else {
            eprintln!("the test's folder is kept: {}", self.dir.display());
        }
    }
}

/// A loopback port free when it is given, for a node to listen on.
///
/// Never one the system picks itself: a port read off a `:0` bind and let
/// go is the system's to hand out again, to any other `:0` bind or outgoing
/// connection (a test's in-process hub, another test's node), and one taken
/// before the node binds it ends the node with "Address already in use"
/// while its test waits for a hello that never comes. These come from below
/// the system's ephemeral range ([`fixed_ports`]), each one at most once per
/// test process, and never one another test process was given
/// ([`ports::claimed`]).
///
/// Each is looked at by connecting, on IPv4 and IPv6 loopback
/// ([`ports::free_in`]), never by binding; loopback connections that keep
/// timing out (a firewall dropping them) stop the look at once.
pub fn free_port() -> u16 {
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    free_port_by(&GIVEN)
}

/// [`free_port`], at the next place `given` counts instead of the one all
/// tests share: for a test that must know which port is looked at next,
/// whatever tests running beside it in the same process take. Two counters
/// give the same ports from the same count: start one of its own far from 0,
/// where the shared one starts.
pub fn free_port_by(given: &AtomicU64) -> u16 {
    let ports = fixed_ports();
    let span = u64::from(ports.end - ports.start);
    ports::free_in(ports, u64::from(std::process::id()).wrapping_mul(2_654_435_761) % span, given)
}

/// The node's program: `PILL_NODE_BIN`, where the tests run on another machine
/// than they were built on, else the one built with them.
pub fn node_program() -> PathBuf {
    std::env::var_os("PILL_NODE_BIN").map_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_pill-node")), PathBuf::from)
}

pub struct NodeProcess {
    child: Option<Child>,
    /// The node's folder.
    pub data: PathBuf,
    pub engine_port: u16,
    /// The node's home folder. `None` leaves the one this test runs in,
    /// where harnesses that were installed can be found.
    home: Option<PathBuf>,
    log: PathBuf,
    hub: String,
}

impl NodeProcess {
    /// Start the node in `dir`, dialling `hub`. `env` is added to its
    /// environment: the knobs of the engine's stand-in agent go here.
    pub fn start(dir: &Path, hub: &str, engine_port: u16, env: &[(&str, &str)]) -> NodeProcess {
        let mut node = NodeProcess {
            child: None,
            data: dir.join("node"),
            engine_port,
            home: Some(dir.join("home")),
            log: dir.join("node.log"),
            hub: hub.to_owned(),
        };
        node.start_again(env);
        node
    }

    /// As [`NodeProcess::start`], in the home folder this test runs in.
    pub fn start_at_home(dir: &Path, hub: &str, engine_port: u16, env: &[(&str, &str)]) -> NodeProcess {
        let mut node = NodeProcess {
            child: None,
            data: dir.join("node"),
            engine_port,
            home: None,
            log: dir.join("node.log"),
            hub: hub.to_owned(),
        };
        node.start_again(env);
        node
    }

    /// Start it again in the same folder, as after a crash or a restart.
    ///
    /// The tests may themselves run in a harness's thread, which gives them
    /// variables a version probe is told by ([`PROBE_VARIABLES`]). The node
    /// is given none of those, unless `env` says so: all it runs would pass
    /// for a probe.
    pub fn start_again(&mut self, env: &[(&str, &str)]) {
        assert!(self.child.is_none(), "the node is still running");
        if let Some(home) = &self.home {
            std::fs::create_dir_all(home).expect("a home for the node");
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&self.log).expect("the node's log");
        // A command to run the node under, when one is named: a tracer, say.
        // It must leave the node as the process it was asked to start.
        let under = std::env::var("PILL_NODE_UNDER").unwrap_or_default();
        let mut words = under.split_whitespace();
        let mut command = match words.next() {
            Some(first) => {
                let mut command = Command::new(first);
                command.args(words).arg(node_program());
                command
            }
            None => Command::new(node_program()),
        };
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") || PROBE_VARIABLES.contains(&name.as_str()) {
                command.env_remove(name);
            }
        }
        command
            .arg("run")
            .env("PILL_NODE_DATA", &self.data)
            .env("PILL_HUB", &self.hub)
            .env("PILL_NODE_KEY", "a-key-for-the-test")
            .env("PILL_ENGINE_PORT", self.engine_port.to_string())
            .env("PILL_HEARTBEAT_MS", "300")
            // Never releases.pill.dev from a test: a box with a hypervisor
            // would otherwise fetch the guest image (a test may still say
            // otherwise in `env`).
            .env("PILL_VM_AUTO_FETCH", "0")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("the node's log, again"))
            .stderr(log);
        if let Some(home) = &self.home {
            command.env("HOME", home);
        }
        self.child = Some(command.spawn().expect("the node starts"));
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().map(Child::id).unwrap_or(0)
    }

    /// End it at once, as a crash does: nothing is tidied.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Wait for the node to exit by itself. Gives its exit code, or `None`
    /// when it is still running after `limit`.
    pub fn exited(&mut self, limit: Duration) -> Option<i32> {
        let deadline = Instant::now() + limit;
        loop {
            match self.child.as_mut()?.try_wait() {
                Ok(Some(status)) => {
                    self.child = None;
                    return Some(status.code().unwrap_or(-1));
                }
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => return None,
            }
        }
    }

    /// Start a second node on the same folder and wait for it to exit:
    /// its exit code and what it said. The node that is running stays.
    pub fn start_a_second(&self, env: &[(&str, &str)]) -> (Option<i32>, String) {
        let mut command = Command::new(node_program());
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        command
            .arg("run")
            .env("PILL_NODE_DATA", &self.data)
            .env("PILL_HUB", &self.hub)
            .env("PILL_NODE_KEY", "a-key-for-the-test")
            .env("PILL_ENGINE_PORT", free_port().to_string())
            .env("PILL_VM_AUTO_FETCH", "0")
            .envs(env.iter().copied())
            .stdin(Stdio::null());
        if let Some(home) = &self.home {
            command.env("HOME", home);
        }
        let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("a second node starts");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    break;
                }
            }
        }
        let output = child.wait_with_output().expect("what the second node said");
        (output.status.code(), format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
    }

    /// Stop it the way a service manager does, and wait.
    pub fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // SAFETY: a plain signal to a child of this process.
        #[cfg(unix)]
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        // Windows has no gentler ask than this.
        #[cfg(not(unix))]
        let _ = child.kill();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
            }
        }
    }

    /// The mark the node puts on every process started under it.
    pub fn mark(&self) -> String {
        std::fs::canonicalize(&self.data).unwrap_or_else(|_| self.data.clone()).to_string_lossy().into_owned()
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// What the node's log says, when a test is about to fail.
    pub fn log_tail(&self) -> String {
        let log = self.log();
        let lines: Vec<&str> = log.lines().collect();
        lines[lines.len().saturating_sub(60)..].join("\n")
    }
}

impl Drop for NodeProcess {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- the node's log ---\n{}", self.log_tail());
        }
        self.stop();
        // Whatever a killed node left behind: nothing of a test outlives it.
        let mark = self.mark();
        for pid in marked(&mark) {
            // SAFETY: a plain signal to a process this test's node started.
            #[cfg(unix)]
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            #[cfg(not(unix))]
            if let Some(process) = process_table(sysinfo::ProcessRefreshKind::new(), Some(pid)).process(sysinfo::Pid::from_u32(pid)) {
                process.kill();
            }
        }
    }
}

/// The system's process table, read as the node reads it (`sysinfo`), so the
/// tests see processes the same way on Linux and macOS. `only`: one process.
fn process_table(kind: sysinfo::ProcessRefreshKind, only: Option<u32>) -> sysinfo::System {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let mut system = System::new();
    match only {
        Some(pid) => {
            let pids = [Pid::from_u32(pid)];
            system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), kind);
        }
        None => {
            system.refresh_processes_specifics(ProcessesToUpdate::All, kind);
        }
    }
    system
}

/// Whether a process exists and has not ended.
pub fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    #[cfg(unix)]
    if unsafe { libc::kill(pid as i32, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM) {
        return false;
    }
    // One that has ended and waits to be reaped is not alive.
    let table = process_table(sysinfo::ProcessRefreshKind::new(), Some(pid));
    table.process(sysinfo::Pid::from_u32(pid)).is_some_and(|process| !matches!(process.status(), sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead))
}

/// The live processes that carry a node's mark, other than `except`.
pub fn marked(mark: &str) -> Vec<u32> {
    let wanted = format!("PILL_NODE_RUN={mark}");
    let table = process_table(sysinfo::ProcessRefreshKind::new().with_environ(sysinfo::UpdateKind::Always), None);
    let mut found: Vec<u32> = table
        .processes()
        .iter()
        .filter(|(_, process)| process.thread_kind().is_none() && process.environ().iter().any(|var| var.to_string_lossy() == wanted))
        .map(|(pid, _)| pid.as_u32())
        .filter(|pid| alive(*pid))
        .collect();
    found.sort_unstable();
    found
}

/// Whether a process was started with a variable of this name in its
/// environment. Its value is never read.
pub fn started_with(pid: u32, name: &str) -> bool {
    let wanted = format!("{name}=");
    let table = process_table(sysinfo::ProcessRefreshKind::new().with_environ(sysinfo::UpdateKind::Always), Some(pid));
    table.process(sysinfo::Pid::from_u32(pid)).is_some_and(|process| process.environ().iter().any(|var| var.to_string_lossy().starts_with(&wanted)))
}

/// The variables a version probe of the node's own is told by: two of those
/// it is given (`setup::PROBE_NO_AUTO_UPDATE_ENV`).
pub const PROBE_VARIABLES: [&str; 2] = ["MUSE_NO_AUTO_UPDATE", "OPENCODE_DISABLE_AUTOUPDATE"];

/// What a live node has running beside its own harness version probes, each
/// with what it is, for the message of a test that wants none of it.
///
/// A probe belongs to no thread, and where a harness's launcher installs it
/// on first use (as some sandbox images' do) one runs on for seconds, in its
/// own time, while a test looks. Only what is known to be of one is left out:
/// it carries no thread's mark, and either it carries the variables the
/// node's own probes are told by ([`PROBE_VARIABLES`]), or it is,
/// or descends from, a command the node itself started that [`asks_a_version`]
/// (the engine's are given no such variables: `zeron_harness::executable`
/// waits 5 s for one, `zeron_engine::harness_updates` 20 s).
/// Whatever else carries the node's mark is listed. A node that has stopped
/// leaves no probe either: there, call [`assert_nothing_marked`].
pub fn running_beside_probes(node: &NodeProcess) -> Vec<String> {
    use sysinfo::{Pid, Process, ProcessRefreshKind, UpdateKind};
    let has = |process: &Process, start: &str| process.environ().iter().any(|var| var.to_string_lossy().starts_with(start));
    let wanted = format!("PILL_NODE_RUN={}", node.mark());
    let node = Pid::from_u32(node.pid());
    // One look at them all, so a process and its parents are of one moment.
    let table = process_table(ProcessRefreshKind::new().with_environ(UpdateKind::Always).with_cmd(UpdateKind::Always), None);
    let of_a_version_probe = |process: &Process| {
        let mut at = Some(process);
        // Bounded: a pid used again could make a circle of parents.
        for _ in 0..64 {
            let Some(process) = at else { return false };
            if process.parent() == Some(node) {
                return asks_a_version(process.cmd());
            }
            at = process.parent().and_then(|parent| table.process(parent));
        }
        false
    };
    let mut found: Vec<(u32, String)> = Vec::new();
    for (pid, process) in table.processes() {
        if process.thread_kind().is_some() || !process.environ().iter().any(|var| var.to_string_lossy() == wanted) {
            continue;
        }
        let of_a_thread = has(process, "PILL_THREAD=");
        let given_the_variables = PROBE_VARIABLES.iter().all(|name| has(process, &format!("{name}=")));
        if !of_a_thread && (given_the_variables || of_a_version_probe(process)) {
            continue;
        }
        let pid = pid.as_u32();
        if alive(pid) {
            let parent = process.parent().map(|parent| (parent.as_u32(), table.process(parent).map(whole_command)));
            found.push((pid, what_runs(pid, of_a_thread, parent, node.as_u32(), &whole_command(process))));
        }
    }
    found.sort_unstable();
    found.into_iter().map(|(_, what)| what).collect()
}

/// A line of [`running_beside_probes`]: a process, its whole command however
/// long (an installed harness's path alone can pass 70 characters, and what
/// it was asked comes after), and what started it. `parent` is its parent's
/// id and command, as the same look at the processes had them.
pub fn what_runs(pid: u32, of_a_thread: bool, parent: Option<(u32, Option<String>)>, node: u32, command: &str) -> String {
    let whose = if of_a_thread { "a thread's" } else { "no thread's" };
    let parent = match parent {
        Some((parent, _)) if parent == node => format!("parent {parent}, the node"),
        Some((parent, Some(started_by))) => format!("parent {parent} ({started_by}), node {node}"),
        Some((parent, None)) => format!("parent {parent} (gone), node {node}"),
        None => format!("no parent, node {node}"),
    };
    format!("{pid} ({whose}, {parent}): {command}")
}

/// Whether a command is one the engine looks at a harness with
/// (`zeron_engine::harness_updates`), changing nothing: `--version` of any;
/// what Grok and Hermes are asked in words of their own, and `doctor` of
/// Claude Code, which names its release channel; and what a package manager
/// is asked about a harness it installed. Those words are plain enough to be
/// another program's, so there the program is looked at too: the word before
/// them, as a script's interpreter comes first.
pub fn asks_a_version(command: &[std::ffi::OsString]) -> bool {
    // `grok`, and what its launcher may run in its place: `grok-linux-x64`.
    let is = |program: &str, name: &str| {
        let file = Path::new(program).file_name().and_then(|file| file.to_str()).unwrap_or_default();
        file.split(['-', '.']).next() == Some(name)
    };
    let words: Vec<&str> = command.iter().map(|word| word.to_str().unwrap_or_default()).collect();
    match words[..] {
        [.., "--version"] => true,
        [.., program, "version"] => is(program, "grok"),
        [.., program, "update", "--check"] => is(program, "grok") || is(program, "hermes"),
        [.., program, "doctor"] => is(program, "claude"),
        // Who owns an installed file, and the release Homebrew has of it.
        [.., program, "-S", _] => Path::new(program).file_name().is_some_and(|file| file == "dpkg-query"),
        [.., program, "-qf", "--qf", r"%{NAME}\n", _] => is(program, "rpm"),
        [.., program, "-Qqo", _] => is(program, "pacman"),
        [.., program, "--prefix"] => is(program, "brew"),
        [.., program, "info", "--cask" | "--formula", "--json=v2", _] => is(program, "brew"),
        _ => false,
    }
}

/// Nothing carries a node's mark, once it has stopped: a version probe is not
/// passed over here. What is left is said, each with its command.
#[track_caller]
pub fn assert_nothing_marked(mark: &str) {
    let left: Vec<(u32, String)> = marked(mark).into_iter().map(|pid| (pid, command_of(pid))).collect();
    assert!(left.is_empty(), "a node that stops leaves nothing running: {left:#?}");
}

/// A process's command as it was started, cut short. Its environment is
/// never read here.
pub fn command_of(pid: u32) -> String {
    let table = process_table(sysinfo::ProcessRefreshKind::new().with_cmd(sysinfo::UpdateKind::Always), Some(pid));
    table.process(sysinfo::Pid::from_u32(pid)).map(cut_command).unwrap_or_default()
}

fn whole_command(process: &sysinfo::Process) -> String {
    let words: Vec<String> = process.cmd().iter().map(|word| word.to_string_lossy().into_owned()).filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

fn cut_command(process: &sysinfo::Process) -> String {
    let line = whole_command(process);
    if line.chars().count() > 70 { format!("{}...", line.chars().take(70).collect::<String>()) } else { line }
}

/// A thread's token as the node's store holds it now, read through a second
/// connection that cannot write.
pub fn kept_token(node: &NodeProcess, thread: &ThreadId) -> Option<String> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    db.query_row("SELECT token FROM threads WHERE thread = ?1", [thread.to_string()], |row| row.get::<_, Option<String>>(0)).ok().flatten()
}

/// The last piece of a thread the node has recorded as acknowledged by
/// the hub (`threads.acked`), read through a second connection that
/// cannot write.
pub fn kept_acked(node: &NodeProcess, thread: &ThreadId) -> Option<i64> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    db.query_row("SELECT acked FROM threads WHERE thread = ?1", [thread.to_string()], |row| row.get::<_, i64>(0)).ok()
}

/// Waits, up to `limit`, until `ready` holds; panics with `what` if it never does.
pub async fn until(what: &str, limit: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// What the node gives a thread's harness to reach the node's own tool
/// server: where it listens and the thread's key. Read from the node's
/// store through a second connection that cannot write. `None` until the
/// thread has had a run.
pub fn tool_server_of(node: &NodeProcess, thread: &ThreadId) -> Option<(String, String)> {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let at: String = db.query_row("SELECT value FROM meta WHERE key = 'tools_at'", [], |row| row.get(0)).ok()?;
    let key = db.query_row("SELECT tools_key FROM threads WHERE thread = ?1", [thread.to_string()], |row| row.get::<_, Option<String>>(0)).ok().flatten()?;
    Some((at, key))
}

/// One message to the node's tool server over HTTP, showing `key`: its
/// status, and the session it opened, if it opened one.
pub async fn http_tool_request(at: &str, key: &str, session: Option<&str>, method: &str) -> (u16, Option<String>) {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": {} }).to_string();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut request = client.post(format!("http://{at}/mcp")).bearer_auth(key).header("accept", "application/json").header("content-type", "application/json").body(body);
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    let answer = request.send().await.expect("the node's tool server answers");
    let opened = answer.headers().get("mcp-session-id").and_then(|id| id.to_str().ok()).map(str::to_owned);
    (answer.status().as_u16(), opened)
}

/// That `old`, a thread's tools key before, is retired: a session it had
/// opened over HTTP is refused with it (401), no relay opens with it, and
/// the thread's last run was given another.
pub async fn tools_key_retired(node: &NodeProcess, thread: &ThreadId, old: &str, session: &str) {
    let (at, new) = tool_server_of(node, thread).expect("another key");
    assert_ne!(new, old, "the last run was given another");
    assert_eq!(http_tool_request(&at, old, Some(session), "tools/list").await.0, 401);
    assert_eq!(http_tool_request(&at, old, None, "initialize").await.0, 401);
    assert!(ToolClient::start_with(&at, old).await.is_err(), "no relay opens with it");
    ToolClient::start_with(&at, &new).await.expect("the new one serves");
}

/// A stand-in for a harness's side of the tool protocol. It starts
/// the node's tool server as a harness does, the node's own executable with
/// `tools`, and speaks to it over its input and output.
pub struct ToolClient {
    child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    next: u64,
    /// Notices the server sent, by method, in the order they came.
    pub notices: Vec<String>,
    /// Answers that came while another was waited for.
    answers: HashMap<u64, Value>,
}

impl ToolClient {
    /// Start the server for `thread` and say hello.
    pub async fn start(node: &NodeProcess, thread: &ThreadId) -> ToolClient {
        let deadline = Instant::now() + Duration::from_secs(20);
        let (at, key) = loop {
            match tool_server_of(node, thread) {
                Some(found) => break found,
                None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
                None => panic!("the node made no tool server for {thread}"),
            }
        };
        Self::start_with(&at, &key).await.expect("the node's tool server answers a hello")
    }

    /// Start the server with what a harness would be given, and say hello.
    pub async fn start_with(at: &str, key: &str) -> Result<ToolClient, String> {
        use tokio::io::AsyncBufReadExt;
        let mut command = tokio::process::Command::new(node_program());
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        let mut child = command
            .arg("tools")
            .env("PILL_TOOLS_AT", at)
            .env("PILL_TOOLS_KEY", key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| format!("the tool server did not start: {err}"))?;
        let input = child.stdin.take().expect("its input");
        let lines = tokio::io::BufReader::new(child.stdout.take().expect("its output")).lines();
        let mut client = ToolClient { child, input, lines, next: 0, notices: Vec::new(), answers: HashMap::new() };
        let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "a-stand-in-harness", "version": "0" } });
        let said = client.request("initialize", hello).await?;
        if said["serverInfo"]["name"] != "pill" || said["capabilities"]["tools"].is_null() {
            return Err(format!("not the hello of the node's tool server: {said}"));
        }
        client.notify("notifications/initialized").await;
        Ok(client)
    }

    async fn write(&mut self, message: Value) {
        use tokio::io::AsyncWriteExt;
        let mut line = serde_json::to_vec(&message).expect("a message as JSON");
        line.push(b'\n');
        self.input.write_all(&line).await.expect("the tool server takes a line");
        self.input.flush().await.expect("the tool server takes a line");
    }

    pub async fn notify(&mut self, method: &str) {
        self.write(json!({ "jsonrpc": "2.0", "method": method })).await;
    }

    /// Cancel the request `id`, as a harness does when its turn is
    /// interrupted.
    pub async fn cancel(&mut self, id: u64) {
        self.write(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id, "reason": "interrupted" } })).await;
    }

    /// Send a request and go on: its id, to wait for the answer later.
    pub async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await;
        id
    }

    /// Read one line from the server, within `limit`.
    async fn read(&mut self, limit: Duration) -> Result<(), String> {
        let line = tokio::time::timeout(limit, self.lines.next_line())
            .await
            .map_err(|_| format!("the tool server said nothing for {limit:?}"))?
            .map_err(|err| err.to_string())?
            .ok_or("the tool server ended")?;
        let message: Value = serde_json::from_str(&line).map_err(|err| format!("{err}: {line}"))?;
        match (message.get("id").and_then(Value::as_u64), message.get("method").and_then(Value::as_str)) {
            (Some(id), None) => {
                self.answers.insert(id, message);
            }
            (_, Some(method)) => self.notices.push(method.to_owned()),
            _ => return Err(format!("neither an answer nor a notice: {line}")),
        }
        Ok(())
    }

    /// The answer to the request `id`: its result, or its error as text.
    pub async fn answer(&mut self, id: u64, limit: Duration) -> Result<Value, String> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(message) = self.answers.remove(&id) {
                return match message.get("error") {
                    Some(error) => Err(error.to_string()),
                    None => Ok(message["result"].clone()),
                };
            }
            self.read(deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))).await?;
        }
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.send(method, params).await;
        self.answer(id, Duration::from_secs(30)).await
    }

    /// The names of the tools the server lists.
    pub async fn list(&mut self) -> Vec<String> {
        let listed = self.request("tools/list", json!({})).await.expect("the list of tools");
        listed["tools"].as_array().expect("a list").iter().map(|tool| tool["name"].as_str().unwrap_or_default().to_owned()).collect()
    }

    /// Begin a call of `tool` with one word; its id.
    pub async fn begin(&mut self, tool: &str, word: &str) -> u64 {
        self.send("tools/call", json!({ "name": tool, "arguments": { "word": word } })).await
    }

    /// What a call came to: the text the tool returned, or the text of its
    /// error.
    pub async fn outcome(&mut self, id: u64, limit: Duration) -> Result<String, String> {
        let result = self.answer(id, limit).await.expect("a call is answered with a result, failed or not");
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_owned();
        if result["isError"].as_bool().unwrap_or(false) { Err(text) } else { Ok(text) }
    }

    pub async fn call(&mut self, tool: &str, word: &str) -> Result<String, String> {
        let id = self.begin(tool, word).await;
        self.outcome(id, Duration::from_secs(60)).await
    }

    /// Wait until the server has sent the notice `method`.
    pub async fn noticed(&mut self, method: &str, limit: Duration) {
        let deadline = Instant::now() + limit;
        while !self.notices.iter().any(|seen| seen == method) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the tool server never sent {method}");
            let _ = self.read(left).await;
        }
    }

    /// Whether the server's process has ended.
    pub fn ended(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

/// A process's resident memory in kilobytes and its open files. Open files
/// are counted from `/proc` on Linux; elsewhere they read 0.
pub fn footprint(pid: u32) -> (u64, usize) {
    let table = process_table(sysinfo::ProcessRefreshKind::new().with_memory(), Some(pid));
    let rss = table.process(sysinfo::Pid::from_u32(pid)).map_or(0, |process| process.memory() / 1024);
    let files = std::fs::read_dir(format!("/proc/{pid}/fd")).map(|dir| dir.count()).unwrap_or(0);
    (rss, files)
}

// --- the engine's local socket, as an agent's tool bridge uses it -------------

/// A plain client of the engine's local protocol: one JSON object for each
/// WebSocket text message. It speaks only what an agent's tool bridge speaks,
/// with the key the engine gives a bridge.
pub struct EngineSocket {
    socket: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
    next: u64,
}

impl EngineSocket {
    pub async fn connect(node: &NodeProcess) -> EngineSocket {
        Self::connect_to(node.engine_port, &node.data.join("engine").join("ipc-token-agent"), None).await
    }

    /// Connect as the tool bridge of the thread the engine knows by `serves`,
    /// with that thread's own key, which the engine's full one makes.
    pub async fn connect_for(node: &NodeProcess, serves: &str) -> EngineSocket {
        Self::connect_to(node.engine_port, &node.data.join("engine").join("ipc-token"), Some(serves)).await
    }

    /// Connect to an engine on `port` with the key in `key_file`, or the one
    /// it makes for the thread `serves`.
    pub async fn connect_to(port: u16, key_file: &Path, serves: Option<&str>) -> EngineSocket {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let attempt = async {
                let key = std::fs::read_to_string(key_file).map_err(|err| err.to_string())?;
                let mut request = format!("ws://127.0.0.1:{port}/").into_client_request().map_err(|err| err.to_string())?;
                let key = match serves {
                    Some(serves) => zeron_rpc::ipc_auth::chat_token(key.trim(), serves).map_err(|err| err.to_string())?,
                    None => key.trim().to_owned(),
                };
                let value = format!("Bearer {key}").parse().map_err(|_| "the key is not a header value".to_owned())?;
                request.headers_mut().insert("Authorization", value);
                if let Some(serves) = serves {
                    let value = serves.parse().map_err(|_| "the thread's id is not a header value".to_owned())?;
                    request.headers_mut().insert("x-zeron-chat", value);
                }
                tokio_tungstenite::connect_async(request).await.map(|(socket, _)| socket).map_err(|err| err.to_string())
            };
            match attempt.await {
                Ok(socket) => return EngineSocket { socket, next: 0 },
                Err(err) if Instant::now() >= deadline => panic!("the engine's socket: {err}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }

    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let request = json!({ "id": id, "method": method, "params": params });
        self.socket.send(Message::Text(request.to_string())).await.map_err(|err| err.to_string())?;
        let answer = async {
            loop {
                let message = self.socket.next().await.ok_or("the engine closed its socket")?.map_err(|err| err.to_string())?;
                let Message::Text(text) = message else {
                    continue;
                };
                let reply: Value = serde_json::from_str(&text).map_err(|err| err.to_string())?;
                if reply.get("id").and_then(Value::as_u64) != Some(id) {
                    continue;
                }
                if let Some(err) = reply.get("err") {
                    return Err(err.to_string());
                }
                return Ok(reply.get("ok").or_else(|| reply.get("item")).cloned().unwrap_or(Value::Null));
            }
        };
        let answer = tokio::time::timeout(Duration::from_secs(30), answer).await.map_err(|_| format!("{method}: no answer"))?;
        // A stream goes on after its first item: tell the engine to stop it.
        let _ = self.socket.send(Message::Text(json!({ "id": id, "cancel": true }).to_string())).await;
        answer
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.ask(method, params).await
    }

    /// The engine's own list of threads, as rows.
    pub async fn threads(&mut self) -> Vec<Value> {
        match self.ask("WatchChats", json!({ "changes": true })).await {
            Ok(Value::Array(rows)) => rows,
            other => panic!("the engine's list of threads: {other:?}"),
        }
    }

    /// The engine's row for the thread titled `title`.
    pub async fn thread_titled(&mut self, title: &str) -> Option<Value> {
        self.threads().await.into_iter().find(|row| row.get("title").and_then(Value::as_str) == Some(title))
    }

    pub async fn thread_by_id(&mut self, id: &str) -> Option<Value> {
        self.threads().await.into_iter().find(|row| row.get("id").and_then(Value::as_str) == Some(id))
    }
}

/// A prompt as the engine's tool bridge writes it when one thread's agent
/// sends another thread a message.
pub fn from_thread(title: &str, engine_id: &str, text: &str) -> String {
    format!("[Message from Zeron chat {title}. Reply to it with the Zeron `send_message` tool, chat {engine_id}.]\n\n{text}")
}

/// The id an answer to a branch handoff's order is under.
pub fn git_handoff_id(frame: &NodeFrame) -> Option<String> {
    Some(match frame {
        NodeFrame::GitBundleExported(f) => f.id.clone(),
        NodeFrame::GitBundlePiece(f) => f.id.clone(),
        NodeFrame::GitBundleBaseChecked(f) => f.id.clone(),
        NodeFrame::GitBundleStaged(f) => f.id.clone(),
        NodeFrame::GitBundleApplied(f) => f.id.clone(),
        NodeFrame::GitCheckpointBranchesResult(f) => f.id.clone(),
        _ => return None,
    })
}

/// The id an answer to a save of a file is under.
pub fn file_write_id(frame: &NodeFrame) -> Option<String> {
    Some(match frame {
        NodeFrame::FileStatResult(result) => result.id.clone(),
        NodeFrame::FileStageResult(result) => result.id.clone(),
        NodeFrame::FileCommitResult(result) => result.id.clone(),
        NodeFrame::FileHistoryResult(result) => result.id.clone(),
        NodeFrame::FileRestoreResult(result) => result.id.clone(),
        NodeFrame::FileStagesAborted(result) => result.id.clone(),
        NodeFrame::FileEditResult(result) => result.id.clone(),
        NodeFrame::FileMkdirResult(result) => result.id.clone(),
        NodeFrame::FileMoveResult(result) => result.id.clone(),
        NodeFrame::FileDeleteResult(result) => result.id.clone(),
        _ => return None,
    })
}
