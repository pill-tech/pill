//! What a hub says to its node: [`HubFrame`], grants, asks, jobs, changes, and the forge, connection and vault orders.

use super::*;

// ---------------------------------------------------------------------------
// Hub to node
// ---------------------------------------------------------------------------

/// What a hub sends. Every frame that asks for something carries an `id` the
/// hub chose, so sending it again does nothing twice; the node answers each
/// with [`Applied`].
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum HubFrame {
    /// The answer to [`Hello`].
    Welcome(Welcome),
    Ack(Ack),
    CreateThread(CreateThread),
    StartTurn(StartTurn),
    Steer(Steer),
    Interrupt(ThreadOrder),
    /// End a thread's processes. The thread stays and can take another turn.
    EndThread(ThreadOrder),
    /// Install or change a harness.
    Harness(HarnessOrder),
    Settings(Settings),
    /// The answer to a [`HelperFrame`]: the helper may start.
    HelperGranted(HelperGrant),
    /// The answer to a [`HelperFrame`]: the helper may not start.
    HelperRefused(HelperRefusal),
    /// The answer to an [`AskerCheck`].
    AskerChecked(AskerChecked),
    /// The answer to an ask a harness raised.
    Answer(AnswerOrder),
    /// An answer to a [`HelperFrame`]: the hub has the question and the
    /// helper must wait for room.
    HelperQueued(HelperQueued),
    /// The tools a thread's harness may call, in place of any sent before.
    Tools(ToolsOrder),
    /// A list of tools, kept by the node under its hash. Sent once per
    /// connection before the first [`HubFrame::ToolsRef`] naming it; never
    /// answered. Only to a node that says `tool_catalog_hash`.
    ToolCatalog(ToolCatalog),
    /// The tools a thread's harness may call, as a list the node was sent
    /// as a [`HubFrame::ToolCatalog`], by its hash: in place of any sent
    /// before. Answered with [`Applied`] under its id. Only to a node that
    /// says `tool_catalog_hash`.
    ToolsRef(ToolsRef),
    /// The answer to a [`ToolCallFrame`].
    ToolResult(ToolResult),
    /// The node is to stop.
    StopNode(StopNode),
    /// Read a folder of past sessions from now on, or no longer.
    Source(SourceOrder),
    /// Read one past session, a page at a time.
    ReadSession(ReadSession),
    /// Say which harnesses are on the node's machine: what setup offers.
    LookAround(LookAround),
    /// A thread is archived or removed: the node ends its processes and
    /// takes away what it placed for it outside its own folder.
    ArchiveThread(ArchiveThread),
    /// List a folder, a page at a time.
    ListFolder(ListFolder),
    /// Read part of a file.
    ReadFile(ReadFile),
    /// Search a folder for names or contents; matches stream back.
    SearchFiles(SearchFiles),
    /// Stop a search that is going.
    StopSearch(StopSearch),
    /// Sign a harness on the node's machine in, its own way, for an
    /// account that harness holds there.
    SignIn(SignInOrder),
    /// Say what a thread's turn changed in its folder.
    ReadChanges(ReadChanges),
    /// Say what rewinding a thread to a message would do to its files:
    /// answered with [`NodeFrame::Rewind`] under its id. Nothing is written.
    ReadRewind(ReadRewind),
    /// Rewind a thread to a message: its turn stopped, the files its turns
    /// touched since put back (with `restore_files`) and its harness
    /// session started afresh. Answered with [`NodeFrame::Rewind`].
    Rewind(RewindOrder),
    /// Run a forge's own command, signed in on the node, for a pull
    /// request, its checks or its review comments.
    ForgeCall(ForgeOrder),
    /// Check a connection's CLI, MCP server or reader on the node, without
    /// a shell; answered with [`NodeFrame::ConnectionChecked`] under its id.
    /// Only to a node that says `connection_check`.
    CheckConnection(ConnectionCheckOrder),
    /// Type one field of a vaulted card into a browser page on the node
    /// (`secret.card_fill`); answered with [`NodeFrame::VaultCardFilled`]
    /// under its id. Only to a node that says
    /// [`crate::vault::VAULT_CARD_FILL_FEATURE`]. Its value is never logged
    /// or kept by either side.
    VaultCardFill(VaultCardFill),
    /// Type one field of a vaulted login into a browser page on the node
    /// (`secret.login_fill`), only on a page whose HTTPS origin is one of
    /// the login's own; answered with [`NodeFrame::VaultLoginFilled`]
    /// under its id. Only to a machine of the owner's that says
    /// [`crate::vault::VAULT_LOGIN_FILL_FEATURE`].
    VaultLoginFill(VaultLoginFill),
    /// Which password managers the node's machine has, and whether each is
    /// ready; answered with [`NodeFrame::VaultSyncProbed`]. Only to a
    /// machine of the owner's that says [`crate::vault::VAULT_SYNC_FEATURE`].
    VaultSyncProbe(VaultSyncProbe),
    /// Read a source's items from a password manager on the node; answered
    /// with [`NodeFrame::VaultSyncBatch`]. Only to a machine of the owner's
    /// that says [`crate::vault::VAULT_SYNC_FEATURE`].
    VaultSyncPull(VaultSyncPull),
    /// Write one item back to a password manager on the node, checked
    /// against upstream's revision first; answered with
    /// [`NodeFrame::VaultSyncPushed`]. Only to a machine of the owner's
    /// that says [`crate::vault::VAULT_SYNC_FEATURE`].
    VaultSyncPush(VaultSyncPush),
    /// Fetch one item's values on the node when used; answered with
    /// [`NodeFrame::VaultSyncJitFetched`]. Only to a machine of the owner's
    /// that says [`crate::vault::VAULT_SYNC_JIT_FEATURE`].
    VaultSyncJitFetch(VaultSyncJitFetch),
    /// Run a reader's text on the node (`health` or `read`), never through
    /// a shell; answered with [`NodeFrame::ReaderRunResult`] under its id.
    /// Only to a node that says `reader_run`.
    RunReader(ReaderRunOrder),
    /// The hub holds every usage batch up to and including `upto`.
    UsageAck(UsageAck),
    /// Stop one of the node's VMs. Answered with [`Applied`].
    VmStop(VmStopOrder),
    /// Run a job's command for a thread, in the thread's folder: the node
    /// answers with [`JobOut`] frames under the job's id.
    RunJob(RunJob),
    /// Stop a job that runs, and everything it started.
    StopJob(StopJob),
    /// Update to a release: fetch it from the hub, check it, swap, come
    /// back on it. Only to a node that says [`crate::fleet::CAP_SELF_UPDATE`].
    Update(crate::fleet::UpdateOrder),
    /// The rollout behind an [`HubFrame::Update`] was called off: a node
    /// still staging or draining that order stops before it swaps and says
    /// `current`. Passed over by a node that has begun to swap, holds
    /// another order or none, and by one older than this frame (as
    /// [`HubFrame::Unknown`]).
    UpdateCancel(crate::fleet::UpdateCancel),
    /// A harness's own account, renewed (about ten minutes before the last
    /// grant lapses) or let go (`revoked`): the node writes it in place of
    /// the one it holds, for the turns that run on now.
    Grant(HarnessGrant),
    /// Run one system job (Memory's answer, a thread's name, a dictation's
    /// cleanup) as one turn of a harness, in an empty chat of its own with
    /// no tools, and answer with [`NodeFrame::HarnessAnswer`] under its id.
    /// Only to a node that says `harness_ask_bare`.
    AskHarness(AskHarness),
    /// Nobody waits for the system job `id` any longer (its time was up, its
    /// node stalled, its run hung, or whoever asked went away): the node
    /// stops its harness's turn and puts
    /// away everything the job made. A node with no such job passes it over;
    /// one older than this frame passes over it as [`HubFrame::Unknown`].
    CancelAsk(CancelAsk),
    /// A consult's warm session ([`AskHarness::keep_session`]) is done with
    /// (its consult cancelled, its thread archived or removed, its time
    /// up on the hub): the node ends what it holds of it (its chat, its
    /// home and folder) now. A node that keeps no such session passes it
    /// over; one older than this frame reads it as [`HubFrame::Unknown`].
    /// Only to a node that says [`CONSULT_WARM_SESSION_FEATURE`].
    CloseAskSession(CloseAskSession),
    /// A system job is likely soon (someone began to dictate, and its
    /// cleanup will follow): the node may start the harness bare now, with
    /// everything of the job but its input, so the [`HubFrame::AskHarness`]
    /// that follows finds it ready. Never answered, never a model request:
    /// a node that cannot, or does not want to, passes it over, and the ask
    /// runs as it always did. Only to a node that says
    /// [`HARNESS_WARM_FEATURE`].
    WarmHarness(WarmHarness),
    /// The member's stop, release or restart of the node's computer use,
    /// under an id the node answers with [`Applied`]. Only to a node that
    /// says `computer_use`.
    Cua(CuaOrder),
    /// Which of the node's computer-use threads a screen has open now, the
    /// whole set each time it changes: the node takes live frames only of
    /// those, and none of a thread nobody watches. Not an order: never
    /// answered. Only to a node that says `computer_use`.
    CuaWatch(CuaWatch),
    /// A person's input for the desktop one of the node's threads (or one
    /// that drives it from elsewhere) holds, which they took over. Taken in
    /// the order sent, never kept, never answered, never logged with what was
    /// typed. Only to a node that says [`crate::cua::CUA_TAKEOVER_FEATURE`].
    CuaInput(crate::cua::CuaInputOrder),
    /// The machines this link's threads may drive from elsewhere
    /// ([`crate::remote_cua`]), again whenever that changes. Only to a link
    /// that says [`crate::remote_cua::REMOTE_CUA_FEATURE`].
    CuaTargets(crate::remote_cua::CuaTargets),
    /// A remote call of another place's thread, for this machine's computer
    /// use to run, under the hub's id: answered with
    /// [`NodeFrame::CuaRpcReply`].
    CuaRpcReq(crate::remote_cua::CuaRpcReq),
    /// A remote call no longer waited for: the machine stops it.
    CuaRpcCancel(crate::remote_cua::CuaRpcCancel),
    /// The answer to the calling place's [`NodeFrame::CuaRpcReq`], under its
    /// own id.
    CuaRpcReply(crate::remote_cua::CuaRpcReply),
    /// An entry of a thread this link runs, said by the machine whose
    /// desktop it drives: written as the link's own.
    CuaEntry(crate::remote_cua::CuaEntryFrame),
    /// A thread that drove this machine from elsewhere ended its turn (or
    /// its place went away): the machine lets go of what it held for it.
    CuaRemoteTurnEnded(crate::remote_cua::CuaRemoteTurnEnded),
    /// The gateway's status and headers for a tunnelled request.
    GatewayHttpHead(crate::sandbox_tunnel::GatewayHttpHead),
    /// Bytes of the gateway's answer, as they came.
    GatewayHttpChunk(crate::sandbox_tunnel::GatewayHttpChunk),
    /// A tunnelled request's answer is over, whole or cut.
    GatewayHttpEnd(crate::sandbox_tunnel::GatewayHttpEnd),
    /// The answer to a [`NodeFrame::ReadAttachment`]: a piece of a file the
    /// hub keeps, or why it is not given. Goes straight to the read that
    /// waits, never behind a thread's orders.
    AttachmentPiece(AttachmentPiece),
    /// An entry of a thread's transcript the hub says (a question put to
    /// another model, one between threads, and how each stands), under a
    /// stable key: said again under the same key, it is updated where it
    /// stands. Answered with [`Applied`] under its id. Only to a node that
    /// says `thread_entry`.
    ThreadEntry(ThreadEntryOrder),
    /// The whole set of supervised watchers this node is to run for
    /// routines, said again whenever it changes: what is not in it stops.
    /// Only to a node that says [`CAP_ROUTINE_SCRIPTS`].
    RoutineWatchSync(RoutineWatchSync),
    /// Run a routine's gate or script action once, answered by
    /// [`NodeFrame::RoutineScriptResult`] under its run. Only to a node that
    /// says [`CAP_ROUTINE_SCRIPTS`].
    RoutineScriptRun(RoutineScriptRun),
    /// A one-shot run is no longer wanted (its routine was turned off,
    /// paused or removed): it is ended at once, its whole process group.
    RoutineScriptCancel(RoutineScriptCancel),
    /// Say the node's volumes (Home, the startup disk, each mounted drive),
    /// answered by [`NodeFrame::VolumesPage`] under its id. A node older
    /// than this frame passes it over, and the hub's wait runs out.
    ListVolumes(ListVolumes),
    /// Quick Go-To: names and paths found in the node's index, answered by
    /// [`NodeFrame::FilesFound`] under its id.
    FindFiles(FindFiles),
    /// What changed lately in threads' own folders and on volumes,
    /// answered by [`NodeFrame::RecentFilesPage`] under its id.
    RecentFiles(RecentFiles),
    /// A harness's own account on the node's machine (Muse Code): how it
    /// stands, a device-code sign-in started or called off, or a sign-out,
    /// in the harness's home inside the node's folder, never the person's.
    /// Answered by [`NodeFrame::HarnessSignInState`] under its id. Only to
    /// a node that says [`HARNESS_SIGN_IN_FEATURE`].
    HarnessSignIn(HarnessSignInOrder),
    /// An installed harness's CLI on the node's machine: how it stands
    /// against its newest release, a check for one, an update applied or
    /// called off. Answered by [`NodeFrame::HarnessUpdatesState`] under its
    /// id. Only to a node that says [`HARNESS_UPDATES_FEATURE`].
    HarnessUpdates(HarnessUpdatesOrder),
    /// Catch one sign-in's return on the machine's own loopback, and
    /// nowhere else. Answered by [`NodeFrame::OauthCaptureState`] as its
    /// listener comes and goes, and by [`NodeFrame::OauthCaptureCaught`]
    /// once. The same id again while it listens is told how it stands
    /// again, and after it caught its return is given that again: the line
    /// may have dropped with it. Several may name one port at once. Only to
    /// a node that says [`OAUTH_CAPTURE_FEATURE`].
    OauthCapture(OauthCaptureOrder),
    /// That return is no longer waited for: its listener closes now, and
    /// what it caught is let go.
    OauthCaptureCancel(OauthCaptureCancel),
    /// The return caught on a machine the member browses on, for a live
    /// sign-in this node runs: one `GET`, to the loopback address that
    /// sign-in's own program printed, once. The node holds it to what it
    /// read itself and to nothing the hub says. Answered by
    /// [`NodeFrame::OauthCaptureDelivered`]. Only to a node that says
    /// [`OAUTH_CALLBACK_DELIVER_FEATURE`].
    OauthCaptureDeliver(OauthCaptureDeliver),
    /// Show a path in the desktop's file manager on the node's machine,
    /// answered by [`NodeFrame::FileRevealed`] under its id. Only to a node
    /// that says [`FILES_REVEAL_FEATURE`].
    RevealFile(RevealFile),
    /// A file's version, whether the caller may write it, and the newest
    /// lease that wrote it. Only to a node that says [`FILE_WRITE_FEATURE`],
    /// as every `File*` order below.
    FileStat(FileStatOrder),
    /// One chunk of a save, staged beside its file, for the caller the hub
    /// names.
    FileStage(FileStageOrder),
    /// A staged save put in place, fenced by the lease the hub minted.
    FileCommit(FileCommitOrder),
    /// The versions kept of a file.
    FileHistory(FileHistoryOrder),
    /// An earlier version put back, as a save of its own.
    FileRestore(FileRestoreOrder),
    /// Every save a caller is staging dropped: its editing session ended.
    FileAbortStages(FileAbortStages),
    /// An exact text replaced in a file, for an agent. Only to a node that
    /// says [`FILES_AGENT_WRITES_FEATURE`], as each order below.
    FileEdit(FileEditOrder),
    /// A folder made, for an agent.
    FileMkdir(FileMkdirOrder),
    /// A file or folder moved or renamed, for an agent.
    FileMove(FileMoveOrder),
    /// A file (kept first) or an empty folder deleted, for an agent.
    FileDelete(FileDeleteOrder),
    /// Run an integration the node keeps, for a thread elsewhere, or a live
    /// step of an extension's setup: argument vectors only, the profile's
    /// files and secrets the node's own. Answered by
    /// [`NodeFrame::IntegrationAnswer`] under its id. Only to a node that
    /// says [`crate::integrations_exec::INTEGRATION_EXEC_FEATURE`].
    Integration(crate::integrations_exec::IntegrationOrder),
    /// A thread's committed branch bundled for a handoff (`branch_publish`),
    /// answered by [`NodeFrame::GitBundleExported`] under its id. Only to a
    /// node that says [`GIT_HANDOFF_FEATURE`], as every `GitBundle*` order.
    GitBundleExport(GitBundleExport),
    /// A piece of a bundle the node staged for the hub to read.
    GitBundleReadPiece(GitBundleReadPiece),
    /// Whether a thread's repository holds a handoff's base commit.
    GitBundleCheckBase(GitBundleCheckBase),
    /// A piece of a bundle (or a bridge pack) staged on the node.
    GitBundleStagePiece(GitBundleStagePiece),
    /// A verified handoff fetched into a thread's repository.
    GitBundleApply(GitBundleApply),
    /// What was staged for a fetch the hub gave up on, removed. Never
    /// answered. Only to a node that says [`GIT_BUNDLE_DISCARD_FEATURE`].
    GitBundleDiscard(GitBundleDiscard),
    /// Which local branches and detached worktrees of a thread's repository
    /// hold commits its origin lacks, for a cloud sandbox's checkpoint;
    /// answered by [`NodeFrame::GitCheckpointBranchesResult`] under its id.
    /// Only to a node that says [`GIT_CHECKPOINT_BRANCHES_FEATURE`].
    GitCheckpointBranches(GitCheckpointBranches),
    /// Run a Sidebar Page's action once (or only check it can run:
    /// `preflight`), answered by [`NodeFrame::PageActionResult`] under its
    /// id. Only to a node that says [`CAP_PAGE_ACTIONS`].
    PageActionRun(PageActionRun),
    /// The answer to [`NodeFrame::ReadSkillBlob`], under its id: a piece of
    /// the file, or why not (the same words for a file no skill given to a
    /// turn there holds as for one that does not exist).
    SkillBlobPiece(crate::SkillBlobPiece),
    /// The answer to [`NodeFrame::ReadSkillBundle`], under its id: a piece
    /// of the archive, or why not (in the words [`HubFrame::SkillBlobPiece`]
    /// refuses in).
    SkillBundlePiece(crate::SkillBundlePiece),
    /// List the skill folders on the node's own disk, read and never
    /// changed, answered by [`NodeFrame::LocalSkillsDetected`] under its id.
    /// Only to a node that says [`HUB_SKILLS_FEATURE`].
    DetectLocalSkills(crate::DetectLocalSkills),
    /// Say the node's own machine's telemetry (`crate::telemetry`),
    /// answered by [`NodeFrame::MachineTelemetry`] under its id. Only to a
    /// node that says [`MACHINE_TELEMETRY_FEATURE`]; an older node reads it
    /// as [`HubFrame::Unknown`] and passes it over.
    ReadMachineTelemetry(ReadMachineTelemetry),
    /// Every hub MCP server this node hosts, whole, secrets included: to
    /// the server's host node alone, never to another node, a sandbox or a
    /// VM. Held in its memory only; what is not in it is stopped. Sent only
    /// to a node that says [`HUB_MCP_PROXY_FEATURE`], as every `McpProxy*`
    /// and `McpTest` frame.
    McpHostCatalog(crate::McpHostCatalog),
    /// To a host: one message for a server it hosts, checked by the hub
    /// against the calling thread's access, under the hub's own call id.
    McpProxyReq(crate::McpProxyReq),
    /// To a calling node: the answer to its [`NodeFrame::McpProxyReq`], or
    /// why there is none (a JSON-RPC error in `message`).
    McpProxyReply(crate::McpProxyReply),
    /// To a host: a call no longer waited for.
    McpProxyCancel(crate::McpProxyCancel),
    /// To a host: a thread's session with a server is over.
    McpProxyClose(crate::McpProxyClose),
    /// To a calling node: a message a server sent of its own for a session.
    McpProxyServerNotice(crate::McpProxyServerNotice),
    /// To a host: try one of its servers (`initialize`, then `tools/list`),
    /// answered by [`NodeFrame::McpTestResult`] under its id.
    McpTest(crate::McpTest),
    /// An order for the node's standalone terminals
    /// ([`crate::terminal::HubTerminalFrame`]), answered (when it asks) by
    /// [`NodeFrame::Terminal`] under its `req`, never by [`Applied`]. Sent
    /// only to a node that says [`crate::terminal::TERMINAL_PTY_FEATURE`].
    Terminal(crate::terminal::HubTerminalFrame),
    /// Measure the node's folder again and say it
    /// ([`NodeFrame::Storage`]); answered with [`Applied`] under its id.
    /// Only to a machine that says
    /// [`crate::storage::NODE_STORAGE_GC_FEATURE`].
    StorageRefresh(StorageRefreshFrame),
    /// Run the retention sweep now (`dry_run`: only say what it would
    /// take), whether or not it runs on its schedule, then say the folder
    /// ([`NodeFrame::Storage`], with the sweep's summary); answered with
    /// [`Applied`] under its id. Only to a machine that says
    /// [`crate::storage::NODE_STORAGE_GC_FEATURE`].
    RunGc(RunGcFrame),
    /// Look at the Mac's Spotlight exclusions again, bring them to its
    /// settings and say how they stand ([`NodeFrame::Spotlight`]); answered
    /// with [`Applied`] under its id as it is taken. Only to a machine that
    /// says [`crate::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE`].
    SpotlightRefresh(SpotlightRefreshFrame),
    /// The hub took what the node handed back for a thread
    /// ([`HeldFrame::returned`]). Only to a node that says
    /// [`HELD_RETURN_FEATURE`].
    HeldReturned(HeldReturned),
    /// A frame from a newer hub.
    #[serde(other)]
    Unknown,
}

/// [`HubFrame::StorageRefresh`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageRefreshFrame {
    pub id: String,
}

/// [`HubFrame::SpotlightRefresh`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotlightRefreshFrame {
    pub id: String,
}

/// [`HubFrame::RunGc`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunGcFrame {
    pub id: String,
    #[serde(default)]
    pub dry_run: bool,
}

/// One system job, run as a turn of a harness on the node: the same
/// harness, model naming, effort and sign-in a thread's turn of that model
/// gets ([`StartTurn`]). The node runs it in a chat made for it alone,
/// read-only, with no tool server of any kind, and refuses anything the
/// harness asks before doing: bare, in an empty folder of its own; or, a
/// read-only consult ([`AskHarness::read_only_thread`]), in the asking
/// thread's own folder, its harness's reading tools alone, in a home of
/// the job's own.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct AskHarness {
    pub id: String,
    /// The harness, by name or id (`claude-code`, `codex`, `antigravity`).
    pub harness: String,
    /// The model as the harness is given it (`StartTurn::model`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort the member chose, verbatim (`StartTurn::effort`). None:
    /// the model's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The job's instructions.
    pub system: String,
    /// What the job is given: its input, as data.
    pub prompt: String,
    /// How the harness is signed in for it, as a turn would be.
    pub auth: TurnAuth,
    /// On an API provider: its models by the gateway's names
    /// (`StartTurn::api_models`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub api_models: Vec<String>,
    /// Through the gateway: the job's own token, good only while the job
    /// runs. None on the harness's own account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// A read-only consult: the asking thread, whose folder on this node
    /// (the node's own record of it, never a path the hub or an agent
    /// names) the job reads, with read-only tools alone, in a home of its
    /// own. None: the job runs bare, as every other. Sent only to a node
    /// that says [`READ_ONLY_CONSULT_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_thread: Option<crate::ThreadId>,
    /// Which of the node's lanes the job waits its turn in. None (what an
    /// older hub sends): [`AskLane::Background`]. An older node passes the
    /// field over and runs the job in its one lane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<AskLane>,
    /// A consult's turn whose session the node keeps warm after it ends
    /// (Detachable Ops Phase 2), in a home of its own
    /// (`<data>/ephemeral/<session>/home`), so a later turn
    /// ([`AskHarness::session_id`]) goes on in the same session. False (and
    /// left out): one turn, put away as it ends, as every other job. Never
    /// set for Naming, Memory or a dictation's cleanup. Sent only to a node
    /// that says [`CONSULT_WARM_SESSION_FEATURE`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_session: bool,
    /// With [`AskHarness::keep_session`]: the warm session (as the node
    /// named it in its [`HarnessAnswer::session_id`]) this turn goes on in.
    /// None: a new session. A session the node no longer keeps is answered
    /// [`WARM_SESSION_GONE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// With [`AskHarness::keep_session`]: the thread whose consult this is,
    /// so a node bounds the warm sessions it keeps for one thread and keeps
    /// one thread's session from another's turns. Never a folder to read:
    /// that is [`AskHarness::read_only_thread`] alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_thread: Option<crate::ThreadId>,
}

/// The lane a system job waits its turn in on a node: someone waiting on
/// it now (a dictation's cleanup) never queues behind a burst of
/// background jobs (Naming, Memory).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskLane {
    /// A lane of its own, for a job someone is waiting on.
    Interactive,
    /// A consult's own lane (Detachable Ops Phase 2), so a consult that
    /// runs for many minutes never holds back Naming or Memory. An older
    /// node reads it as [`AskLane::Background`]. Sent only to a node that
    /// says [`CONSULT_WARM_SESSION_FEATURE`].
    Consult,
    /// The node's shared lane. A lane from a newer hub is taken as this
    /// (`serde(other)` is the last variant's alone).
    #[default]
    #[serde(other)]
    Background,
}

/// Hand-written so a `{:?}` never prints the job's token or the grant.
impl std::fmt::Debug for AskHarness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskHarness")
            .field("id", &self.id)
            .field("harness", &self.harness)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("system", &self.system.len())
            .field("prompt", &self.prompt.len())
            .field("auth", &self.auth)
            .field("api_models", &self.api_models)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .field("read_only_thread", &self.read_only_thread)
            .field("lane", &self.lane)
            .field("keep_session", &self.keep_session)
            .field("session_id", &self.session_id)
            .field("session_thread", &self.session_thread)
            .finish()
    }
}

/// An entry the hub says into a thread's transcript ([`HubFrame::ThreadEntry`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadEntryOrder {
    pub id: String,
    pub thread: ThreadId,
    /// What it is said again under (`consult:<id>`, `peer_ask:<id>`,
    /// `peer_answer:<id>`): the same key updates it in place.
    pub key: String,
    /// It is still to change.
    pub open: bool,
    pub entry: EntryBody,
}

/// Stop the system job `id` ([`HubFrame::CancelAsk`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelAsk {
    pub id: String,
    /// Pause, not stop (Detachable Ops Phase 2): a turn of a warm session
    /// ([`AskHarness::keep_session`]) is stopped where it stands, its
    /// session (chat, home, folder) kept for a later turn, and answered
    /// [`ASK_PAUSED`] with what it said so far
    /// ([`HarnessAnswer::partial_text`]). False (and left out): stopped and
    /// put away, its warm session with it. An older node passes the field
    /// over and stops the job.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_session: bool,
}

/// Close a warm session ([`HubFrame::CloseAskSession`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseAskSession {
    /// As the node named it ([`HarnessAnswer::session_id`]).
    pub session_id: String,
}

/// A bare standby wanted ([`HubFrame::WarmHarness`]): every field of the
/// [`AskHarness`] that will follow, but its input. The node keeps a standby
/// only under a key of all of them (and of its own settings and the
/// harness's executable), and hands it only to an ask that matches it
/// exactly; anything else runs cold.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct WarmHarness {
    /// The hub's id for the warm, for the node's log alone.
    pub id: String,
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The job's instructions, exactly as the ask will send them.
    pub system: String,
    pub auth: TurnAuth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub api_models: Vec<String>,
    /// Through the gateway: the token the ask will carry (the hub keeps
    /// the seat for that ask, and lets it go when no ask takes it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<AskLane>,
}

/// Hand-written so a `{:?}` never prints the token, the grant or the
/// instructions.
impl std::fmt::Debug for WarmHarness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WarmHarness")
            .field("id", &self.id)
            .field("harness", &self.harness)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("system", &self.system.len())
            .field("auth", &self.auth)
            .field("api_models", &self.api_models)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .field("lane", &self.lane)
            .finish()
    }
}

impl WarmHarness {
    /// The warm an ask would have been preceded by: every field but its
    /// input and its id.
    pub fn of_ask(ask: &AskHarness) -> WarmHarness {
        WarmHarness {
            id: ask.id.clone(),
            harness: ask.harness.clone(),
            model: ask.model.clone(),
            effort: ask.effort.clone(),
            system: ask.system.clone(),
            auth: ask.auth.clone(),
            api_models: ask.api_models.clone(),
            token: ask.token.clone(),
            lane: ask.lane,
        }
    }
}

/// What a [`HubFrame::AskHarness`] came to: the harness's text, or why there
/// is none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HarnessAnswer {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The node, not the harness, is why there is no answer: it is
    /// stopping, or its engine went away. The hub may run the same harness
    /// on another node. False (and left out) from an older node, and an
    /// older hub passes over it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub node_trouble: bool,
    /// The warm session this turn ran in, kept for a later turn
    /// ([`AskHarness::keep_session`]): None where none is kept (one was not
    /// asked, the node could not keep one, or it is gone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// What a turn paused ([`ASK_PAUSED`]) had said so far. None otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_text: Option<String>,
}

/// How a turn's harness is signed in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TurnAuth {
    /// Through the hub's gateway, with the thread's token as its key: an
    /// API provider the hub holds the key of.
    Api,
    /// Its own account, straight to its provider. With a grant, the node
    /// writes it first. With none (the hub holds no sign-in for it, or the
    /// sign-in needs renewing by the member), a sign-in the harness already
    /// holds in its home on this node is used as it is, and never touched.
    Account {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<HarnessGrant>,
    },
}

/// A harness's own account, as the hub hands it to a node: the files the
/// harness reads its sign-in from, written (0600, atomically) in its home
/// on the node. For Claude Code and Codex the access token alone, with an
/// empty refresh token: the hub alone renews, so no two machines ever race
/// to spend one refresh token. Never put in a log: see its `Debug`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessGrant {
    /// The harness, by id (`claude-code`, `codex`, `antigravity`).
    pub harness: String,
    /// The account it is of, by name. Not a secret.
    pub account: String,
    /// Grows with every grant of the account: a node never writes one older
    /// than the one it holds.
    #[serde(default)]
    pub version: u64,
    /// When its access token lapses, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    #[serde(default)]
    pub files: Vec<GrantFile>,
    /// The account is gone or signed out: the node takes away what grants
    /// wrote, and puts back a sign-in of the harness's own it displaced.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub revoked: bool,
}

impl std::fmt::Debug for HarnessGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarnessGrant")
            .field("harness", &self.harness)
            .field("account", &self.account)
            .field("version", &self.version)
            .field("expires_at", &self.expires_at)
            .field("files", &self.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>())
            .field("revoked", &self.revoked)
            .finish()
    }
}

/// One file of a grant.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct GrantFile {
    /// Where, under `{home}` (the harness's folder inside the node's):
    /// `{home}/.claude/.credentials.json`.
    pub path: String,
    pub write: GrantWrite,
}

/// How a grant's file is written.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum GrantWrite {
    /// `value` under `key` of the JSON object the file holds, every other
    /// key kept (Claude Code's `claudeAiOauth` beside its `mcpOAuth`). A
    /// value of the harness's own there (one with a refresh token) is kept
    /// aside first and put back when grants end.
    Key { key: String, value: Value },
    /// The whole file. One of the harness's own there is kept aside first.
    Whole { body: String },
    /// The whole file, only where there is none yet.
    IfAbsent { body: String },
}

/// Run a command for a thread, in its folder, with `sh -c`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct RunJob {
    pub job: JobId,
    pub thread: ThreadId,
    pub command: String,
    /// The thread runs in an Isolated VM: the node refuses it, never runs
    /// it on the machine instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolated: bool,
    /// Kept secrets the hub resolved for the job (`Job::secrets`), each
    /// under its environment variable's name: added to the command's
    /// environment and nowhere else (never written to disk or a log). Sent
    /// only to a node that says [`JOB_ENV_FEATURE`]; `Debug` shows the
    /// names alone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The folder to run it in (absolute, or under `~`), in place of the
    /// thread's own. Sent only to a node that says [`REMOTE_JOB_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// A remote command: its thread runs at another place, so the node
    /// holds no folder of it, and runs it in `folder` or its home. Refused
    /// while the node's settings say remote commands are off. Sent only to
    /// a node that says [`REMOTE_JOB_FEATURE`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote: bool,
}

impl std::fmt::Debug for RunJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The names of the variables given, never their values.
        let env: Vec<String> = self.env.keys().map(|key| format!("{key}=[redacted]")).collect();
        f.debug_struct("RunJob")
            .field("job", &self.job)
            .field("thread", &self.thread)
            .field("command", &self.command)
            .field("isolated", &self.isolated)
            .field("env", &env)
            .field("folder", &self.folder)
            .field("remote", &self.remote)
            .finish()
    }
}

/// Stop a job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StopJob {
    pub job: JobId,
}

/// Which stream a job's bytes came on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStream {
    Stdout,
    Stderr,
}

/// What a node says of a job: it started, it printed, it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum JobOutKind {
    Started,
    /// Bytes as they came, as text (invalid UTF-8 replaced).
    Printed { stream: JobStream, text: String },
    /// It exited: with its code, or by a signal (no code).
    Ended { exit_code: Option<i32>, stopped: bool },
    /// It could not be run.
    Failed { reason: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobOut {
    pub job: JobId,
    #[serde(flatten)]
    pub out: JobOutKind,
}

/// Why a node refused a job it was sent while it drains for an update
/// ([`JobOutKind::Failed`]): it never ran, and runs if sent again once the
/// node is back. Said alone, or with how the drain stands after `": "`
/// ([`job_draining_reason`]).
pub const JOB_DRAINING_REFUSED: &str = "The machine is restarting for an update; retry once it is back";

/// Why a node that is stopping refused a job, or let go of one it had taken
/// and not yet started: it never ran. Said alone, or with why the node
/// stopped after `": "` ([`job_stopping_reason`]).
pub const JOB_STOPPING_PREFIX: &str = "The machine was stopping, so the command never ran";

/// Why a job the node's own stop cut while it ran failed, its output up to
/// the cut kept. Said alone, or with why the node stopped after `": "`
/// ([`job_stopped_reason`]).
pub const JOB_STOPPED_MID_RUN_PREFIX: &str = "The machine stopped while the command was running";

/// `prefix`, with `why` after `": "` when it says anything.
fn with_why(prefix: &str, why: &str) -> String {
    match why.trim() {
        "" => prefix.to_owned(),
        why => format!("{prefix}: {why}"),
    }
}

/// [`JOB_DRAINING_REFUSED`], with how the drain stands: the version it is
/// for, what it waits on, how long it may still take.
pub fn job_draining_reason(detail: &str) -> String {
    with_why(JOB_DRAINING_REFUSED, detail)
}

/// [`JOB_STOPPING_PREFIX`], with why the node stopped.
pub fn job_stopping_reason(why: &str) -> String {
    with_why(JOB_STOPPING_PREFIX, why)
}

/// [`JOB_STOPPED_MID_RUN_PREFIX`], with why the node stopped.
pub fn job_stopped_reason(why: &str) -> String {
    with_why(JOB_STOPPED_MID_RUN_PREFIX, why)
}

/// Whether a job failed only because its node stopped or drained for an
/// update ([`job_draining_reason`], [`job_stopping_reason`],
/// [`job_stopped_reason`]), never for anything the command did: the hub
/// may send it again once the node is back.
pub fn is_node_shutdown_job_failure(why: &str) -> bool {
    says(why, JOB_DRAINING_REFUSED) || is_node_stopping_job_failure(why)
}

/// Whether a job failed because its node was stopping already
/// ([`job_stopping_reason`], [`job_stopped_reason`]): the connection it said
/// so on takes no job again, and closes soon. Never for one that drains,
/// which may be called off with its connection still up.
pub fn is_node_stopping_job_failure(why: &str) -> bool {
    says(why, JOB_STOPPING_PREFIX) || says(why, JOB_STOPPED_MID_RUN_PREFIX)
}

/// Whether `why` is `prefix`, alone or with more after `": "`
/// ([`with_why`]).
fn says(why: &str, prefix: &str) -> bool {
    why.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with(": "))
}

/// Say what a thread's turn changed in its folder: the node answers with
/// [`ChangesFrame`] under the same `id`. Nothing is written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadChanges {
    pub id: String,
    pub thread: ThreadId,
    /// `turn` (since the turn began, the default), `branch` (against where
    /// the branch left `base`), or `working` (everything not committed).
    #[serde(default)]
    pub scope: ChangesScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// With scope `turn`: that turn's changes, from the checkpoints taken
    /// as it began and ended, whatever later turns did to the same files.
    /// Any transcript seq of the turn names it (its message's, say): the
    /// turn is the last that began before it. Left out: the latest turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_seq: Option<u64>,
}

/// Say what rewinding a thread to its message `message_seq` would do to
/// the files: answered with [`RewindFrame`] under the same `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadRewind {
    pub id: String,
    pub thread: ThreadId,
    pub message_seq: u64,
    /// The thread's versions and the one shown (`version`): only the turns
    /// it shows are read, so a version set aside before never counts.
    /// Left out: every turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<crate::ThreadVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

/// Rewind a thread to its message `message_seq`: answered with
/// [`RewindFrame`] under the same `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RewindOrder {
    pub id: String,
    pub thread: ThreadId,
    pub message_seq: u64,
    /// Put back the files the thread's turns touched from then on.
    #[serde(default)]
    pub restore_files: bool,
    /// Put them back even where someone else changed them since.
    #[serde(default)]
    pub confirm_conflicts: bool,
    /// As [`ReadRewind::versions`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<crate::ThreadVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// Not a rewind: an undo of one the record then refused, its files put
    /// back from the safety snapshot it took first. Nothing is stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<RewindUndo>,
}

/// The files a rewind put back, put back again as its safety snapshot has
/// them ([`RewindOrder::undo`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RewindUndo {
    /// The snapshot the files go back to; none where the rewind put none back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// The turns the rewind marked undone: they count again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<u64>,
}

/// What rewinding a thread does to its files: what a preview would put
/// back, or what a rewind did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RewindFrame {
    pub id: String,
    pub thread: ThreadId,
    /// The thread's folder is a git checkout with checkpoints of that
    /// turn: false for a folder in none, a thread with no folder, or turns
    /// from before checkpoints. Then nothing of the files is touched.
    #[serde(default)]
    pub has_git_checkpoints: bool,
    #[serde(default)]
    pub affected_files: Vec<RewindFile>,
    /// Untracked files too large to keep, never put back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_large_files: Vec<String>,
    /// How many of the thread's turns with checkpoints the rewind drops.
    #[serde(default)]
    pub checkpoint_turns: u32,
    /// A rewind: the paths it put back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restored: Vec<String>,
    /// A rewind: the ref of the snapshot taken before anything was put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_ref: Option<String>,
    /// A rewind: the turns whose files it put back, marked undone (an undo
    /// names them again).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undone_turns: Vec<u64>,
    /// How many turns from the rewound one on an earlier rewind already
    /// put back (marked undone): their edits are off the disk, so they are
    /// in no plan, and counted neither with nor without checkpoints.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub undone_after: u32,
    /// The conversation at the message rests on turns (the rewound one, or
    /// one the version shows before it) whose files an earlier rewind put
    /// back: its files cannot be put back to match it. A rewind with
    /// `restore_files` is refused; the conversation alone can be rewound.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rests_on_undone: bool,
    /// A rewind refused: the paths someone else changed since the thread
    /// did, put back only with `confirm_conflicts`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
    /// A rewind that failed: whether every file is as it was before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rolled_back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One file a rewind puts back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RewindFile {
    /// Relative to the repository, with `/`.
    pub path: String,
    /// What putting it back does: `added`, `deleted`, `modified`,
    /// `type_changed`, or `unchanged`.
    pub status: String,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    /// Someone else changed it since the thread last did.
    #[serde(default)]
    pub external_conflict: bool,
}

impl RewindFrame {
    /// The answer to a rewind's read or order, with nothing in it yet: no
    /// checkpoints, nothing affected.
    pub fn to(id: impl Into<String>, thread: ThreadId) -> RewindFrame {
        RewindFrame {
            id: id.into(),
            thread,
            has_git_checkpoints: false,
            affected_files: Vec::new(),
            skipped_large_files: Vec::new(),
            checkpoint_turns: 0,
            restored: Vec::new(),
            safety_ref: None,
            undone_turns: Vec::new(),
            undone_after: 0,
            rests_on_undone: false,
            conflicts: Vec::new(),
            rolled_back: false,
            error: None,
        }
    }
}

impl ChangesFrame {
    /// The answer to a read, with nothing in it yet.
    pub fn to(id: impl Into<String>, thread: ThreadId) -> ChangesFrame {
        ChangesFrame { id: id.into(), thread, branch: None, files: Vec::new(), additions: 0, deletions: 0, truncated: false, not_git: None, error: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangesScope {
    #[default]
    Turn,
    Branch,
    Working,
}

/// What a thread's turn changed: each file with its git status and its
/// unified patch, and the branch. What a diff view and a file tree take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangesFrame {
    pub id: String,
    pub thread: ThreadId,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub files: Vec<ChangedFile>,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    /// The patches were cut at the node's limit.
    #[serde(default)]
    pub truncated: bool,
    /// The thread's folder exists but is in no git checkout: its path.
    /// Nothing changed is known there, and that is no error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_git: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// One changed file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangedFile {
    /// Relative to the repository, with `/`.
    pub path: String,
    /// Its path before, for a rename or a copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// As git says it: `added`, `modified`, `deleted`, `renamed`, `copied`,
    /// `untracked`, ...
    pub status: String,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub binary: bool,
    /// Its unified diff, `diff --git` header and all. Empty for a binary
    /// file.
    #[serde(default)]
    pub patch: String,
}

/// Ask a forge's tool, signed in on the node, about a pull request. The
/// node answers with [`ForgeFrame`] under the same `id`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ForgeOrder {
    pub id: String,
    /// How the tool is found and asked.
    pub cli: ForgeCli,
    /// Which of its `calls`: `pr`, `checks` or `comments`.
    pub call: String,
    /// The repository's folder on the node, where the tool is run.
    pub repo: String,
    /// The pull request, as the forge names it (its number or address).
    pub pr: String,
    #[serde(default)]
    pub host: Option<String>,
    /// The repository on the forge, `owner/name`: `{slug}` in the call's
    /// arguments, and `{slug_encoded}` with its `/` written `%2F`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
}

/// What a forge's tool answered: the fields its call names, from its JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ForgeFrame {
    pub id: String,
    /// One object for a single answer; one per element for a list.
    #[serde(default)]
    pub items: Vec<BTreeMap<String, Value>>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Check one version of a connection on the node. The node answers with
/// [`ConnectionCheckFrame`] under the same `id`. It carries no secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConnectionCheckOrder {
    pub id: String,
    pub connection: crate::ids::ConnectionId,
    /// The version checked: the hub keeps the answer only while it is the
    /// latest.
    pub version: u32,
    pub backend: crate::rows::ConnectionBackend,
    /// The projects the connection serves, when it serves only named
    /// projects (no threads outside them, no lines): an MCP server named
    /// for projects is matched only when it is named for every one of them.
    /// None: it serves more broadly, so only a server for every thread
    /// matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<ProjectId>>,
}

/// What a check found, before the hub fits it to the connection's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionCheckOutcome {
    Ok,
    /// It answers, but asks to be signed in again.
    SignIn,
    /// It is there, but its check failed or did not answer in time.
    Failing,
    /// It is not there, or cannot run here.
    Broken,
    /// An outcome from a newer node. The hub keeps nothing for it.
    #[serde(other)]
    Unknown,
}

/// One field of a vaulted card to type into a page: the field's value as
/// the hub opened it from its key store, for this fill alone. The node
/// types it into `target` (required: a `targetId` from `dia_tab_create`;
/// the hub refuses a fill naming none), at `selector` (else the focused
/// field), in a frame whose host is, or ends with, `frame_host`; and drops it at
/// once: never in a log, a transcript, a frame back or a file. `Debug`
/// never prints it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultCardFill {
    pub id: String,
    /// The card's vault name, for what the node says back.
    pub card: String,
    pub field: crate::vault::CardField,
    pub value: String,
    /// The thread it fills for: its browser session, where the node keeps
    /// one per thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// The host asked for as `frame`: under its own name, since `frame` is
    /// the tag that says which [`HubFrame`] this is. Sent only to a node that
    /// says [`crate::vault::VAULT_FILL_FRAME_HOST_FEATURE`]: an older one
    /// would pass it over and fill another frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_host: Option<String>,
}

/// A card's field is written over in memory once the order goes (VC-1).
impl Drop for VaultCardFill {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.value);
    }
}

impl std::fmt::Debug for VaultCardFill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultCardFill").field("id", &self.id).field("card", &self.card).field("field", &self.field).field("value", &"..").finish_non_exhaustive()
    }
}

/// The answer to a [`VaultCardFill`]: never the value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultCardFilled {
    pub id: String,
    pub ok: bool,
    /// Why not, in one short line with no value in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One field of a vaulted login to type into a page, or with `cua` into
/// whatever computer use names: the field's value as the hub opened it (a
/// TOTP code computed there, never the seed), for this fill alone. A page
/// is filled only in a secure context, and only where `allow_domains` and
/// `origins` say, each when it names any; else the node refuses
/// (`origin_mismatch`). Dropped at once; `Debug` never prints it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultLoginFill {
    pub id: String,
    /// The login's vault name, for what the node says back.
    pub login: String,
    pub field: crate::vault::LoginField,
    pub value: String,
    /// `https://host` each: the login's own sites, or one's registrable
    /// domain, the only ones it is filled on. None named: any secure page,
    /// sent so only to a node that says
    /// [`crate::vault::VAULT_LOGIN_ANYWHERE_FEATURE`] (an older one refuses
    /// it).
    pub origins: Vec<String>,
    /// The only sites its owner lets it be filled on (VS-1 P2-7): when any
    /// are named, the live page is on `https://` and its host is one of
    /// these or under one, besides being on `origins`; never widened to a
    /// registrable domain. Never beside `cua`, which is on no site.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// The host asked for as `frame`: under its own name, since `frame` is
    /// the tag that says which [`HubFrame`] this is. Sent only to a node that
    /// says [`crate::vault::VAULT_FILL_FRAME_HOST_FEATURE`]: an older one
    /// would pass it over and fill another frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_host: Option<String>,
    /// Typed by computer use, into what this names, and into no page. Sent
    /// only to a node that says [`crate::vault::VAULT_LOGIN_ANYWHERE_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cua: Option<crate::vault::VaultLoginCuaTarget>,
}

impl Drop for VaultLoginFill {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.value);
    }
}

impl std::fmt::Debug for VaultLoginFill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultLoginFill").field("id", &self.id).field("login", &self.login).field("field", &self.field).field("value", &"..").field("origins", &self.origins).finish_non_exhaustive()
    }
}

/// The answer to a [`VaultLoginFill`]: never the value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultLoginFilled {
    pub id: String,
    pub ok: bool,
    /// Why not, one fixed short code (`origin_mismatch`), no value in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Which password managers the node's machine has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncProbe {
    pub id: String,
    /// Only this manager; left out: every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<crate::vault::VaultProvider>,
    /// Non-secret settings to probe with (a source's, for this machine).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, String>,
}

/// The answer to a [`VaultSyncProbe`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncProbed {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<crate::vault::ProviderProbe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Read a source's items on the node. Its credential (a database's
/// password), when the hub keeps one, rides for this pull alone, wiped
/// when the order goes; `Debug` never prints it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncPull {
    pub id: String,
    pub source: String,
    pub provider: crate::vault::VaultProvider,
    #[serde(default)]
    pub scope: crate::vault::VaultSourceScope,
    #[serde(default)]
    pub mode: crate::vault::SyncMode,
    /// Only items changed since, where the manager can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<crate::Millis>,
    /// The source's fingerprint key (hex), for an item's revision where
    /// the manager keeps none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub salt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// The source's non-secret settings on this machine.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, String>,
}

impl Drop for VaultSyncPull {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.salt);
        if let Some(credential) = self.credential.as_mut() {
            zeroize::Zeroize::zeroize(credential);
        }
    }
}

impl std::fmt::Debug for VaultSyncPull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultSyncPull").field("id", &self.id).field("source", &self.source).field("provider", &self.provider).field("credential", &self.credential.as_ref().map(|_| "..")).finish_non_exhaustive()
    }
}

/// The answer to a [`VaultSyncPull`]: the items it read, each wiped when
/// it goes ([`crate::vault::ExternalItem`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncBatch {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<crate::vault::ExternalItem>,
    /// Whether `items` is every item in scope (so one missing is gone
    /// upstream), not only those changed since.
    #[serde(default)]
    pub complete: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supports_writeback: bool,
    /// Whether items were left out to keep the batch within its bound
    /// (then it is never `complete`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// The ids of those read and not kept (a login with no password or TOTP
    /// key): there all the same. Absent from an older node, which left them
    /// out untold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_kept: Option<Vec<String>>,
    /// A fixed short code (`provider_locked`), never a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Beside `error`, the refusal's own fixed detail where it has one
    /// (`service_device_unsupported_on_macos`), never a manager's words
    /// (VS-1R3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What a write-back does upstream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WritebackOp {
    #[default]
    Upsert,
    Delete,
}

/// Write one item back on the node: applied only while upstream's
/// revision is still `base_revision`; else upstream's comes back as a
/// conflict, never written over.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncPush {
    pub id: String,
    pub source: String,
    pub provider: crate::vault::VaultProvider,
    #[serde(default)]
    pub op: WritebackOp,
    pub item: crate::vault::ExternalItem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
    /// The fields changed here: a write-back patches these alone, every
    /// other field upstream (and anything upstream keeps that Pill does
    /// not: custom fields, passkeys, attachments, tags) left as it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<crate::vault::ItemField>,
    /// The urls the hub had of the item at its last sync, by their keyed
    /// fingerprints: of upstream's, a write-back takes out none but these.
    /// Absent where none were noted, where the push does not change the item's
    /// urls (or makes a new one), and from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urls_given: Option<std::collections::BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub salt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// The source's non-secret settings on this machine.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, String>,
}

impl Drop for VaultSyncPush {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.salt);
        if let Some(credential) = self.credential.as_mut() {
            zeroize::Zeroize::zeroize(credential);
        }
    }
}

impl std::fmt::Debug for VaultSyncPush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultSyncPush").field("id", &self.id).field("source", &self.source).field("provider", &self.provider).field("op", &self.op).field("item", &self.item).finish_non_exhaustive()
    }
}

/// How a write-back went upstream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PushResult {
    Applied {
        external_id: String,
        new_hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_at: Option<crate::Millis>,
    },
    /// Upstream changed since: its item, never written over.
    Conflict { upstream: crate::vault::ExternalItem },
}

/// The answer to a [`VaultSyncPush`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncPushed {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<PushResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Beside `error`, the refusal's own fixed detail where it has one
    /// (`op_edit_unsafe_passkeys`), never a manager's words (VS-1R3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Fetch one item's values on the node when it is used (a `jit_metadata`
/// source of a machine pool, VS-1R3): only to a machine of the owner's
/// that says [`crate::vault::VAULT_SYNC_JIT_FEATURE`]. Its credential, when
/// the hub keeps one, rides for this fetch alone, wiped when the order
/// goes; `Debug` never prints it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncJitFetch {
    pub id: String,
    pub source: String,
    pub provider: crate::vault::VaultProvider,
    pub external_id: String,
    /// The manager's vault it is in, as its last pull said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub salt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// The source's non-secret settings on this machine.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, String>,
}

impl Drop for VaultSyncJitFetch {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.salt);
        if let Some(credential) = self.credential.as_mut() {
            zeroize::Zeroize::zeroize(credential);
        }
    }
}

impl std::fmt::Debug for VaultSyncJitFetch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultSyncJitFetch").field("id", &self.id).field("source", &self.source).field("provider", &self.provider).field("credential", &self.credential.as_ref().map(|_| "..")).finish_non_exhaustive()
    }
}

/// The answer to a [`VaultSyncJitFetch`]: the item, wiped when it goes
/// ([`crate::vault::ExternalItem`]), or a fixed short code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VaultSyncJitFetched {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<crate::vault::ExternalItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The answer to a [`ConnectionCheckOrder`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConnectionCheckFrame {
    pub id: String,
    pub outcome: ConnectionCheckOutcome,
    /// Why it is not `ok`, in one short line with no secret in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
